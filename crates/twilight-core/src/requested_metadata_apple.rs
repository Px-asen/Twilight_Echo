//! Store identities from the IDs Apple writes into its MP4 files, settled natively before and
//! alongside the search-based matchers. The only network use is a store song page for an
//! artist credit the file alone cannot prove. Requests go out one at a time, each page is
//! cached, and work stops after the store refuses or the network fails.
use super::*;
use std::time::{Duration, Instant};
use twilight_db::music_identity::apple::{self, AppleCredit, AppleCredits, AppleLookup, AppleScope};
use twilight_plugins::proxy::SafeFetchOptions;

const CACHE_FILE: &str = "apple-song-credits.json";
const CACHE_LIMIT: usize = 50_000;
/// A page without usable credits is asked for again after this long.
const RETRY_EMPTY_MS: i64 = 30 * 24 * 3600 * 1000;
const REQUEST_GAP: Duration = Duration::from_millis(1200);
const REFUSED_PAUSE: Duration = Duration::from_secs(3600);
const PAGES_PER_ROUND: usize = 48;

#[derive(Default)]
pub(crate) struct AppleWork {
    task: Option<tokio::task::JoinHandle<()>>,
    /// The library changed during a pass; the passes run once more.
    pub(super) again: bool,
    paused_until: Option<Instant>,
    /// MusicBrainz refused or failed; the ISRC lookups wait until then.
    pub(super) mb_paused_until: Option<Instant>,
    /// The store refused an artist page; pictures and biographies wait until then.
    pub(super) artist_paused_until: Option<Instant>,
    /// NetEase refused a song lookup; NetEase artist IDs wait until then.
    pub(super) ncm_paused_until: Option<Instant>,
    /// The hour's NetEase searches were used up; the passes run again then.
    pub(super) ncm_searches_at: Option<Instant>,
    /// AcoustID refused or failed; new fingerprints wait until then.
    pub(super) acoustid_paused_until: Option<Instant>,
    /// fanart.tv refused or failed; artist pictures from it wait until then.
    pub(super) fanart_paused_until: Option<Instant>,
    /// Watches a link to the user's AcoustID account until they approve or decline it.
    pub(super) acoustid_link_task: Option<tokio::task::JoinHandle<()>>,
}
impl AppleWork {
    pub(crate) fn abort(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Cache {
    songs: BTreeMap<String, Cached>,
}
#[derive(Serialize, Deserialize)]
struct Cached {
    credits: Vec<AppleCredit>,
    at: i64,
}
impl Cache {
    fn load(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }
    fn save(&mut self, path: &Path) -> std::io::Result<()> {
        if self.songs.len() > CACHE_LIMIT {
            let mut ages: Vec<_> = self.songs.iter().map(|(k, v)| (v.at, k.clone())).collect();
            ages.sort();
            for (_, k) in ages.into_iter().take(self.songs.len() - CACHE_LIMIT) {
                self.songs.remove(&k);
            }
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec(self)?)?;
        std::fs::rename(tmp, path)
    }
    /// Known pages: every page with credits, and recent pages without.
    fn credits(&self, now: i64) -> AppleCredits {
        self.songs
            .iter()
            .filter(|(_, c)| !c.credits.is_empty() || now - c.at < RETRY_EMPTY_MS)
            .map(|(k, c)| (k.clone(), c.credits.clone()))
            .collect()
    }
}

enum Fetch {
    Page(Vec<AppleCredit>),
    /// The store refused, throttled or could not be reached.
    Pause(String),
}

/// The artists the store credits on a song page, in its order. `None` when the page has no
/// complete credit list (every entry needs a store artist link).
fn song_credits(html: &str) -> Option<Vec<AppleCredit>> {
    let at = html
        .find("id=schema:song")
        .or_else(|| html.find("id=\"schema:song\""))?;
    let rest = &html[at..];
    let open = rest.find('>')? + 1;
    let close = open + rest[open..].find("</script>")?;
    let song: Value = serde_json::from_str(rest[open..close].trim()).ok()?;
    let by = match &song["audio"]["byArtist"] {
        Value::Null => &song["byArtist"],
        v => v,
    };
    let list = match by {
        Value::Array(a) => a.iter().collect::<Vec<_>>(),
        Value::Object(_) => vec![by],
        _ => return None,
    };
    list.into_iter()
        .map(|a| {
            let id = a["url"]
                .as_str()?
                .trim_end_matches('/')
                .rsplit('/')
                .next()?
                .to_owned();
            let name = a["name"].as_str()?.trim().to_owned();
            (!name.is_empty() && !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
                .then_some(AppleCredit { id, name })
        })
        .collect()
}

impl TwilightRuntime {
    /// Runs a pass now, or once more after the running one.
    pub(crate) fn refresh_apple_identities(&self) {
        let mut work = self.apple_identity.lock();
        if work.task.is_some() {
            work.again = true;
            return;
        }
        let weak = self.weak.clone();
        work.task = Some(tokio::spawn(async move {
            loop {
                let Some(rt) = weak.upgrade() else { return };
                if let Err(error) = rt.apple_identity_pass().await {
                    warn!(%error, "Apple store identities postponed");
                }
                // After the store IDs, so MusicBrainz references join the identities they made.
                if let Err(error) = rt.isrc_identity_pass().await {
                    warn!(%error, "MusicBrainz ISRC identities postponed");
                }
                // Last, so the artists the passes above confirmed are included.
                if let Err(error) = rt.apple_artist_pass().await {
                    warn!(%error, "Apple artist pictures and biographies postponed");
                }
                if let Err(error) = rt.ncm_artist_pass().await {
                    warn!(%error, "NetEase artist identities postponed");
                }
                // After every other source, so only artists still without a picture are asked.
                if let Err(error) = rt.fanart_artist_pass().await {
                    warn!(%error, "fanart.tv artist pictures postponed");
                }
                let mut work = rt.apple_identity.lock();
                if !std::mem::take(&mut work.again) {
                    work.task = None;
                    return;
                }
            }
        }));
    }
    /// Runs the passes again once a refusal's pause is over, so a busy server delays the
    /// remaining lookups instead of leaving them until the library next changes.
    pub(super) fn resume_identities_after(&self, wait: Duration) {
        let weak = self.weak.clone();
        tokio::spawn(async move {
            tokio::time::sleep(wait + Duration::from_secs(1)).await;
            if let Some(rt) = weak.upgrade() {
                rt.refresh_apple_identities();
            }
        });
    }
    /// The automatic identification scopes the user enabled, while the catalog is ready.
    pub(super) fn apple_scope(&self) -> Option<AppleScope> {
        if self.metadata_stopped.load(Ordering::Acquire)
            || !matches!(
                self.app.catalog_index_status(),
                crate::catalog_index::CatalogIndexStatus::Ready
            )
        {
            return None;
        }
        let p = self.app.settings().snapshot().music_identification;
        (p.setup.as_deref() != Some("pending") && (p.new_imports || p.history)).then_some(
            AppleScope {
                new_imports: p.new_imports,
                history: p.history,
            },
        )
    }
    async fn apple_confirm(&self, scope: AppleScope, credits: AppleCredits) -> CoreResult<()> {
        let db = self.app.db().clone();
        let report = tokio::task::spawn_blocking(move || {
            apple::confirm(&db, scope, &credits, now_epoch_ms())
        })
        .await
        .map_err(CoreError::invalid_arg)??;
        if report.confirmed + report.attached + report.skipped > 0 {
            tracing::info!(
                confirmed = report.confirmed,
                attached = report.attached,
                skipped = report.skipped,
                "Apple store identities"
            );
        }
        Ok(())
    }
    async fn apple_identity_pass(&self) -> CoreResult<()> {
        let Some(scope) = self.apple_scope() else {
            return Ok(());
        };
        let path = self.config.paths.cache_dir.join(CACHE_FILE);
        let mut cache = {
            let path = path.clone();
            tokio::task::spawn_blocking(move || Cache::load(&path))
                .await
                .map_err(CoreError::invalid_arg)?
        };
        self.apple_confirm(scope, cache.credits(now_epoch_ms())).await?;
        loop {
            if self
                .apple_identity
                .lock()
                .paused_until
                .is_some_and(|t| Instant::now() < t)
            {
                return Ok(());
            }
            let Some(scope) = self.apple_scope() else {
                return Ok(());
            };
            let known = cache.credits(now_epoch_ms());
            let db = self.app.db().clone();
            let due = tokio::task::spawn_blocking(move || {
                apple::pending_lookups(&db, scope, &known, PAGES_PER_ROUND)
            })
            .await
            .map_err(CoreError::invalid_arg)??;
            if due.is_empty() {
                return Ok(());
            }
            let mut refused = None;
            for lookup in &due {
                if self.apple_scope().is_none() {
                    break;
                }
                match self.fetch_song_credits(lookup).await {
                    Fetch::Page(credits) => {
                        cache.songs.insert(
                            lookup.song_id.clone(),
                            Cached {
                                credits,
                                at: now_epoch_ms(),
                            },
                        );
                    }
                    Fetch::Pause(reason) => {
                        refused = Some(reason);
                        break;
                    }
                }
                tokio::time::sleep(REQUEST_GAP).await;
            }
            cache = {
                let path = path.clone();
                tokio::task::spawn_blocking(move || {
                    if let Err(error) = cache.save(&path) {
                        warn!(%error, "Apple song credits not cached");
                    }
                    cache
                })
                .await
                .map_err(CoreError::invalid_arg)?
            };
            self.apple_confirm(scope, cache.credits(now_epoch_ms())).await?;
            if let Some(reason) = refused {
                self.apple_identity.lock().paused_until = Some(Instant::now() + REFUSED_PAUSE);
                self.resume_identities_after(REFUSED_PAUSE);
                warn!(%reason, "Apple song pages paused");
                return Ok(());
            }
        }
    }
    async fn fetch_song_credits(&self, lookup: &AppleLookup) -> Fetch {
        let headers = [
            ("User-Agent".to_owned(), "Mozilla/5.0".to_owned()),
            ("Accept".to_owned(), "text/html".to_owned()),
        ];
        let opts = SafeFetchOptions {
            max_bytes: 2 * 1024 * 1024,
            ..Default::default()
        };
        match self.http.get_safe(&apple::song_page(lookup), &headers, opts).await {
            Ok(r) if r.status == 200 => {
                Fetch::Page(song_credits(&String::from_utf8_lossy(&r.body)).unwrap_or_default())
            }
            // Withdrawn from this storefront.
            Ok(r) if r.status == 404 || r.status == 410 => Fetch::Page(Vec::new()),
            Ok(r) => Fetch::Pause(format!("HTTP {}", r.status)),
            Err(error) => Fetch::Pause(error.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_song_page_credits_in_store_order() {
        let html = r#"<html><script id=schema:song type="application/ld+json">
            {"@type":"MusicComposition","audio":{"@type":"MusicRecording","byArtist":[
            {"@type":"MusicGroup","name":"Betwixt & Between","url":"https://music.apple.com/cn/artist/betwixt-between/329020650"},
            {"@type":"MusicGroup","name":" Nayu ","url":"https://music.apple.com/cn/artist/nayu/42/"}]}}
            </script></html>"#;
        assert_eq!(
            song_credits(html).unwrap(),
            vec![
                AppleCredit {
                    id: "329020650".into(),
                    name: "Betwixt & Between".into()
                },
                AppleCredit {
                    id: "42".into(),
                    name: "Nayu".into()
                }
            ]
        );
        let partial = html.replace("/nayu/42/", "/nayu/");
        assert_eq!(song_credits(&partial), None);
        assert_eq!(song_credits("<html></html>"), None);
    }
}
