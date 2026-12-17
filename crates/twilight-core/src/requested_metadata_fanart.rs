//! Artist pictures from fanart.tv for confirmed artists that carry a MusicBrainz artist ID and
//! have no picture from another source, so only what the library is missing is asked for.
//! Requests go out one at a time under the app's project key, answers are cached, and work
//! pauses after the site refuses or cannot be reached.
use super::*;
use std::collections::BTreeSet;
use std::time::{Duration, Instant};
use twilight_db::music_identity::fanart_artist::{self, FanartArtist};
use twilight_plugins::proxy::SafeFetchOptions;

const CACHE_FILE: &str = "fanarttv-artists.json";
const CACHE_LIMIT: usize = 20_000;
/// A picture is checked again after this long.
const REFRESH_MS: i64 = 30 * 24 * 3600 * 1000;
/// An artist without pictures is asked again sooner: new uploads appear within about a week.
const RETRY_EMPTY_MS: i64 = 14 * 24 * 3600 * 1000;
const REQUEST_GAP: Duration = Duration::from_millis(1000);
const REFUSED_PAUSE: Duration = Duration::from_secs(3600);
const ARTISTS_PER_ROUND: usize = 24;
const API: &str = "https://webservice.fanart.tv/v3.2/music/";

#[derive(Default, Serialize, Deserialize)]
struct Cache {
    artists: BTreeMap<String, FanartArtist>,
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
    Answer(FanartArtist),
    /// The site answered with something that is not an artist record.
    Unreadable,
    /// The site refused, throttled or could not be reached.
    Pause(String),
}

fn key_ok(key: &str) -> bool {
    (16..=64).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_alphanumeric())
}
fn project_key() -> Option<String> {
    std::env::var("TWILIGHT_METADATA_FANARTTV_KEY")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| key_ok(s))
}
/// A personal key the user got from fanart.tv shows new pictures sooner; optional.
fn client_key() -> Option<String> {
    std::env::var("TWILIGHT_METADATA_FANARTTV_CLIENT_KEY")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| key_ok(s))
}

fn is_mbid(id: &str) -> bool {
    id.len() == 36
        && id.char_indices().all(|(i, c)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                c == '-'
            } else {
                c.is_ascii_hexdigit()
            }
        })
}

/// The artist thumbnail the site's users like best, served from the site's own image host.
/// Backgrounds, logos and banners are not portraits and are never taken.
fn thumbnail(v: &Value) -> Option<String> {
    let mut best: Option<(i64, &str)> = None;
    for t in v["artistthumb"].as_array()? {
        let Some(url) = t["url"].as_str() else {
            continue;
        };
        let host = url.strip_prefix("https://").and_then(|r| r.split('/').next());
        if !host.is_some_and(|h| h.ends_with(".fanart.tv"))
            || url.contains(['?', '#', '"', '\'', ' ', '\\'])
        {
            continue;
        }
        let likes = t["likes"]
            .as_str()
            .and_then(|s| s.trim().parse().ok())
            .or_else(|| t["likes"].as_i64())
            .unwrap_or(0);
        // Ties keep the site's own order.
        if best.is_none_or(|(l, _)| likes > l) {
            best = Some((likes, url));
        }
    }
    best.map(|(_, url)| url.to_owned())
}

/// Reads the site's answer for `mbid`.
fn answer(body: &[u8], mbid: &str, now: i64) -> Option<FanartArtist> {
    let v: Value = serde_json::from_slice(body).ok()?;
    if !v.is_object() {
        return None;
    }
    // A record filed under another MusicBrainz artist is no picture of this one.
    let same = v["mbid_id"]
        .as_str()
        .is_none_or(|id| id.eq_ignore_ascii_case(mbid));
    Some(FanartArtist {
        photo: if same { thumbnail(&v) } else { None },
        retrieved_at: now,
    })
}

impl TwilightRuntime {
    /// Whether fanart.tv pictures may be fetched and shown: the app's metadata policy allows
    /// it, the user has not turned the source off and a project key is available.
    pub(crate) fn fanart_allowed(&self) -> bool {
        std::env::var("TWILIGHT_METADATA_ENABLED").map_or(true, |s| s == "1")
            && std::env::var("TWILIGHT_METADATA_FANARTTV").map_or(true, |s| s != "0")
            && self.app.settings().snapshot().music_identification.fanart != Some(false)
            && project_key().is_some()
    }
    async fn fanart_apply(&self, cache: &Cache) -> CoreResult<()> {
        let db = self.app.db().clone();
        let artists = cache.artists.clone();
        let changed = tokio::task::spawn_blocking(move || {
            fanart_artist::apply(&db, &artists, now_epoch_ms())
        })
        .await
        .map_err(CoreError::invalid_arg)??;
        if changed > 0 {
            tracing::info!(changed, "fanart.tv artist pictures");
        }
        Ok(())
    }
    /// Pictures for confirmed artists that carry a MusicBrainz ID and have none from elsewhere.
    pub(super) async fn fanart_artist_pass(&self) -> CoreResult<()> {
        if !self.fanart_allowed() || self.apple_scope().is_none() {
            return Ok(());
        }
        let path = self.config.paths.cache_dir.join(CACHE_FILE);
        let mut cache = {
            let path = path.clone();
            tokio::task::spawn_blocking(move || Cache::load(&path))
                .await
                .map_err(CoreError::invalid_arg)?
        };
        self.fanart_apply(&cache).await?;
        // Answers that could not be read wait for the next pass.
        let mut unreadable = BTreeSet::new();
        loop {
            if self
                .apple_identity
                .lock()
                .fanart_paused_until
                .is_some_and(|t| Instant::now() < t)
                || !self.fanart_allowed()
                || self.apple_scope().is_none()
            {
                return Ok(());
            }
            let Some(key) = project_key() else {
                return Ok(());
            };
            let db = self.app.db().clone();
            let ids = tokio::task::spawn_blocking(move || fanart_artist::artist_ids(&db))
                .await
                .map_err(CoreError::invalid_arg)??;
            let now = now_epoch_ms();
            // Never-asked artists first, then the stalest answers.
            let mut due: Vec<(i64, String)> = ids
                .into_iter()
                .filter(|id| is_mbid(id) && !unreadable.contains(id))
                .filter_map(|id| match cache.artists.get(&id) {
                    None => Some((i64::MIN, id)),
                    Some(a) => {
                        let wait = if a.photo.is_some() { REFRESH_MS } else { RETRY_EMPTY_MS };
                        (now - a.retrieved_at >= wait).then_some((a.retrieved_at, id))
                    }
                })
                .collect();
            if due.is_empty() {
                return Ok(());
            }
            due.sort();
            due.truncate(ARTISTS_PER_ROUND);
            let mut refused = None;
            for (_, id) in &due {
                if !self.fanart_allowed() || self.apple_scope().is_none() {
                    break;
                }
                match self.fetch_fanart(id, &key).await {
                    Fetch::Answer(artist) => {
                        cache.artists.insert(id.clone(), artist);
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
                        warn!(%error, "fanart.tv answers not cached");
                    }
                    cache
                })
                .await
                .map_err(CoreError::invalid_arg)?
            };
            self.fanart_apply(&cache).await?;
            if let Some(reason) = refused {
                self.apple_identity.lock().fanart_paused_until =
                    Some(Instant::now() + REFUSED_PAUSE);
                self.resume_identities_after(REFUSED_PAUSE);
                warn!(%reason, "fanart.tv artist pictures paused");
                return Ok(());
            }
        }
    }
    async fn fetch_fanart(&self, mbid: &str, key: &str) -> Fetch {
        let agent = self
            .musicbrainz_agent()
            .unwrap_or_else(|| "TwilightEcho/1.3.1".to_owned());
        let mut headers = vec![
            ("User-Agent".to_owned(), agent),
            ("Accept".to_owned(), "application/json".to_owned()),
            ("api-key".to_owned(), key.to_owned()),
        ];
        if let Some(client) = client_key() {
            headers.push(("client-key".to_owned(), client));
        }
        let opts = SafeFetchOptions {
            max_bytes: 2 * 1024 * 1024,
            ..Default::default()
        };
        let url = format!("{API}{mbid}");
        match self.http.get_safe(&url, &headers, opts).await {
            Ok(r) if r.status == 200 => match answer(&r.body, mbid, now_epoch_ms()) {
                Some(artist) => Fetch::Answer(artist),
                None => Fetch::Unreadable,
            },
            // The site has nothing for this artist yet.
            Ok(r) if r.status == 404 => Fetch::Answer(FanartArtist {
                photo: None,
                retrieved_at: now_epoch_ms(),
            }),
            Ok(r) => Fetch::Pause(format!("HTTP {}", r.status)),
            Err(error) => Fetch::Pause(error.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const MBID: &str = "cc197bad-dc9c-440d-a5b5-d52ba2e14234";

    #[test]
    fn takes_the_best_liked_artist_thumbnail_only() {
        let v = json!({
            "name": "X", "mbid_id": MBID,
            "artistbackground": [{"id":"1","url":"https://assets.fanart.tv/fanart/bg.jpg","likes":"9"}],
            "hdmusiclogo": [{"id":"2","url":"https://assets.fanart.tv/fanart/logo.png","likes":"9"}],
            "artistthumb": [
                {"id":"3","url":"https://assets.fanart.tv/fanart/a.jpg","likes":"2"},
                {"id":"4","url":"https://assets.fanart.tv/fanart/b.jpg","likes":"5"},
                {"id":"5","url":"https://assets.fanart.tv/fanart/c.jpg","likes":"5"},
                {"id":"6","url":"https://example.com/fanart/d.jpg","likes":"50"},
                {"id":"7","url":"http://assets.fanart.tv/fanart/e.jpg","likes":"50"}
            ]
        });
        let a = answer(v.to_string().as_bytes(), MBID, 7).unwrap();
        assert_eq!(a.photo.as_deref(), Some("https://assets.fanart.tv/fanart/b.jpg"));
        assert_eq!(a.retrieved_at, 7);
        // Upper-case IDs in the answer are the same artist.
        let upper = json!({"mbid_id": MBID.to_uppercase(), "artistthumb": v["artistthumb"]});
        assert!(answer(upper.to_string().as_bytes(), MBID, 1).unwrap().photo.is_some());
    }

    #[test]
    fn logos_and_other_artists_are_no_portrait() {
        let logos = json!({"mbid_id": MBID, "hdmusiclogo": [{"url":"https://assets.fanart.tv/fanart/l.png","likes":"1"}]});
        assert_eq!(answer(logos.to_string().as_bytes(), MBID, 1).unwrap().photo, None);
        let other = json!({"mbid_id": "00000000-0000-4000-8000-000000000001",
            "artistthumb": [{"url":"https://assets.fanart.tv/fanart/a.jpg","likes":"1"}]});
        assert_eq!(answer(other.to_string().as_bytes(), MBID, 1).unwrap().photo, None);
        assert!(answer(b"<html>busy</html>", MBID, 1).is_none());
        assert!(answer(b"[]", MBID, 1).is_none());
    }

    #[test]
    fn keys_and_ids_are_checked_before_any_request() {
        let example = "a".repeat(32);
        assert!(key_ok(&example));
        assert!(!key_ok("short"));
        assert!(!key_ok(&format!("{example}&x=1")));
        assert!(is_mbid(MBID));
        assert!(!is_mbid("cc197bad-dc9c-440d-a5b5-d52ba2e1423/"));
        assert!(!is_mbid("../music/cc197bad-dc9c-440d-a5b5-d52ba2e1"));
    }
}
