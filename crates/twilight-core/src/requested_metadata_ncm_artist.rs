//! NetEase artist IDs for confirmed artists, read from the credits of the NetEase songs that
//! are the library's recordings. Only runs while the user has the NetEase provider enabled for
//! metadata.
//!
//! The songs come from two places: the ones the metadata owner matched, whose details are asked
//! for in small batches, and, for recordings the owner found nothing for, a search through the
//! NetEase provider, which paces and caps its own requests. At most 300 searches go out in an
//! hour, a round at a time, and the identification of new imports goes first between rounds.
//! Every answer is cached, a search is never repeated for the same words unless it found
//! nothing a month ago, and all work pauses after NetEase refuses. The pictures and biographies then come through the usual enrichment
//! of the NetEase provider, by that ID.
use super::*;
use std::time::{Duration, Instant};
use twilight_db::music_identity::ncm_artist::{self, NcmCredit, NcmKnown, NcmQuery, NcmSong};
use twilight_plugins::proxy::SafeFetchOptions;

const CACHE_FILE: &str = "ncm-song-credits.json";
const CACHE_LIMIT: usize = 100_000;
const SEARCH_CACHE_LIMIT: usize = 50_000;
/// Raised when the cache starts keeping more of a song; songs read before are read again.
const CACHE_REV: u32 = 2;
/// A song NetEase did not return, or a search that found nothing, is asked again after this.
const RETRY_EMPTY_MS: i64 = 30 * 24 * 3600 * 1000;
const SONGS_PER_REQUEST: usize = 50;
const REQUESTS_PER_ROUND: usize = 10;
const REQUEST_GAP: Duration = Duration::from_millis(1500);
const SEARCHES_PER_ROUND: usize = 20;
const SEARCH_RESULTS: u64 = 10;
const SEARCH_GAP: Duration = Duration::from_secs(2);
const SEARCHES_PER_HOUR: usize = 300;
const HOUR_MS: i64 = 3600 * 1000;
const SEARCH_METHOD: &str = "searchRecordingIdentities";
const REFUSED_PAUSE: Duration = Duration::from_secs(3600);
/// The key of the NetEase provider in the metadata contexts the user granted, and its ID.
const PROVIDER_CONTEXT: &str = "ncm";

#[derive(Default, Serialize, Deserialize)]
struct Cache {
    #[serde(default)]
    songs: BTreeMap<String, Cached>,
    /// The songs a search returned, by recording.
    #[serde(default)]
    searches: BTreeMap<String, Searched>,
    /// When the searches of the last hour went out.
    #[serde(default)]
    sent: Vec<i64>,
}
#[derive(Serialize, Deserialize)]
struct Cached {
    #[serde(flatten)]
    song: NcmSong,
    at: i64,
    #[serde(default)]
    rev: u32,
}
#[derive(Serialize, Deserialize)]
struct Searched {
    keywords: String,
    songs: Vec<String>,
    at: i64,
}
fn trim_oldest<V>(map: &mut BTreeMap<String, V>, limit: usize, at: impl Fn(&V) -> i64) {
    if map.len() <= limit {
        return;
    }
    let mut ages: Vec<_> = map.iter().map(|(k, v)| (at(v), k.clone())).collect();
    ages.sort();
    for (_, k) in ages.into_iter().take(map.len() - limit) {
        map.remove(&k);
    }
}
impl Cache {
    fn load(path: &Path) -> Self {
        let mut cache: Self = std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        // Kept before the times were: the searches still on record stand for them.
        if cache.sent.is_empty() {
            cache.sent = cache.searches.values().map(|s| s.at).collect();
        }
        cache
    }
    fn save(&mut self, path: &Path) -> std::io::Result<()> {
        trim_oldest(&mut self.songs, CACHE_LIMIT, |c| c.at);
        trim_oldest(&mut self.searches, SEARCH_CACHE_LIMIT, |s| s.at);
        let now = now_epoch_ms();
        self.sent.retain(|&at| at <= now && now - at < HOUR_MS);
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec(self)?)?;
        std::fs::rename(tmp, path)
    }
    /// What is known: every song with credits, recent answers without, and the searches.
    fn known(&self, now: i64) -> NcmKnown {
        NcmKnown {
            songs: self
                .songs
                .iter()
                .filter(|(_, c)| !c.song.credits.is_empty() || now - c.at < RETRY_EMPTY_MS)
                .map(|(k, c)| (k.clone(), c.song.clone()))
                .collect(),
            searched: self
                .searches
                .iter()
                .map(|(k, s)| (k.clone(), s.songs.clone()))
                .collect(),
        }
    }
    /// Whether the song was read recently enough, and fully enough, not to be read again.
    fn fresh(&self, song: &str, now: i64) -> bool {
        self.songs.get(song).is_some_and(|c| {
            c.rev >= CACHE_REV && (!c.song.credits.is_empty() || now - c.at < RETRY_EMPTY_MS)
        })
    }
    /// Whether the recording was searched for under these words already.
    fn searched(&self, q: &NcmQuery, now: i64) -> bool {
        self.searches.get(&q.recording).is_some_and(|s| {
            s.keywords == q.keywords && (!s.songs.is_empty() || now - s.at < RETRY_EMPTY_MS)
        })
    }
    /// How many more searches the last hour leaves room for, and when the next one is free.
    fn search_room(&mut self, now: i64) -> (usize, i64) {
        self.sent.retain(|&at| at <= now && now - at < HOUR_MS);
        self.sent.sort_unstable();
        let room = SEARCHES_PER_HOUR.saturating_sub(self.sent.len());
        let free_at = (self.sent.len())
            .checked_sub(SEARCHES_PER_HOUR)
            .map_or(now, |i| self.sent[i] + HOUR_MS);
        (room, free_at)
    }
    fn put(&mut self, id: String, song: NcmSong, at: i64) {
        self.songs.insert(
            id,
            Cached {
                song,
                at,
                rev: CACHE_REV,
            },
        );
    }
}

/// Why a round ended early.
enum Stop {
    /// NetEase refused, throttled or could not be reached.
    Refused(String),
    /// The user turned the NetEase provider or automatic identification off.
    Revoked,
}

fn metadata_enabled() -> bool {
    std::env::var("TWILIGHT_METADATA_ENABLED").map_or(true, |s| s == "1")
}

fn native(v: &Value) -> Option<String> {
    v.as_u64()
        .map(|n| n.to_string())
        .or_else(|| v.as_str().map(str::to_owned))
        .filter(|s| ncm_artist::native_id(s))
}
fn text(v: &Value) -> Option<String> {
    v.as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}
/// The other names NetEase lists for an artist, under any of the fields its answers use.
fn aliases(a: &Value) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let lists = ["aliases", "alias", "alia", "tns", "transNames"]
        .into_iter()
        .flat_map(|k| a[k].as_array().into_iter().flatten());
    for name in lists.chain(std::iter::once(&a["trans"])).filter_map(text) {
        if !out.contains(&name) && out.len() < 32 {
            out.push(name);
        }
    }
    out
}
/// A credited artist; artists NetEase has no page for carry ID 0 and cannot be linked.
fn credit(a: &Value) -> Option<NcmCredit> {
    Some(NcmCredit {
        id: native(&a["id"])?,
        name: text(&a["name"])?,
        aliases: aliases(a),
    })
}
fn credits(list: &Value) -> Vec<NcmCredit> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(credit)
        .collect()
}

/// Each song of a song-detail answer. `None` when the answer is not one.
fn song_details(body: &[u8]) -> Option<BTreeMap<String, NcmSong>> {
    let v: Value = serde_json::from_slice(body).ok()?;
    if v["code"].as_i64() != Some(200) {
        return None;
    }
    Some(
        v["songs"]
            .as_array()?
            .iter()
            .filter_map(|s| {
                let artists = s.get("artists").or_else(|| s.get("ar"))?;
                let song = NcmSong {
                    credits: credits(artists),
                    title: text(&s["name"]),
                    duration_ms: s["duration"]
                        .as_u64()
                        .or_else(|| s["dt"].as_u64())
                        .filter(|d| *d > 0),
                    album: text(&s["album"]["name"]).or_else(|| text(&s["al"]["name"])),
                };
                Some((native(&s["id"])?, song))
            })
            .collect(),
    )
}
/// The songs of a provider search answer, in its order. `None` when the answer is not one.
fn search_songs(v: &Value) -> Option<Vec<(String, NcmSong)>> {
    Some(
        v["items"]
            .as_array()?
            .iter()
            .filter_map(|s| {
                let song = NcmSong {
                    credits: credits(&s["artists"]),
                    title: text(&s["title"]),
                    duration_ms: s["durationSeconds"]
                        .as_f64()
                        .filter(|d| d.is_finite() && *d > 0.0)
                        .map(|d| (d * 1000.0).round() as u64),
                    album: text(&s["album"]["title"]),
                };
                Some((native(&s["id"])?, song))
            })
            .collect(),
    )
}

impl TwilightRuntime {
    /// Whether the user lets the NetEase provider fill in metadata.
    async fn ncm_granted(&self) -> CoreResult<bool> {
        Ok(self
            .effective_album_contexts()
            .await?
            .contains_key(PROVIDER_CONTEXT))
    }
    async fn ncm_allowed(&self) -> CoreResult<bool> {
        Ok(self.apple_scope().is_some() && self.ncm_granted().await?)
    }
    fn ncm_paused(&self) -> bool {
        self.apple_identity
            .lock()
            .ncm_paused_until
            .is_some_and(|t| Instant::now() < t)
    }
    /// Runs the passes again when the hour's searches leave room, once for every wait.
    fn ncm_search_later(&self, wait: Duration) {
        let at = Instant::now() + wait;
        {
            let mut work = self.apple_identity.lock();
            if work.ncm_searches_at.is_some_and(|t| t > Instant::now()) {
                return;
            }
            work.ncm_searches_at = Some(at);
        }
        self.resume_identities_after(wait);
        tracing::info!(wait_secs = wait.as_secs(), "NetEase recording searches wait for the hour");
    }
    fn ncm_pause(&self, reason: &str) {
        self.apple_identity.lock().ncm_paused_until = Some(Instant::now() + REFUSED_PAUSE);
        self.resume_identities_after(REFUSED_PAUSE);
        warn!(%reason, "NetEase artist identities paused");
    }
    /// The plugin serving NetEase metadata searches, while it is enabled.
    async fn ncm_search_owner(&self) -> CoreResult<Option<String>> {
        Ok(self
            .metadata_inventory()
            .await?
            .into_iter()
            .find(|p| {
                p["id"] == PROVIDER_CONTEXT
                    && p["enabled"] == true
                    && p["supportedMethods"]
                        .as_array()
                        .is_some_and(|m| m.iter().any(|x| x == SEARCH_METHOD))
            })
            .and_then(|p| p["owner"].as_str().map(str::to_owned)))
    }
    async fn ncm_save(&self, mut cache: Cache, path: &Path) -> CoreResult<Cache> {
        let path = path.to_owned();
        tokio::task::spawn_blocking(move || {
            if let Err(error) = cache.save(&path) {
                warn!(%error, "NetEase songs not cached");
            }
            cache
        })
        .await
        .map_err(CoreError::invalid_arg)
    }
    async fn ncm_artist_confirm(&self, known: NcmKnown) -> CoreResult<()> {
        let Some(scope) = self.apple_scope() else {
            return Ok(());
        };
        let db = self.app.db().clone();
        let report = tokio::task::spawn_blocking(move || {
            ncm_artist::confirm(&db, scope, &known, now_epoch_ms())
        })
        .await
        .map_err(CoreError::invalid_arg)??;
        if report.attached + report.skipped > 0 {
            tracing::info!(
                attached = report.attached,
                skipped = report.skipped,
                "NetEase artist identities"
            );
        }
        if report.attached > 0 {
            // Pictures and biographies follow the new references through NetEase enrichment.
            self.refresh_automatic_metadata(false, Some(format!("platform.{PROVIDER_CONTEXT}")))
                .await?;
        }
        Ok(())
    }
    /// NetEase artist IDs for confirmed artists, from the credits of their songs.
    pub(super) async fn ncm_artist_pass(&self) -> CoreResult<()> {
        if !metadata_enabled() || !self.ncm_allowed().await? {
            return Ok(());
        }
        let path = self.config.paths.cache_dir.join(CACHE_FILE);
        let mut cache = {
            let path = path.clone();
            tokio::task::spawn_blocking(move || Cache::load(&path))
                .await
                .map_err(CoreError::invalid_arg)?
        };
        self.ncm_artist_confirm(cache.known(now_epoch_ms())).await?;
        // The songs the owner matched.
        loop {
            if self.ncm_paused() {
                return Ok(());
            }
            let Some(scope) = self.apple_scope() else {
                return Ok(());
            };
            let db = self.app.db().clone();
            let wanted = tokio::task::spawn_blocking(move || ncm_artist::songs(&db, scope))
                .await
                .map_err(CoreError::invalid_arg)??;
            let now = now_epoch_ms();
            let due: Vec<String> = wanted
                .into_iter()
                .filter(|s| !cache.fresh(s, now))
                .take(SONGS_PER_REQUEST * REQUESTS_PER_ROUND)
                .collect();
            if due.is_empty() {
                break;
            }
            let mut stop = None;
            for batch in due.chunks(SONGS_PER_REQUEST) {
                if !self.ncm_allowed().await? {
                    stop = Some(Stop::Revoked);
                    break;
                }
                match self.fetch_ncm_songs(batch).await {
                    Ok(mut songs) => {
                        let at = now_epoch_ms();
                        for id in batch {
                            let song = songs.remove(id).unwrap_or_default();
                            cache.put(id.clone(), song, at);
                        }
                    }
                    Err(reason) => {
                        stop = Some(Stop::Refused(reason));
                        break;
                    }
                }
                tokio::time::sleep(REQUEST_GAP).await;
            }
            cache = self.ncm_save(cache, &path).await?;
            self.ncm_artist_confirm(cache.known(now_epoch_ms())).await?;
            match stop {
                Some(Stop::Refused(reason)) => {
                    self.ncm_pause(&reason);
                    return Ok(());
                }
                Some(Stop::Revoked) => return Ok(()),
                None => {}
            }
        }
        // The recordings the owner found nothing for.
        loop {
            // New imports are identified first; the passes come back here after.
            if self.ncm_paused() || self.apple_identity.lock().again {
                return Ok(());
            }
            let Some(scope) = self.apple_scope() else {
                return Ok(());
            };
            let Some(owner) = self.ncm_search_owner().await? else {
                return Ok(());
            };
            let db = self.app.db().clone();
            let wanted = tokio::task::spawn_blocking(move || ncm_artist::queries(&db, scope))
                .await
                .map_err(CoreError::invalid_arg)??;
            let now = now_epoch_ms();
            let (room, free_at) = cache.search_room(now);
            let due: Vec<NcmQuery> = wanted
                .into_iter()
                .filter(|q| !cache.searched(q, now))
                .take(SEARCHES_PER_ROUND.min(room.max(1)))
                .collect();
            if due.is_empty() {
                return Ok(());
            }
            if room == 0 {
                self.ncm_search_later(Duration::from_millis((free_at - now).max(0) as u64));
                return Ok(());
            }
            let mut stop = None;
            let mut searched = 0;
            for q in &due {
                if !self.ncm_allowed().await? {
                    stop = Some(Stop::Revoked);
                    break;
                }
                let args = [json!(q.keywords), json!(SEARCH_RESULTS), json!(0)];
                let answer = self
                    .plugin_manager
                    .invoke_metadata_provider(&owner, PROVIDER_CONTEXT, SEARCH_METHOD, &args)
                    .await;
                let found = match answer {
                    Ok(v) => search_songs(&v).ok_or_else(|| "unexpected search answer".to_owned()),
                    Err(e) => Err(twilight_plugins::redact_sensitive_text(&e.to_string())),
                };
                match found {
                    Ok(found) => {
                        let at = now_epoch_ms();
                        cache.sent.push(at);
                        let mut songs = Vec::with_capacity(found.len());
                        for (id, song) in found {
                            songs.push(id.clone());
                            cache.put(id, song, at);
                        }
                        cache.searches.insert(
                            q.recording.clone(),
                            Searched {
                                keywords: q.keywords.clone(),
                                songs,
                                at,
                            },
                        );
                        searched += 1;
                    }
                    Err(reason) => {
                        stop = Some(Stop::Refused(reason));
                        break;
                    }
                }
                tokio::time::sleep(SEARCH_GAP).await;
            }
            if searched > 0 {
                tracing::info!(searched, due = due.len(), "NetEase recording searches");
            }
            cache = self.ncm_save(cache, &path).await?;
            self.ncm_artist_confirm(cache.known(now_epoch_ms())).await?;
            match stop {
                Some(Stop::Refused(reason)) => {
                    self.ncm_pause(&reason);
                    return Ok(());
                }
                Some(Stop::Revoked) => return Ok(()),
                None => {}
            }
        }
    }
    async fn fetch_ncm_songs(&self, ids: &[String]) -> Result<BTreeMap<String, NcmSong>, String> {
        let headers = [
            ("User-Agent".to_owned(), "Mozilla/5.0".to_owned()),
            ("Referer".to_owned(), "https://music.163.com/".to_owned()),
            ("Accept".to_owned(), "application/json".to_owned()),
        ];
        let opts = SafeFetchOptions {
            max_bytes: 4 * 1024 * 1024,
            ..Default::default()
        };
        let url = format!(
            "https://music.163.com/api/song/detail?ids=%5B{}%5D",
            ids.join("%2C")
        );
        match self.http.get_safe(&url, &headers, opts).await {
            Ok(r) if r.status == 200 => {
                song_details(&r.body).ok_or_else(|| "unexpected song detail answer".into())
            }
            Ok(r) => Err(format!("HTTP {}", r.status)),
            Err(error) => Err(error.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn credit(id: &str, name: &str, aliases: &[&str]) -> NcmCredit {
        NcmCredit {
            id: id.into(),
            name: name.into(),
            aliases: aliases.iter().map(|s| s.to_string()).collect(),
        }
    }
    #[test]
    fn reads_song_details() {
        let body = r#"{"code":200,"songs":[
            {"id":1905673990,"name":"Apollo","duration":215000,"album":{"name":" Single "},
             "artists":[{"id":51649974,"name":" TJ.hangneil ","alias":["TJ"],"trans":"TJハングネイル"},{"id":0,"name":"Unlinked"}]},
            {"id":42,"name":"New format","dt":1000,"al":{"name":"A"},"ar":[{"id":7,"name":"Alice","alia":["アリス"],"tns":["アリス"]},{"id":8,"name":""}]}]}"#;
        let songs = song_details(body.as_bytes()).unwrap();
        assert_eq!(
            songs["1905673990"],
            NcmSong {
                credits: vec![credit("51649974", "TJ.hangneil", &["TJ", "TJハングネイル"])],
                title: Some("Apollo".into()),
                duration_ms: Some(215000),
                album: Some("Single".into()),
            }
        );
        assert_eq!(songs["42"].credits, vec![credit("7", "Alice", &["アリス"])]);
        assert_eq!(
            (songs["42"].duration_ms, songs["42"].album.as_deref()),
            (Some(1000), Some("A"))
        );
        // A refusal is not an answer that the songs are gone.
        assert_eq!(song_details(br#"{"code":-460,"msg":"Cheating"}"#), None);
        assert_eq!(song_details(b"<html>"), None);
    }
    #[test]
    fn reads_search_answers() {
        let answer = json!({"total":2,"items":[
            {"id":"701","title":"グランドエスケープ","durationSeconds":181.25,
             "album":{"id":"9","title":"天気の子"},
             "artists":[{"id":"9201","name":"RADWIMPS","aliases":["ラッドウィンプス"]},{"id":null,"name":"Guest"}]},
            {"id":"","title":"No ID","artists":[]}]});
        let songs = search_songs(&answer).unwrap();
        assert_eq!(songs.len(), 1);
        assert_eq!(
            songs[0],
            (
                "701".to_owned(),
                NcmSong {
                    credits: vec![credit("9201", "RADWIMPS", &["ラッドウィンプス"])],
                    title: Some("グランドエスケープ".into()),
                    duration_ms: Some(181250),
                    album: Some("天気の子".into()),
                }
            )
        );
        assert_eq!(search_songs(&json!({"error":"x"})), None);
    }
    #[test]
    fn songs_read_before_details_were_kept_are_read_again() {
        let old: Cache = serde_json::from_str(
            r#"{"songs":{"5":{"credits":[{"id":"9","name":"A"}],"at":1}}}"#,
        )
        .unwrap();
        assert_eq!(old.songs["5"].song.credits, vec![credit("9", "A", &[])]);
        // Still evidence, but read again for the title, length and album.
        assert!(old.known(2).songs.contains_key("5"));
        assert!(!old.fresh("5", 2));
        let mut cache = old;
        cache.put("5".into(), NcmSong::default(), 2);
        assert!(cache.fresh("5", 3));
        assert!(!cache.fresh("5", 2 + RETRY_EMPTY_MS));
        let round: Cache = serde_json::from_slice(&serde_json::to_vec(&cache).unwrap()).unwrap();
        assert!(round.fresh("5", 3));
    }
    #[test]
    fn a_search_is_not_repeated_for_the_same_words() {
        let mut cache = Cache::default();
        let q = NcmQuery {
            recording: "r1".into(),
            keywords: "song alice".into(),
        };
        assert!(!cache.searched(&q, 0));
        cache.searches.insert(
            "r1".into(),
            Searched {
                keywords: q.keywords.clone(),
                songs: vec!["701".into()],
                at: 0,
            },
        );
        assert!(cache.searched(&q, 10 * RETRY_EMPTY_MS));
        // Other words are another search; one that found nothing is retried after a month.
        let other = NcmQuery {
            keywords: "song bob".into(),
            ..q.clone()
        };
        assert!(!cache.searched(&other, 1));
        cache.searches.get_mut("r1").unwrap().songs.clear();
        assert!(cache.searched(&q, RETRY_EMPTY_MS - 1));
        assert!(!cache.searched(&q, RETRY_EMPTY_MS));
        assert_eq!(cache.known(0).searched["r1"], Vec::<String>::new());
    }
    #[test]
    fn searches_wait_once_the_hour_is_used_up() {
        let mut cache = Cache::default();
        // An old search and one from the future (a changed clock) don't count.
        cache.sent.push(0);
        cache.sent.push(10 * HOUR_MS);
        // Searching a recording again under other words counts too.
        for i in 0..SEARCHES_PER_HOUR - 1 {
            cache.sent.push(HOUR_MS + i as i64);
        }
        let now = HOUR_MS + 500;
        assert_eq!(cache.search_room(now), (1, now));
        cache.sent.push(HOUR_MS + 400);
        // Free again when the first of the hour's searches is an hour old.
        assert_eq!(cache.search_room(now), (0, 2 * HOUR_MS));
        assert_eq!(cache.search_room(2 * HOUR_MS).0, 1);
        assert_eq!(cache.sent.len(), SEARCHES_PER_HOUR - 1);
    }
}
