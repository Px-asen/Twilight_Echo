//! Lyrics for a concrete queue occurrence. File reading, remote acquisition, source
//! arbitration and display preferences have distinct owners; a provider error is
//! not an empty result and never displaces a usable original or auxiliary layer.
use super::TwilightRuntime;
use crate::analytics::{PreparedLyrics, ResolvedTrackLyricsSession, TrackLyricsRequest};
use parking_lot::Mutex;
use regex::Regex;
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    sync::{Arc, LazyLock},
    time::{Duration, Instant},
};
use tokio::{
    task::JoinSet,
    time::{Instant as Deadline, timeout, timeout_at},
};
use twilight_db::queue::QueueEntryView;
use twilight_media::lyrics::{
    LyricLayerSourceSelection as Layer, LyricSource, resolve_lyrics_with_sources,
};
use twilight_plugins::{
    PluginManager,
    proxy::SafeFetchOptions,
    types::{
        TwilightMediaProviderCapability as Cap, TwilightMediaProviderRegistration as Provider,
    },
};
use unicode_normalization::UnicodeNormalization;
use url::Url;

#[derive(Debug, Default)]
pub(super) struct WebCache {
    amll: Mutex<VecDeque<(u64, Instant, String)>>,
    online: Mutex<VecDeque<(String, Instant, Vec<OnlineLyricCandidate>)>>,
    requests: Mutex<VecDeque<Instant>>,
}
const TTL: Duration = Duration::from_secs(600);
fn cached<K: PartialEq, V: Clone>(q: &Mutex<VecDeque<(K, Instant, V)>>, key: &K) -> Option<V> {
    let mut q = q.lock();
    q.retain(|x| x.1.elapsed() < TTL);
    q.iter().find(|x| &x.0 == key).map(|x| x.2.clone())
}
fn remember<K: PartialEq, V: Clone>(q: &Mutex<VecDeque<(K, Instant, V)>>, key: K, v: V) {
    let mut q = q.lock();
    q.retain(|x| x.0 != key && x.1.elapsed() < TTL);
    while q.len() >= 64 {
        q.pop_front();
    }
    q.push_back((key, Instant::now(), v));
}
impl WebCache {
    #[cfg_attr(not(test), allow(dead_code))]
    fn admit(&self, now: Instant) -> Result<(), String> {
        self.admit_for(now, crate::i18n::AppLocale::ZhCn)
    }
    fn admit_for(&self, now: Instant, locale: crate::i18n::AppLocale) -> Result<(), String> {
        let mut r = self.requests.lock();
        r.retain(|t| now.duration_since(*t) < Duration::from_secs(60));
        if r.len() >= 20
            || r.back()
                .is_some_and(|t| now.duration_since(*t) < Duration::from_millis(800))
        {
            return Err(
                crate::i18n::pick(
                    locale,
                    "在线歌词搜索过于频繁",
                    "Online lyrics search is too frequent",
                )
                .into(),
            );
        }
        r.push_back(now);
        Ok(())
    }
}
pub(super) fn occurrence_dto(app: &crate::AppCore, entry:&QueueEntryView) -> Result<Value,String> {
    let mut dto=entry.snapshot_json.as_ref().and_then(|s|serde_json::from_str::<Value>(s).ok()).filter(Value::is_object).unwrap_or_else(||json!({}));
    if let Some(record)=&entry.track {
        let data=app.db().read(|c| twilight_db::music_search::track_data(c,record)).map_err(|e|e.to_string())?;
        if let Some(map)=data.as_object(){dto.as_object_mut().unwrap().extend(map.clone());}
    }
    if string(&dto,"id").is_empty(){dto["id"]=json!(entry.track_id);}
    Ok(dto)
}
fn string<'a>(t: &'a Value, key: &str) -> &'a str {
    t.get(key).and_then(Value::as_str).unwrap_or("").trim()
}
fn provider_id(t: &Value) -> Option<String> {
    if !string(t, "source").is_empty() {
        return Some(string(t, "source").to_lowercase());
    }
    let id = string(t, "id");
    if id.starts_with(['/', '\\'])
        || id.as_bytes().get(1) == Some(&b':')
            && id
                .as_bytes()
                .get(2)
                .is_some_and(|x| matches!(x, b'/' | b'\\'))
    {
        return None;
    }
    id.split_once(':')
        .map(|p| p.0.trim().to_lowercase())
        .filter(|p| !p.is_empty())
}
fn positive(v: &Value) -> Option<u64> {
    v.as_u64()
        .or_else(|| v.as_str()?.parse().ok())
        .filter(|v| (1..=9_007_199_254_740_991).contains(v))
}
fn amll_id(t: &Value) -> Option<u64> {
    match provider_id(t).as_deref().unwrap_or("local") {
        "ncm" => positive(&t["ncmSongId"])
            .or_else(|| positive(&t["sourceTrackId"]))
            .or_else(|| positive(&Value::from(string(t, "id").strip_prefix("ncm:")?))),
        "local"
            if t["metadataMatch"]["providerId"] == "ncm"
                && t["metadataMatch"]["confidence"] == "high" =>
        {
            positive(&t["metadataMatch"]["trackId"])
        }
        _ => None,
    }
}
fn normalized(s: &str) -> String {
    s.nfkc()
        .collect::<String>()
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
fn compact(s: &str) -> String {
    static FEAT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)[（(][^）)]*(?:feat|ft|with)[^）)]*[）)]").unwrap());
    FEAT.replace_all(s, "")
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}
fn tokens(s: &str) -> Vec<String> {
    s.split(['/', '\\', '＆', '&', '、', ',', '，', ';', '；'])
        .map(compact)
        .filter(|s| s.chars().count() >= 2)
        .collect()
}
fn best_match<'a>(t: &Value, items: &'a [Value]) -> Option<&'a Value> {
    let title = normalized(string(t, "title"));
    let artist = normalized(string(t, "artist"));
    let ct = compact(&title);
    let at = tokens(&artist);
    let duration = t["duration"].as_f64().unwrap_or(0.);
    if ct.is_empty() {
        return None;
    }
    let mut best = None;
    let mut best_score = 15;
    for item in items {
        let text = normalized(string(item, "title"));
        let c = compact(&text);
        if c.is_empty() {
            continue;
        }
        let a = if text == title {
            24
        } else if c == ct {
            20
        } else if c.chars().count() >= 4
            && ct.chars().count() >= 4
            && (c.contains(&ct) || ct.contains(&c))
        {
            14
        } else {
            continue;
        };
        let who = normalized(string(item, "artist"));
        let b = if artist.is_empty() || who.is_empty() {
            0
        } else if artist == who {
            10
        } else if tokens(&who).iter().any(|s| at.contains(s)) {
            8
        } else if artist.contains(&who) || who.contains(&artist) {
            4
        } else {
            0
        };
        let len = item["duration"].as_f64().unwrap_or(0.);
        let delta = (len - duration).abs();
        let d = if len <= 0. || duration <= 0. {
            0
        } else if delta <= 3. {
            5
        } else if delta <= 8. {
            2
        } else if delta > 30. {
            continue;
        } else {
            0
        };
        if b + d == 0 {
            continue;
        }
        if a + b + d > best_score {
            best_score = a + b + d;
            best = Some(item);
        }
    }
    best
}
fn enabled(p: &Provider) -> bool {
    let h = &p.health;
    match h
        .as_ref()
        .and_then(|v| v["pluginStatus"].as_str())
        .filter(|s| !s.is_empty())
    {
        Some(s) => s == "enabled",
        None => h.as_ref().is_none_or(|v| v["available"] != false),
    }
}
fn has(p: &Provider, c: Cap) -> bool {
    p.capabilities.contains(&c)
}
fn has_lyrics(v: &Value) -> bool {
    ["lyrics", "translatedLyrics", "wordLyrics"]
        .iter()
        .any(|k| !string(v, k).is_empty())
}
async fn call(
    pm: &PluginManager,
    p: &Provider,
    method: &str,
    args: &[Value],
    deadline: Deadline,
    locale: crate::i18n::AppLocale,
) -> Result<Value, String> {
    timeout_at(
        deadline,
        pm.invoke_provider(&p.plugin_id, &p.id, method, args, None),
    )
    .await
    .map_err(|_| {
        crate::i18n::pick(locale, "歌词提供方超时", "Lyrics provider timed out").to_string()
    })?
    .map_err(|e| e.to_string())
}
async fn across(
    pm: Arc<PluginManager>,
    mut providers: Vec<Provider>,
    track: &Value,
    locale: crate::i18n::AppLocale,
) -> Result<Option<Value>, String> {
    let deadline = Deadline::now() + Duration::from_secs(8);
    let id = provider_id(track);
    let mut failure = None;
    if let Some(direct) = providers.iter().find(|p| Some(p.id.to_lowercase()) == id)
        && has(direct, Cap::Lyrics)
    {
        if !enabled(direct) {
            failure = Some(match locale {
                crate::i18n::AppLocale::ZhCn => format!("{} 未启用或未登录", direct.name),
                crate::i18n::AppLocale::EnUs => {
                    format!("{} is disabled or not signed in", direct.name)
                }
            });
        } else {
            match call(
                &pm,
                direct,
                "getLyrics",
                std::slice::from_ref(track),
                Deadline::now() + Duration::from_secs(5),
                locale,
            )
            .await
            {
                Ok(v) if has_lyrics(&v) => return Ok(Some(v)),
                Err(e) => failure = Some(e),
                _ => {}
            }
        }
    }
    let query = [string(track, "title"), string(track, "artist")]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if query.is_empty() {
        return Ok(None);
    }
    providers.retain(|p| {
        Some(p.id.to_lowercase()) != id && has(p, Cap::Lyrics) && has(p, Cap::Search) && enabled(p)
    });
    providers.sort_by_key(|p| match p.id.as_str() {
        "ncm" => 0,
        "bili" => 2,
        _ => 1,
    });
    let mut tasks = JoinSet::new();
    for p in providers {
        let pm = pm.clone();
        let track = track.clone();
        let q = query.clone();
        tasks.spawn(async move {
            let result = call(
                &pm,
                &p,
                "searchSongs",
                &[json!(q), json!(5), json!(0)],
                deadline,
                locale,
            )
            .await?;
            let Some(candidate) = result["items"]
                .as_array()
                .and_then(|v| best_match(&track, v))
            else {
                return Ok(None);
            };
            let v = call(
                &pm,
                &p,
                "getLyrics",
                std::slice::from_ref(candidate),
                deadline,
                locale,
            )
            .await?;
            Ok::<_, String>(has_lyrics(&v).then_some(v))
        });
    }
    while let Some(result) = tasks.join_next().await {
        match result {
            Ok(Ok(Some(v))) => return Ok(Some(v)),
            Ok(Err(e)) => {
                failure.get_or_insert(e);
            }
            Err(e) => {
                failure.get_or_insert(e.to_string());
            }
            _ => {}
        }
    }
    match failure {
        Some(e) => Err(e),
        None => Ok(None),
    }
}
fn online_text(s: &str) -> String {
    normalized(s)
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c.is_whitespace() {
                c
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
fn lr_score(query: &Value, v: &Value) -> Option<i32> {
    let t = online_text(string(query, "title"));
    let h = online_text(string(v, "trackName"));
    if t.is_empty() || h.is_empty() {
        return None;
    }
    let mut score = if t == h {
        50
    } else if h.contains(&t) || t.contains(&h) {
        28
    } else {
        return None;
    };
    let a = online_text(string(query, "artist"));
    let b = online_text(string(v, "artistName"));
    if !a.is_empty() && !b.is_empty() {
        score += if a == b {
            35
        } else if a.contains(&b) || b.contains(&a) {
            18
        } else {
            0
        }
    }
    if let Some((x, y)) = query["duration"].as_f64().zip(v["duration"].as_f64()) {
        let d = (x.round() - y).abs();
        score += if d <= 3. {
            20
        } else if d <= 8. {
            12
        } else if d <= 20. {
            4
        } else {
            -10
        }
    }
    if !string(v, "syncedLyrics").is_empty() {
        score += 8
    } else if !string(v, "plainLyrics").is_empty() {
        score += 2
    } else {
        return None;
    }
    let a = online_text(string(query, "album"));
    let b = online_text(string(v, "albumName"));
    if !a.is_empty() && !b.is_empty() && (a.contains(&b) || b.contains(&a)) {
        score += 6
    }
    (score >= 40).then_some(score)
}
#[derive(Clone, Debug, PartialEq)]
pub struct OnlineLyricCandidate {
    pub title: String,
    pub artist: String,
    pub duration_seconds: Option<f64>,
    pub score: i32,
    pub synced_lyrics: Option<String>,
    pub plain_lyrics: Option<String>,
}
impl OnlineLyricCandidate {
    pub fn text(&self) -> &str {
        self.synced_lyrics
            .as_deref()
            .or(self.plain_lyrics.as_deref())
            .unwrap_or("")
    }
}
trait LyricsHttp {
    async fn fetch(
        &self,
        url: &str,
        headers: &[(String, String)],
        opts: SafeFetchOptions,
    ) -> Result<twilight_plugins::proxy::SafeHttpResponse, String>;
}
impl LyricsHttp for twilight_plugins::proxy::ProxyAwareHttpClient {
    async fn fetch(
        &self,
        url: &str,
        headers: &[(String, String)],
        opts: SafeFetchOptions,
    ) -> Result<twilight_plugins::proxy::SafeHttpResponse, String> {
        self.get_safe(url, headers, opts)
            .await
            .map_err(|e| e.to_string())
    }
}
impl WebCache {
    #[cfg_attr(not(test), allow(dead_code))]
    async fn live_amll(&self, http: &impl LyricsHttp, id: u64) -> Result<Option<String>, String> {
        self.live_amll_for(http, id, crate::i18n::AppLocale::ZhCn).await
    }
    async fn live_amll_for(
        &self,
        http: &impl LyricsHttp,
        id: u64,
        locale: crate::i18n::AppLocale,
    ) -> Result<Option<String>, String> {
        if let Some(v) = cached(&self.amll, &id) {
            return Ok(Some(v));
        }
        let mut error = None;
        let headers = [(
            "Accept".into(),
            "application/ttml, application/xml, text/xml;q=0.9".into(),
        )];
        for url in [
            format!("https://amll-ttml-db.stevexmh.net/ncm/{id}"),
            format!(
                "https://raw.githubusercontent.com/amll-dev/amll-ttml-db/refs/heads/main/ncm-lyrics/{id}.ttml"
            ),
            format!("https://cdn.jsdelivr.net/gh/amll-dev/amll-ttml-db@main/ncm-lyrics/{id}.ttml"),
        ] {
            let req = http.fetch(
                &url,
                &headers,
                SafeFetchOptions {
                    max_bytes: 2 * 1024 * 1024,
                    max_redirects: 0,
                    ..Default::default()
                },
            );
            let result = timeout(Duration::from_secs(8), req).await;
            match result {
                Ok(Ok(r)) if r.status == 404 => continue,
                Ok(Ok(r)) if (200..300).contains(&r.status) => {
                    let t = String::from_utf8_lossy(&r.body)
                        .trim_start_matches('\u{feff}')
                        .trim()
                        .to_string();
                    let lower = t.to_ascii_lowercase();
                    static TT: LazyLock<Regex> =
                        LazyLock::new(|| Regex::new(r"<tt(?:\s|>)").unwrap());
                    if !lower.contains("<!doctype")
                        && !lower.contains("<!entity")
                        && TT.is_match(&lower)
                    {
                        remember(&self.amll, id, t.clone());
                        return Ok(Some(t));
                    }
                    error = Some(
                        crate::i18n::pick(
                            locale,
                            "无效的 AMLL TTML 文档",
                            "Invalid AMLL TTML document",
                        )
                        .into(),
                    );
                }
                Ok(Ok(r)) => error = Some(format!("AMLL HTTP {}", r.status)),
                Ok(Err(e)) => error = Some(e.to_string()),
                Err(_) => {
                    error = Some(
                        crate::i18n::pick(locale, "AMLL 请求超时", "AMLL request timed out")
                            .into(),
                    )
                }
            }
        }
        error.map_or(Ok(None), Err)
    }
    #[cfg_attr(not(test), allow(dead_code))]
    async fn online_candidates(
        &self,
        http: &impl LyricsHttp,
        t: &Value,
    ) -> Result<Vec<OnlineLyricCandidate>, String> {
        self.online_candidates_for(http, t, crate::i18n::AppLocale::ZhCn)
            .await
    }
    async fn online_candidates_for(
        &self,
        http: &impl LyricsHttp,
        t: &Value,
        locale: crate::i18n::AppLocale,
    ) -> Result<Vec<OnlineLyricCandidate>, String> {
        let title = string(t, "title");
        let artist = string(t, "artist");
        let album = string(t, "album");
        if title.is_empty() || artist.is_empty() {
            return Ok(vec![]);
        }
        if title.chars().count() > 512 || artist.chars().count() > 512 {
            return Err(
                crate::i18n::pick(
                    locale,
                    "在线歌词查询过长",
                    "Online lyrics query is too long",
                )
                .into(),
            );
        }
        let duration = t["duration"].as_f64().map(|d| d.max(0.).round() as u64);
        let album: String = album.chars().take(512).collect();
        let key = json!([
            online_text(title),
            online_text(artist),
            online_text(&album),
            duration
        ])
        .to_string();
        self.admit_for(Instant::now(), locale)?;
        if let Some(v) = cached(&self.online, &key) {
            return Ok(v);
        }
        let deadline = Deadline::now() + Duration::from_secs(8);
        for include in [true, false] {
            if !include && album.is_empty() {
                break;
            }
            let mut url = Url::parse("https://lrclib.net/api/search").unwrap();
            {
                let mut q = url.query_pairs_mut();
                q.append_pair("track_name", title)
                    .append_pair("artist_name", artist);
                if include && !album.is_empty() {
                    q.append_pair("album_name", &album);
                }
                if let Some(d) = duration {
                    q.append_pair("duration", &d.to_string());
                }
            }
            let r = timeout_at(
                deadline,
                http.fetch(
                    url.as_str(),
                    &[("Accept".into(), "application/json".into())],
                    SafeFetchOptions {
                        max_bytes: 1024 * 1024,
                        ..Default::default()
                    },
                ),
            )
            .await
            .map_err(|_| {
                crate::i18n::pick(locale, "在线歌词超时", "Online lyrics request timed out")
                    .to_string()
            })?
            .map_err(|e| e.to_string())?;
            if !(200..300).contains(&r.status) {
                return Err(format!("LRCLIB HTTP {}", r.status));
            }
            let doc: Value = serde_json::from_slice(&r.body).map_err(|e| e.to_string())?;
            let mut candidates: Vec<_> = doc
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|hit| {
                    let field = |k| {
                        Some(string(hit, k))
                            .filter(|s| !s.is_empty())
                            .map(str::to_owned)
                    };
                    Some(OnlineLyricCandidate {
                        score: lr_score(t, hit)?,
                        title: string(hit, "trackName").into(),
                        artist: string(hit, "artistName").into(),
                        duration_seconds: hit["duration"].as_f64(),
                        synced_lyrics: field("syncedLyrics"),
                        plain_lyrics: field("plainLyrics"),
                    })
                })
                .collect();
            candidates.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.title.cmp(&b.title)));
            candidates.truncate(12);
            if !candidates.is_empty() {
                remember(&self.online, key, candidates.clone());
                return Ok(candidates);
            }
        }
        remember(&self.online, key, vec![]);
        Ok(vec![])
    }
}
impl TwilightRuntime {
    pub async fn search_online_lyrics(
        &self,
        t: &Value,
    ) -> Result<Vec<OnlineLyricCandidate>, String> {
        self.lyric_web
            .online_candidates_for(&self.http, t, self.app.resolved_locale())
            .await
    }
    /// Resolve only this active occurrence. The caller can drop the future on a
    /// transport change; dropping the provider JoinSet also cancels outstanding searches.
    pub async fn resolve_playing_occurrence(
        &self,
        entry: QueueEntryView,
    ) -> Result<ResolvedTrackLyricsSession, String> {
        self.resolve_occurrence_lyrics(entry, self.app.settings().snapshot().online_lyrics_fallback).await
    }
    /// Remote Core explicitly permits an online fallback for lyric queries.
    pub(crate) async fn resolve_remote_occurrence_lyrics(
        &self,
        entry: QueueEntryView,
    ) -> Result<ResolvedTrackLyricsSession, String> {
        self.resolve_occurrence_lyrics(entry, true).await
    }
    async fn resolve_occurrence_lyrics(
        &self,
        entry: QueueEntryView,
        online_fallback: bool,
    ) -> Result<ResolvedTrackLyricsSession, String> {
        let app = self.app.clone();
        let (mut prepared, dto) = tokio::task::spawn_blocking(move || {
            let dto = occurrence_dto(&app, &entry)?;
            let req = TrackLyricsRequest { track_id: entry.track_id.clone(), audio_path: entry.track.as_ref().filter(|r|r.source.eq_ignore_ascii_case("local")&&!r.portable_path.is_empty()).map(|r|r.portable_path.clone().into()), ..Default::default() };
            Ok::<_, String>((app.lyrics().prepare_track_lyrics(&req, Some(&dto)), dto))
        })
        .await
        .map_err(|e| e.to_string())??;
        if !prepared.manual_only() {
            self.acquire_lyric_layers(&mut prepared, &dto, online_fallback).await
        }
        tokio::task::spawn_blocking(move || prepared.finish())
            .await
            .map_err(|e| e.to_string())
    }
    async fn acquire_lyric_layers(&self, p: &mut PreparedLyrics, t: &Value, online_fallback: bool) {
        let locale = self.app.resolved_locale();
        let input = &mut p.input;
        let orig = input.original_selection.unwrap_or(Layer::Automatic);
        let trans = input.translation_selection.unwrap_or(Layer::Automatic);
        let before = resolve_lyrics_with_sources(input.clone());
        if (orig == Layer::Amll
            || trans == Layer::Amll
            || (orig == Layer::Automatic
                && before
                    .lyrics_source
                    .is_none_or(|s| s.priority() < LyricSource::Amll.priority())))
            && let Some(id) = amll_id(t)
        {
            match self.lyric_web.live_amll_for(&self.http, id, locale).await {
                Ok(v) => input.amll_ttml = v,
                Err(_) => input.amll_failed = true,
            }
        }
        let local = resolve_lyrics_with_sources(input.clone());
        if orig == Layer::Provider
            || trans == Layer::Provider
            || orig == Layer::Automatic
                && local
                    .lyrics_source
                    .is_none_or(|s| s.priority() < LyricSource::Provider.priority())
            || trans == Layer::Automatic
                && local.translated_lyrics.is_none()
                && local.lyrics_source != Some(LyricSource::Amll)
        {
            match across(
                self.plugin_manager.clone(),
                self.list_providers().await,
                t,
                locale,
            )
            .await
            {
                Ok(Some(v)) => {
                    input.provider_lyrics = v["lyrics"].as_str().map(str::to_owned);
                    input.provider_word_lyrics = v["wordLyrics"].as_str().map(str::to_owned);
                    input.provider_translation = v["translatedLyrics"].as_str().map(str::to_owned);
                }
                Err(_) => input.provider_failed = true,
                _ => {}
            }
        }
        if orig == Layer::Automatic
            && online_fallback
            && resolve_lyrics_with_sources(input.clone()).lyrics.is_none()
        {
            match self.search_online_lyrics(t).await {
                Ok(v) => input.online_lyrics = v.first().map(|h| h.text().to_owned()),
                Err(_) => input.online_failed = true,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Http {
        replies: Mutex<VecDeque<(u16, String)>>,
        requests: Mutex<Vec<(String, SafeFetchOptions)>>,
    }
    impl Http {
        fn new(replies: impl IntoIterator<Item = (u16, String)>) -> Self {
            Self {
                replies: Mutex::new(replies.into_iter().collect()),
                requests: Default::default(),
            }
        }
    }
    impl LyricsHttp for Http {
        async fn fetch(
            &self,
            url: &str,
            _: &[(String, String)],
            opts: SafeFetchOptions,
        ) -> Result<twilight_plugins::proxy::SafeHttpResponse, String> {
            self.requests.lock().push((url.to_owned(), opts));
            let (status, body) = self
                .replies
                .lock()
                .pop_front()
                .expect("unexpected HTTP request");
            Ok(twilight_plugins::proxy::SafeHttpResponse {
                url: url.to_string(),
                status,
                body: body.into_bytes(),
                headers: vec![],
                etag: None,
            })
        }
    }
    #[tokio::test]
    async fn amll_mirror_fallback_caches_only_valid_documents() {
        let cache = WebCache::default();
        let xml = "<tt xmlns='http://www.w3.org/ns/ttml'><body/></tt>";
        let http = Http::new([
            (404, "".into()),
            (200, "<!DOCTYPE unsafe><tt/>".into()),
            (200, xml.into()),
        ]);
        for _ in 0..2 {
            assert_eq!(
                cache.live_amll(&http, 46).await.unwrap().as_deref(),
                Some(xml)
            );
        }
        let requests = http.requests.lock();
        assert_eq!(requests.len(), 3);
        assert!(requests[2].0.ends_with("/ncm-lyrics/46.ttml"));
        assert!(requests.iter().all(|(_, o)| o.max_redirects == 0
            && o.max_bytes == 2 * 1024 * 1024
            && !o.allow_loopback_http));
    }
    #[tokio::test]
    async fn amll_absence_and_service_failure_are_distinct() {
        let cache = WebCache::default();
        let absent = Http::new((0..3).map(|_| (404, String::new())));
        assert_eq!(cache.live_amll(&absent, 3).await.unwrap(), None);
        let invalid = Http::new([
            (200, "<ttml/>".into()),
            (404, String::new()),
            (502, String::new()),
        ]);
        assert!(cache.live_amll(&invalid, 3).await.is_err());
    }
    #[tokio::test]
    async fn lrclib_queries_encode_the_recording_retry_without_album_and_rank_timed_hits() {
        let cache = WebCache::default();
        let q = json!({"title":"Fish & Rain","artist":"蓝夜","album":"A/B","duration":40.2});
        let rows = json!([{"trackName":"Fish & Rain","artistName":"蓝夜","duration":41,"plainLyrics":"plain"},{"trackName":"Fish & Rain","artistName":"蓝夜","duration":40,"syncedLyrics":"[00:00]timed"}, {"trackName":"Other","artistName":"蓝夜","syncedLyrics":"no"}]);
        let http = Http::new([(200, "[]".into()), (200, rows.to_string())]);
        let list = cache.online_candidates(&http, &q).await.unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].text(), "[00:00]timed");
        assert_eq!(list[1].text(), "plain");
        let req = http.requests.lock();
        assert_eq!(req.len(), 2);
        let pairs = |index: usize| {
            Url::parse(&req[index].0)
                .unwrap()
                .query_pairs()
                .into_owned()
                .collect::<std::collections::HashMap<_, _>>()
        };
        assert_eq!(pairs(0)["track_name"], "Fish & Rain");
        assert_eq!(pairs(0)["artist_name"], "蓝夜");
        assert_eq!(pairs(0)["album_name"], "A/B");
        assert_eq!(pairs(1)["duration"], "40");
        assert!(!pairs(1).contains_key("album_name"));
        assert_eq!(req[0].1.max_bytes, 1024 * 1024);
        assert_eq!(cache.online.lock().len(), 1);
    }
    #[test]
    fn matches_need_a_second_signal_and_dont_cross_versions() {
        let local =
            json!({"title":"Ｎight　Bloom (feat. May)","artist":"Echo & May","duration":40});
        let hits = json!([{"title":"Night Bloom","artist":"Other","duration":120},{"title":"Night Bloom","artist":"Echo / Guest","duration":42}]);
        assert_eq!(best_match(&local, hits.as_array().unwrap()), Some(&hits[1]));
        assert!(
            best_match(
                &json!({"title":"Night Bloom","artist":"Echo"}),
                &[json!({"title":"Night Bloom","artist":"Other"})]
            )
            .is_none()
        );
        assert_eq!(provider_id(&json!({"id":"C:\\Music\\x.wav"})), None);
        assert_eq!(
            amll_id(
                &json!({"source":"local","metadataMatch":{"providerId":"ncm","trackId":"23","confidence":"low"}})
            ),
            None
        );
        assert_eq!(
            amll_id(
                &json!({"source":"local","metadataMatch":{"providerId":"ncm","trackId":"23","confidence":"high"}})
            ),
            Some(23)
        );
    }
    #[test]
    fn lrclib_rank_and_limits_are_independent_of_provider_search() {
        let q = json!({"title":"Night","artist":"A","album":"B","duration":40});
        assert_eq!(
            lr_score(
                &q,
                &json!({"trackName":"Night","artistName":"A","albumName":"B","duration":41,"syncedLyrics":"[0]x"})
            ),
            Some(119)
        );
        let c = WebCache::default();
        let now = Instant::now();
        c.admit(now).unwrap();
        assert!(c.admit(now + Duration::from_millis(799)).is_err());
        assert!(c.admit(now + Duration::from_millis(800)).is_ok());
    }
}
