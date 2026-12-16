//! Artist pictures and biographies from the store's artist pages, for identities that already
//! carry a store artist ID. Pages are requested one at a time, kept in a cache, and paused after
//! the store refuses. Only the artist's own picture is taken: the album cover the store shows
//! when it has none is never stored as a photo.
use super::*;
use std::collections::BTreeSet;
use std::time::{Duration, Instant};
use twilight_db::music_identity::apple_artist::{self, AppleArtistPage};
use twilight_plugins::proxy::SafeFetchOptions;

const CACHE_FILE: &str = "apple-artist-pages.json";
const CACHE_LIMIT: usize = 20_000;
/// A page is read again after this long.
const REFRESH_MS: i64 = 30 * 24 * 3600 * 1000;
const REQUEST_GAP: Duration = Duration::from_millis(1200);
const REFUSED_PAUSE: Duration = Duration::from_secs(3600);
const PAGES_PER_ROUND: usize = 24;
/// The store's picture template, sized for the round artist window.
const PICTURE_SIZE: &str = "1000x1000cc.jpg";

#[derive(Default, Serialize, Deserialize)]
struct Cache {
    artists: BTreeMap<String, AppleArtistPage>,
}
impl Cache {
    fn load(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }
    fn save(&mut self, path: &Path) -> std::io::Result<()> {
        if self.artists.len() > CACHE_LIMIT {
            let mut ages: Vec<_> = self
                .artists
                .iter()
                .map(|(k, v)| (v.retrieved_at, k.clone()))
                .collect();
            ages.sort();
            for (_, k) in ages.into_iter().take(self.artists.len() - CACHE_LIMIT) {
                self.artists.remove(&k);
            }
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec(self)?)?;
        std::fs::rename(tmp, path)
    }
}

enum Fetch {
    Page(AppleArtistPage),
    /// The page answered but carried no artist header (a storefront redirect, a new format).
    Unreadable,
    /// The store refused, throttled or could not be reached.
    Pause(String),
}

fn metadata_enabled() -> bool {
    std::env::var("TWILIGHT_METADATA_ENABLED").map_or(true, |s| s == "1")
}

/// The store's size placeholder at the end of every picture URL.
const TEMPLATE: &str = "{w}x{h}{c}.{f}";

/// Every picture the page shows outside the artist header: album, song and video covers.
fn other_pictures(sections: &[Value]) -> BTreeSet<&str> {
    fn walk<'a>(v: &'a Value, out: &mut BTreeSet<&'a str>) {
        match v {
            Value::String(s) => {
                if let Some(base) = s.strip_suffix(TEMPLATE) {
                    out.insert(base);
                }
            }
            Value::Array(a) => a.iter().for_each(|x| walk(x, out)),
            Value::Object(o) => o.values().for_each(|x| walk(x, out)),
            _ => {}
        }
    }
    let mut out = BTreeSet::new();
    for s in sections.iter().filter(|s| s["itemKind"] != "artistDetailHeader") {
        walk(s, &mut out);
    }
    out
}

/// The artist's own picture; `None` when the store only has an album cover to show, whether as
/// the header's stand-in or as a picture the page also uses for a release.
fn picture(header: &Value, others: &BTreeSet<&str>) -> Option<String> {
    let url = header["artwork"]["dictionary"]["url"].as_str()?;
    let base = url.strip_suffix(TEMPLATE)?;
    let cover = header["fallbackArtwork"]["dictionary"]["url"].as_str();
    if cover.is_some_and(|c| c == url || c.strip_suffix(TEMPLATE) == Some(base))
        || others.contains(base)
        || !url.starts_with("https://")
        || !url.split('/').nth(2).is_some_and(|h| h.ends_with(".mzstatic.com"))
        || base.contains(['{', '}'])
    {
        return None;
    }
    Some(format!("{base}{PICTURE_SIZE}"))
}

fn count(text: &str, lo: char, hi: char) -> usize {
    text.chars().filter(|c| (lo..=hi).contains(c)).count()
}
/// The biography's language, from the storefront that wrote it and the script it is in.
fn language(storefront: &str, bio: &str) -> &'static str {
    let han = count(bio, '\u{4e00}', '\u{9fff}');
    // Kana without the middle dot and long-vowel mark, which Chinese text also uses.
    let kana = count(bio, '\u{3040}', '\u{30fa}');
    let hangul = count(bio, '\u{ac00}', '\u{d7af}');
    // Chinese text may quote a Japanese title; Japanese prose is far richer in kana.
    let chinese = han > 0 && kana * 3 < han;
    let latin_only = han + kana + hangul == 0 && bio.chars().any(|c| c.is_ascii_alphabetic());
    match storefront {
        "cn" | "sg" if chinese => "zh-Hans",
        "tw" | "hk" | "mo" if chinese => "zh-Hant",
        "jp" if kana + han > 0 => "ja",
        "kr" if hangul > 0 => "ko",
        _ if latin_only => "en",
        _ => "und",
    }
}

fn is_artist_url(url: &str, id: &str) -> bool {
    url.starts_with("https://music.apple.com/")
        && url.contains("/artist/")
        && url.trim_end_matches('/').rsplit('/').next() == Some(id)
}

/// Reads the artist header of a store artist page for `id`.
fn artist_page(html: &str, id: &str, now: i64) -> Option<AppleArtistPage> {
    let at = html
        .find("id=\"serialized-server-data\"")
        .or_else(|| html.find("id=serialized-server-data"))?;
    let open = at + html[at..].find('>')? + 1;
    let close = open + html[open..].find("</script>")?;
    let data: Value = serde_json::from_str(html[open..close].trim()).ok()?;
    for page in data["data"].as_array()? {
        let body = &page["data"];
        let descriptor = &page["intent"]["contentDescriptor"];
        let sections = body["sections"].as_array().map_or(&[][..], Vec::as_slice);
        let Some(header) = sections
            .iter()
            .filter(|s| s["itemKind"] == "artistDetailHeader")
            .flat_map(|s| s["items"].as_array().into_iter().flatten())
            .find(|item| item["id"].as_str() == Some(id))
        else {
            continue;
        };
        let url = [&body["canonicalURL"], &descriptor["url"]]
            .into_iter()
            .filter_map(Value::as_str)
            .find(|u| is_artist_url(u, id))?;
        let storefront = descriptor["locale"]["storefront"]
            .as_str()
            .or_else(|| url.split('/').nth(3))
            .unwrap_or_default();
        let bio = header["bio"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.chars().take(apple_artist::BIO_LIMIT).collect::<String>());
        return Some(AppleArtistPage {
            url: url.to_owned(),
            language: bio
                .as_deref()
                .map_or("und", |b| language(storefront, b))
                .to_owned(),
            photo: picture(header, &other_pictures(sections)),
            bio,
            retrieved_at: now,
        });
    }
    None
}

impl TwilightRuntime {
    async fn apple_artist_apply(&self, cache: &Cache) -> CoreResult<()> {
        let db = self.app.db().clone();
        let pages = cache.artists.clone();
        let changed = tokio::task::spawn_blocking(move || {
            apple_artist::apply(&db, &pages, now_epoch_ms())
        })
        .await
        .map_err(CoreError::invalid_arg)??;
        if changed > 0 {
            tracing::info!(changed, "Apple artist pictures and biographies");
        }
        Ok(())
    }
    /// Pictures and biographies for confirmed artists that carry a store artist ID.
    pub(super) async fn apple_artist_pass(&self) -> CoreResult<()> {
        if !metadata_enabled() || self.apple_scope().is_none() {
            return Ok(());
        }
        let path = self.config.paths.cache_dir.join(CACHE_FILE);
        let mut cache = {
            let path = path.clone();
            tokio::task::spawn_blocking(move || Cache::load(&path))
                .await
                .map_err(CoreError::invalid_arg)?
        };
        self.apple_artist_apply(&cache).await?;
        // Pages that answered without an artist header wait for the next pass.
        let mut unreadable = BTreeSet::new();
        loop {
            if self
                .apple_identity
                .lock()
                .artist_paused_until
                .is_some_and(|t| Instant::now() < t)
                || !metadata_enabled()
                || self.apple_scope().is_none()
            {
                return Ok(());
            }
            let db = self.app.db().clone();
            let ids = tokio::task::spawn_blocking(move || apple_artist::artist_ids(&db))
                .await
                .map_err(CoreError::invalid_arg)??;
            let now = now_epoch_ms();
            // Never-read artists first, then the stalest pages.
            let mut due: Vec<(i64, String)> = ids
                .into_iter()
                .filter(|id| !unreadable.contains(id))
                .filter_map(|id| match cache.artists.get(&id) {
                    None => Some((i64::MIN, id)),
                    Some(p) if now - p.retrieved_at >= REFRESH_MS => Some((p.retrieved_at, id)),
                    Some(_) => None,
                })
                .collect();
            if due.is_empty() {
                return Ok(());
            }
            due.sort();
            due.truncate(PAGES_PER_ROUND);
            let mut refused = None;
            for (_, id) in &due {
                if self.apple_scope().is_none() {
                    break;
                }
                match self.fetch_artist_page(id).await {
                    Fetch::Page(page) => {
                        cache.artists.insert(id.clone(), page);
                    }
                    Fetch::Unreadable => {
                        unreadable.insert(id.clone());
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
                        warn!(%error, "Apple artist pages not cached");
                    }
                    cache
                })
                .await
                .map_err(CoreError::invalid_arg)?
            };
            self.apple_artist_apply(&cache).await?;
            if let Some(reason) = refused {
                self.apple_identity.lock().artist_paused_until =
                    Some(Instant::now() + REFUSED_PAUSE);
                self.resume_identities_after(REFUSED_PAUSE);
                warn!(%reason, "Apple artist pages paused");
                return Ok(());
            }
        }
    }
    async fn fetch_artist_page(&self, id: &str) -> Fetch {
        let headers = [
            ("User-Agent".to_owned(), "Mozilla/5.0".to_owned()),
            ("Accept".to_owned(), "text/html".to_owned()),
        ];
        // The storefront in the app's language first. Outside its region the store may send the
        // request to its home page instead, so the other one is asked next.
        let storefronts = match self.app.resolved_locale() {
            crate::i18n::AppLocale::ZhCn => ["cn", "us"],
            crate::i18n::AppLocale::EnUs => ["us", "cn"],
        };
        let mut missing = 0;
        for storefront in storefronts {
            let opts = SafeFetchOptions {
                max_bytes: 4 * 1024 * 1024,
                ..Default::default()
            };
            let url = format!("https://music.apple.com/{storefront}/artist/{id}");
            match self.http.get_safe(&url, &headers, opts).await {
                Ok(r) if r.status == 200 => {
                    if let Some(page) =
                        artist_page(&String::from_utf8_lossy(&r.body), id, now_epoch_ms())
                    {
                        return Fetch::Page(page);
                    }
                }
                Ok(r) if r.status == 404 || r.status == 410 => missing += 1,
                Ok(r) => return Fetch::Pause(format!("HTTP {}", r.status)),
                Err(error) => return Fetch::Pause(error.to_string()),
            }
        }
        if missing == storefronts.len() {
            // Withdrawn from the store: whatever it said before no longer applies.
            Fetch::Page(AppleArtistPage {
                retrieved_at: now_epoch_ms(),
                ..Default::default()
            })
        } else {
            Fetch::Unreadable
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn page(header: Value, storefront: &str) -> String {
        let data = json!({"data":[{
            "intent":{"$kind":"ArtistDetailPageIntent","contentDescriptor":{"kind":"artist",
                "url":format!("https://music.apple.com/{storefront}/artist/x/42"),
                "identifiers":{"storeAdamID":"42"},"locale":{"storefront":storefront,"language":null}}},
            "data":{"canonicalURL":format!("https://music.apple.com/{storefront}/artist/x/42"),
                "sections":[
                    {"itemKind":"trackLockup","items":[{"id":"42","bio":"not the header"}]},
                    {"itemKind":"artistDetailHeader","items":[header]}]}}]});
        format!(
            r#"<html><script type="application/json" id="serialized-server-data">{data}</script></html>"#
        )
    }
    const ART: &str = "https://is1-ssl.mzstatic.com/image/thumb/AMCArtistImages/v4/a.png/{w}x{h}{c}.{f}";
    const COVER: &str = "https://is1-ssl.mzstatic.com/image/thumb/Music/v4/c.jpg/{w}x{h}{c}.{f}";

    #[test]
    fn reads_the_artist_picture_and_biography() {
        let html = page(
            json!({"id":"42","title":"X","bio":" 日本的二人组。\n\n第二段 ",
                "artwork":{"dictionary":{"url":ART}},"fallbackArtwork":{"dictionary":{"url":COVER}}}),
            "cn",
        );
        let p = artist_page(&html, "42", 7).unwrap();
        assert_eq!(p.url, "https://music.apple.com/cn/artist/x/42");
        assert_eq!(
            p.photo.as_deref(),
            Some("https://is1-ssl.mzstatic.com/image/thumb/AMCArtistImages/v4/a.png/1000x1000cc.jpg")
        );
        assert_eq!(p.bio.as_deref(), Some("日本的二人组。\n\n第二段"));
        assert_eq!((p.language.as_str(), p.retrieved_at), ("zh-Hans", 7));
    }

    #[test]
    fn never_takes_an_album_cover_for_the_artist() {
        // Without its own picture the store fills the header with an album cover.
        let html = page(
            json!({"id":"42","bio":"","artwork":null,"fallbackArtwork":{"dictionary":{"url":COVER}}}),
            "cn",
        );
        let p = artist_page(&html, "42", 1).unwrap();
        assert_eq!((p.photo, p.bio), (None, None));
        let same = page(
            json!({"id":"42","artwork":{"dictionary":{"url":COVER}},"fallbackArtwork":{"dictionary":{"url":COVER}}}),
            "cn",
        );
        assert_eq!(artist_page(&same, "42", 1).unwrap().photo, None);
        let elsewhere = page(
            json!({"id":"42","artwork":{"dictionary":{"url":"https://example.com/a/{w}x{h}{c}.{f}"}}}),
            "cn",
        );
        assert_eq!(artist_page(&elsewhere, "42", 1).unwrap().photo, None);
        // A header picture the page also shows for a release is that release's cover.
        let release = page(
            json!({"id":"42","artwork":{"dictionary":{"url":ART}}}),
            "cn",
        )
        .replace(r#""bio":"not the header""#, &format!(r#""artwork":{{"dictionary":{{"url":"{ART}"}}}}"#));
        assert!(release.matches(ART).count() == 2);
        assert_eq!(artist_page(&release, "42", 1).unwrap().photo, None);
    }

    #[test]
    fn another_artist_or_a_store_home_page_is_not_read() {
        let html = page(json!({"id":"42","bio":"English text."}), "us");
        assert!(artist_page(&html, "43", 1).is_none());
        assert_eq!(artist_page(&html, "42", 1).unwrap().language, "en");
        assert!(artist_page("<html><body>Apple Music</body></html>", "42", 1).is_none());
    }

    #[test]
    fn biography_language_follows_storefront_and_script() {
        assert_eq!(language("cn", "华语歌手"), "zh-Hans");
        assert_eq!(language("tw", "華語歌手"), "zh-Hant");
        assert_eq!(language("cn", "Plain English bio"), "en");
        assert_eq!(language("jp", "日本のバンド"), "ja");
        assert_eq!(language("cn", "日本のバンド"), "und");
        // A Chinese biography quoting one Japanese song title is still Chinese.
        assert_eq!(language("cn", "日本二人组，代表作《夜に駆ける》，在全球流媒体平台上播放量很高，成为现象级作品。"), "zh-Hans");
        assert_eq!(language("cn", "Ayase・ikura 组成的二人组"), "zh-Hans");
        assert_eq!(language("us", "English"), "en");
    }
}
