//! MusicBrainz identities through the ISRCs in the files, settled natively after the store
//! IDs. Asks MusicBrainz only what could prove a still-unresolved entry: recordings by ISRC (in
//! batches, which carry the credited artists' aliases too) and a release's tracklist. One
//! request at a time under the app's MusicBrainz policy; answers are cached, and work pauses
//! when the service keeps refusing. Files without ISRCs are fingerprinted for AcoustID, whose
//! matches name recordings that MusicBrainz then describes.
use super::acoustid::{self, PrintCache};
use super::*;
use serde_json::json;
use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant};
use twilight_db::music_identity::isrc::{self, IsrcScope, MbData, MbRecording, MbRelease, PrintMatch};
use twilight_plugins::proxy::SafeFetchOptions;

const CACHE_FILE: &str = "musicbrainz-isrc.json";
const CACHE_LIMIT: usize = 50_000;
/// An answer that names nothing is asked for again after this long; one that names something
/// after a year.
const RETRY_EMPTY_MS: i64 = 14 * 24 * 3600 * 1000;
const RETRY_FOUND_MS: i64 = 365 * 24 * 3600 * 1000;
const REQUEST_GAP: Duration = Duration::from_millis(1500);
/// MusicBrainz sheds a share of requests at random while busy, so a refusal is retried with
/// growing waits before the whole pass pauses.
const THROTTLED_RETRIES: [Duration; 4] = [
    Duration::from_secs(5),
    Duration::from_secs(15),
    Duration::from_secs(30),
    Duration::from_secs(60),
];
const THROTTLED_PAUSE: Duration = Duration::from_secs(600);
const FAILED_PAUSE: Duration = Duration::from_secs(3600);
const SEARCH_BATCH: usize = 20;
const PER_ROUND: usize = 40;
const MAX_BYTES: usize = 8 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct Stamped<T> {
    at: i64,
    value: T,
}
#[derive(Default, Serialize, Deserialize)]
struct Cache {
    #[serde(default)]
    isrcs: BTreeMap<String, Stamped<Vec<MbRecording>>>,
    #[serde(default)]
    releases: BTreeMap<String, Stamped<Option<MbRelease>>>,
    /// Recordings AcoustID named, by MusicBrainz ID.
    #[serde(default)]
    recordings: BTreeMap<String, Stamped<Option<MbRecording>>>,
}
fn trim<T>(map: &mut BTreeMap<String, Stamped<T>>) {
    if map.len() > CACHE_LIMIT {
        let mut ages: Vec<_> = map.iter().map(|(k, v)| (v.at, k.clone())).collect();
        ages.sort();
        for (_, k) in ages.into_iter().take(map.len() - CACHE_LIMIT) {
            map.remove(&k);
        }
    }
}
fn fresh<T: Clone>(
    map: &BTreeMap<String, Stamped<T>>,
    now: i64,
    found: impl Fn(&T) -> bool,
) -> HashMap<String, T> {
    map.iter()
        .filter(|(_, s)| now - s.at < if found(&s.value) { RETRY_FOUND_MS } else { RETRY_EMPTY_MS })
        .map(|(k, s)| (k.clone(), s.value.clone()))
        .collect()
}
impl Cache {
    fn load(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }
    fn save(&mut self, path: &Path) -> std::io::Result<()> {
        trim(&mut self.isrcs);
        trim(&mut self.releases);
        trim(&mut self.recordings);
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec(self)?)?;
        std::fs::rename(tmp, path)
    }
    fn data(&self, now: i64) -> MbData {
        MbData {
            isrcs: fresh(&self.isrcs, now, |v| !v.is_empty()),
            releases: fresh(&self.releases, now, Option::is_some),
            recordings: fresh(&self.recordings, now, Option::is_some),
            ..MbData::default()
        }
    }
}

enum Fetch {
    Body(Value),
    /// MusicBrainz has nothing under this key.
    Missing,
    Throttled(String),
    Failed(String),
}

impl TwilightRuntime {
    /// The User-Agent for MusicBrainz, while the app's metadata policy allows it and the user
    /// keeps MusicBrainz among the identification sources.
    pub(super) fn musicbrainz_agent(&self) -> Option<String> {
        let env = |n: &str| std::env::var(n).ok();
        let on = |n: &str| env(n).is_none_or(|s| s == "1");
        if !on("TWILIGHT_METADATA_ENABLED") || !on("TWILIGHT_METADATA_PUBLIC_SERVICE_APPROVED") {
            return None;
        }
        let contact = env("TWILIGHT_METADATA_CONTACT")
            .unwrap_or_else(|| "https://github.com/Px-asen/Twilight_Echo".into());
        let sources = self.app.settings().snapshot().music_identification.sources;
        (!contact.trim().is_empty() && sources.iter().any(|s| s == "musicbrainz"))
            .then(|| format!("TwilightEcho/1.3.1 ({})", contact.trim()))
    }
    async fn isrc_confirm(&self, scope: IsrcScope, data: MbData) -> CoreResult<()> {
        let db = self.app.db().clone();
        let report =
            tokio::task::spawn_blocking(move || isrc::confirm(&db, scope, &data, now_epoch_ms()))
                .await
                .map_err(CoreError::invalid_arg)??;
        if report.confirmed + report.attached + report.skipped > 0 {
            tracing::info!(
                confirmed = report.confirmed,
                attached = report.attached,
                skipped = report.skipped,
                "MusicBrainz identities from ISRCs"
            );
        }
        Ok(())
    }
    pub(super) async fn isrc_identity_pass(&self) -> CoreResult<()> {
        let Some(scope) = self.apple_scope() else {
            return Ok(());
        };
        let path = self.config.paths.cache_dir.join(CACHE_FILE);
        let prints_path = self.config.paths.cache_dir.join(acoustid::CACHE_FILE);
        let (mut cache, mut printed) = {
            let (path, prints_path) = (path.clone(), prints_path.clone());
            tokio::task::spawn_blocking(move || (Cache::load(&path), PrintCache::load(&prints_path)))
                .await
                .map_err(CoreError::invalid_arg)?
        };
        // Cached answers settle what they can even while MusicBrainz is off limits.
        self.isrc_confirm(scope, cache.data(now_epoch_ms())).await?;
        // The AcoustID matches of the files this pass looked at, by source.
        let mut prints: HashMap<String, Vec<PrintMatch>> = HashMap::new();
        loop {
            if self
                .apple_identity
                .lock()
                .mb_paused_until
                .is_some_and(|t| Instant::now() < t)
            {
                return Ok(());
            }
            let (Some(scope), Some(agent)) = (self.apple_scope(), self.musicbrainz_agent()) else {
                return Ok(());
            };
            let printing = self.acoustid_on().is_some();
            let mut known = cache.data(now_epoch_ms());
            known.prints = prints.clone();
            known.printing = printing;
            let db = self.app.db().clone();
            let needs = tokio::task::spawn_blocking(move || isrc::pending(&db, scope, &known, PER_ROUND))
                .await
                .map_err(CoreError::invalid_arg)??;
            if needs.is_empty() {
                return Ok(());
            }
            let asked = !(needs.isrcs.is_empty() && needs.releases.is_empty() && needs.recordings.is_empty());
            let mut pause = self.ask_musicbrainz(&agent, &needs, &mut cache).await;
            let mut answered = 0;
            if pause.is_none() && !needs.prints.is_empty() {
                let (n, refused) = self
                    .acoustid_prints(&needs.prints, &mut printed, &mut prints)
                    .await;
                answered = n;
                if let Some((reason, wait)) = refused {
                    self.apple_identity.lock().acoustid_paused_until = Some(Instant::now() + wait);
                    self.resume_identities_after(wait);
                    warn!(%reason, "AcoustID lookups paused");
                }
            }
            (cache, printed) = {
                let (path, prints_path) = (path.clone(), prints_path.clone());
                tokio::task::spawn_blocking(move || {
                    if let Err(error) = cache.save(&path) {
                        warn!(%error, "MusicBrainz ISRC answers not cached");
                    }
                    if answered > 0 {
                        if let Err(error) = printed.save(&prints_path) {
                            warn!(%error, "AcoustID answers not cached");
                        }
                    }
                    (cache, printed)
                })
                .await
                .map_err(CoreError::invalid_arg)?
            };
            let mut known = cache.data(now_epoch_ms());
            known.prints = prints.clone();
            known.printing = printing;
            self.isrc_confirm(scope, known).await?;
            if let Some((reason, wait)) = pause.take() {
                self.apple_identity.lock().mb_paused_until = Some(Instant::now() + wait);
                self.resume_identities_after(wait);
                warn!(%reason, "MusicBrainz ISRC lookups paused");
                return Ok(());
            }
            // Only files are left, and none could be answered: AcoustID is paused.
            if !asked && answered == 0 {
                return Ok(());
            }
        }
    }
    /// Asks every question in `needs`, recording each answer, until MusicBrainz refuses.
    async fn ask_musicbrainz(
        &self,
        agent: &str,
        needs: &isrc::MbNeeds,
        cache: &mut Cache,
    ) -> Option<(String, Duration)> {
        let stop = |f: Fetch| match f {
            Fetch::Throttled(r) => Some((r, THROTTLED_PAUSE)),
            Fetch::Failed(r) => Some((r, FAILED_PAUSE)),
            _ => None,
        };
        let mut queue: Vec<Vec<String>> = needs.isrcs.chunks(SEARCH_BATCH).map(<[_]>::to_vec).collect();
        while let Some(batch) = queue.pop() {
            if self.apple_scope().is_none() {
                return None;
            }
            let query = batch.iter().map(|c| format!("isrc:{c}")).collect::<Vec<_>>().join("%20OR%20");
            let url = format!("https://musicbrainz.org/ws/2/recording?query={query}&limit=100&fmt=json");
            let body = match self.musicbrainz_get(agent, &url).await {
                Fetch::Body(b) => b,
                Fetch::Missing => json!({"recordings":[]}),
                other => return stop(other),
            };
            let now = now_epoch_ms();
            match isrc::parse_isrc_search(&body, &batch) {
                // More recordings than one page: ask again in halves.
                Some((_, false)) if batch.len() > 1 => {
                    let half = batch.len() / 2;
                    queue.push(batch[half..].to_vec());
                    queue.push(batch[..half].to_vec());
                }
                Some((found, _)) => {
                    for (code, value) in found {
                        cache.isrcs.insert(code, Stamped { at: now, value });
                    }
                }
                None => {
                    for code in batch {
                        cache.isrcs.insert(code, Stamped { at: now, value: Vec::new() });
                    }
                }
            }
        }
        for batch in needs.recordings.chunks(SEARCH_BATCH) {
            if self.apple_scope().is_none() {
                return None;
            }
            let query = batch.iter().map(|id| format!("rid:{id}")).collect::<Vec<_>>().join("%20OR%20");
            let url = format!("https://musicbrainz.org/ws/2/recording?query={query}&limit=100&fmt=json");
            let body = match self.musicbrainz_get(agent, &url).await {
                Fetch::Body(b) => b,
                Fetch::Missing => json!({"recordings":[]}),
                other => return stop(other),
            };
            let now = now_epoch_ms();
            let found = isrc::parse_recording_search(&body, batch)
                .unwrap_or_else(|| batch.iter().map(|id| (id.clone(), None)).collect());
            for (id, value) in found {
                cache.recordings.insert(id, Stamped { at: now, value });
            }
        }
        for id in &needs.releases {
            if self.apple_scope().is_none() {
                return None;
            }
            let url = format!("https://musicbrainz.org/ws/2/release/{id}?inc=recordings+url-rels+release-groups&fmt=json");
            let value = match self.musicbrainz_get(agent, &url).await {
                Fetch::Body(b) => isrc::parse_release(&b),
                Fetch::Missing => None,
                other => return stop(other),
            };
            cache.releases.insert(id.clone(), Stamped { at: now_epoch_ms(), value });
        }
        None
    }
    /// One answer, after a couple of patient retries when MusicBrainz sheds load.
    async fn musicbrainz_get(&self, agent: &str, url: &str) -> Fetch {
        let mut fetch = self.musicbrainz_once(agent, url).await;
        for wait in THROTTLED_RETRIES {
            if !matches!(fetch, Fetch::Throttled(_)) {
                break;
            }
            tokio::time::sleep(wait).await;
            fetch = self.musicbrainz_once(agent, url).await;
        }
        fetch
    }
    async fn musicbrainz_once(&self, agent: &str, url: &str) -> Fetch {
        tokio::time::sleep(REQUEST_GAP).await;
        let headers = [
            ("User-Agent".to_owned(), agent.to_owned()),
            ("Accept".to_owned(), "application/json".to_owned()),
        ];
        let opts = SafeFetchOptions {
            max_bytes: MAX_BYTES,
            ..Default::default()
        };
        match self.http.get_safe(url, &headers, opts).await {
            // An unreadable answer is recorded as empty, so one odd page cannot stall the rest.
            Ok(r) if r.status == 200 => serde_json::from_slice(&r.body).map_or(Fetch::Missing, Fetch::Body),
            Ok(r) if r.status == 404 || r.status == 400 => Fetch::Missing,
            Ok(r) if r.status == 503 || r.status == 429 => Fetch::Throttled(format!("HTTP {}", r.status)),
            Ok(r) => Fetch::Failed(format!("HTTP {}", r.status)),
            Err(error) => Fetch::Failed(error.to_string()),
        }
    }
}
