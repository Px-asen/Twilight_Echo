//! Live Internet Radio station store, Radio-Browser API client with multi-mirror
//! failover (`de1 -> nl1 -> at1`), and M3U / M3U8 / PLS station playlist importer.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::Utc;
use reqwest::header::USER_AGENT;
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;
use uuid::Uuid;

use crate::adapters::{
    build_http_client, map_reqwest_error, read_bounded_response_bytes, validate_http_url,
};
use crate::error::{NetworkError, NetworkResult, NetworkSourceErrorCode};
use crate::store::{load_versioned_or_legacy, save_versioned_json};

/// Maximum persisted live radio stations (`MAX_RADIO_STATIONS`).
pub const MAX_RADIO_STATIONS: usize = 500;

/// Maximum serialized byte size of `radio-stations.json` (`4 MiB`).
pub const MAX_RADIO_STATIONS_FILE_BYTES: usize = 4 * 1024 * 1024;

/// Maximum M3U/PLS playlist payload imported in a single call (`2 MiB`).
pub const MAX_PLAYLIST_IMPORT_BYTES: usize = 2 * 1024 * 1024;

/// Maximum station entries extracted from a single imported playlist.
pub const MAX_PLAYLIST_IMPORT_ENTRIES: usize = 500;

const RADIO_BROWSER_MIRRORS: &[&str] = &[
    "https://de1.api.radio-browser.info",
    "https://nl1.api.radio-browser.info",
    "https://at1.api.radio-browser.info",
];
const RADIO_BROWSER_USER_AGENT: &str =
    "TwilightEcho/1.0 (radio-browser client; +https://github.com/Px-asen/Twilight_Echo)";
const RADIO_BROWSER_TIMEOUT_MS: u64 = 8_000;
const MAX_RADIO_BROWSER_RESPONSE_BYTES: usize = 2 * 1024 * 1024;
const MAX_SEARCH_QUERY_CHARS: usize = 128;

/// Saved Internet radio station record matching legacy Electron `radio-stations.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RadioStation {
    /// Original modification time survives a portable import and subsequent list edits.
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub updated_at:Option<String>,
    pub id: String,
    pub name: String,
    #[serde(alias = "streamUrl")]
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub homepage_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub favicon_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub country: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codec: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bitrate: Option<u32>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_station_uuid: Option<String>,
    #[serde(default)]
    pub allow_insecure_http: bool,
    pub added_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_played_at: Option<String>,
}

/// Input payload for adding a custom or imported radio station.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RadioStationInput {
    pub name: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub homepage_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub favicon_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub country: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codec: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bitrate: Option<u32>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_station_uuid: Option<String>,
    #[serde(default)]
    pub allow_insecure_http: bool,
}

/// Inner document persisted inside `radio-stations.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RadioStationsDocument {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub stations: Vec<RadioStation>,
}

const fn default_schema_version() -> u32 {
    1
}

impl Default for RadioStationsDocument {
    fn default() -> Self {
        Self {
            schema_version: 1,
            stations: Vec::new(),
        }
    }
}

/// Search hit normalized from the Radio-Browser directory API.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RadioBrowserStation {
    #[serde(default)]
    pub country_code: Option<String>,
    pub station_uuid: String,
    pub name: String,
    pub stream_url: String,
    pub homepage_url: Option<String>,
    pub favicon_url: Option<String>,
    pub country: Option<String>,
    pub language: Option<String>,
    pub codec: Option<String>,
    pub bitrate: Option<u32>,
    pub votes: u32,
    pub tags: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct RawRadioBrowserStation {
    #[serde(default)]
    stationuuid: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    url_resolved: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    homepage: String,
    #[serde(default)]
    favicon: String,
    #[serde(default)]
    country: String,
    #[serde(default)]
    countrycode: String,
    #[serde(default)]
    language: String,
    #[serde(default)]
    codec: String,
    #[serde(default)]
    bitrate: u32,
    #[serde(default)]
    votes: u32,
    #[serde(default)]
    tags: String,
}

/// HTTP directory search client talking to Radio-Browser API mirrors sequentially.
#[derive(Clone)]
pub struct RadioBrowserClient {
    mirrors: Vec<String>,
    client: reqwest::Client,
}

impl RadioBrowserClient {
    /// Creates a client using `TWILIGHT_RADIO_BROWSER_MIRRORS` (if valid) or the canonical
    /// European Radio-Browser mirrors (`de1 -> nl1 -> at1`).
    pub fn new() -> NetworkResult<Self> {
        let env_mirrors: Vec<String> = std::env::var("TWILIGHT_RADIO_BROWSER_MIRRORS")
            .ok()
            .into_iter()
            .flat_map(|raw| {
                raw.split(',')
                    .map(|s| s.trim().to_owned())
                    .collect::<Vec<_>>()
            })
            .filter(|s| validate_http_url(s, true).is_ok())
            .collect();
        let mirrors = if !env_mirrors.is_empty() {
            env_mirrors
        } else {
            RADIO_BROWSER_MIRRORS
                .iter()
                .map(|s| (*s).to_owned())
                .collect()
        };
        Self::with_mirrors(mirrors)
    }

    /// Creates a client with custom mirror base URLs (e.g. local loopback mock servers in tests).
    pub fn with_mirrors(mirrors: Vec<String>) -> NetworkResult<Self> {
        if mirrors.is_empty() {
            return Err(NetworkError::InvalidInput(
                "RadioBrowserClient requires at least one mirror URL".to_owned(),
            ));
        }
        let client = build_http_client(
            RADIO_BROWSER_TIMEOUT_MS,
            RADIO_BROWSER_TIMEOUT_MS,
            false,
            true,
        )?;
        Ok(Self { mirrors, client })
    }

    /// Searches stations across configured mirrors, failing over cleanly on transport or 5xx errors.
    pub async fn search(
        &self,
        query: &str,
        limit: usize,
        offset: usize,
    ) -> NetworkResult<Vec<RadioBrowserStation>> {
        let clean_query: String = query
            .trim()
            .chars()
            .filter(|ch| !ch.is_control())
            .take(MAX_SEARCH_QUERY_CHARS)
            .collect();
        let clamped_limit = limit.clamp(1, 50);
        let clamped_offset = offset.min(10_000);

        let mut last_err = NetworkError::source(
            NetworkSourceErrorCode::Network,
            "all Radio-Browser mirrors failed",
        );

        for mirror in &self.mirrors {
            let base = mirror.trim_end_matches('/');
            let mut url = if clean_query.is_empty() {
                reqwest::Url::parse(&format!("{base}/json/stations/topvote"))
            } else {
                reqwest::Url::parse(&format!(
                    "{base}/json/stations/byname/{}",
                    percent_encode_segment(&clean_query)
                ))
            }
            .map_err(|err| NetworkError::InvalidInput(format!("invalid mirror URL: {err}")))?;

            url.query_pairs_mut()
                .append_pair("limit", &clamped_limit.to_string())
                .append_pair("offset", &clamped_offset.to_string())
                .append_pair("hidebroken", "true")
                .append_pair("order", "votes")
                .append_pair("reverse", "true");

            let resp = match self
                .client
                .get(url)
                .header(USER_AGENT, RADIO_BROWSER_USER_AGENT)
                .send()
                .await
            {
                Ok(r) => r,
                Err(err) => {
                    last_err = map_reqwest_error(&err);
                    continue;
                }
            };

            let status = resp.status().as_u16();
            if status >= 500 || status == 429 {
                last_err = NetworkError::HttpStatus {
                    status,
                    message: format!("Radio-Browser mirror '{mirror}' returned HTTP {status}"),
                };
                continue;
            }
            if !resp.status().is_success() {
                return Err(NetworkError::HttpStatus {
                    status,
                    message: format!("Radio-Browser returned HTTP {status}"),
                });
            }

            let bytes =
                match read_bounded_response_bytes(resp, MAX_RADIO_BROWSER_RESPONSE_BYTES).await {
                    Ok(b) => b,
                    Err(err) => {
                        last_err = err;
                        continue;
                    }
                };

            let raw_rows: Vec<RawRadioBrowserStation> = match serde_json::from_slice(&bytes) {
                Ok(rows) => rows,
                Err(err) => {
                    last_err = NetworkError::Json(err);
                    continue;
                }
            };

            let mut out = Vec::with_capacity(raw_rows.len());
            for row in raw_rows {
                let candidate_url = if row.url_resolved.trim().is_empty() {
                    row.url.trim()
                } else {
                    row.url_resolved.trim()
                };
                if validate_http_url(candidate_url, true).is_err() {
                    continue;
                }
                let name = row.name.trim();
                if name.is_empty() {
                    continue;
                }
                let tags = row
                    .tags
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .take(12)
                    .map(ToOwned::to_owned)
                    .collect();

                out.push(RadioBrowserStation {
                    country_code: clean_opt_text(&row.countrycode),
                    station_uuid: clean_opt_text(&row.stationuuid).unwrap_or_else(||format!("rb_{}",out.len())),
                    name: name.to_owned(),
                    stream_url: candidate_url.to_owned(),
                    homepage_url: validate_opt_url(&row.homepage),
                    favicon_url: validate_opt_url(&row.favicon),
                    country: clean_opt_text(&row.country),
                    language: clean_opt_text(&row.language),
                    codec: clean_opt_text(&row.codec),
                    bitrate: (row.bitrate > 0).then_some(row.bitrate),
                    votes: row.votes,
                    tags,
                });
            }
            return Ok(out);
        }

        Err(last_err)
    }
}

/// Parses an `.m3u`, `.m3u8`, or `.pls` radio playlist payload into validated `RadioStationInput` items.
pub fn parse_radio_playlist(
    raw_text: &str,
    hint_filename: Option<&str>,
    allow_insecure_http: bool,
) -> NetworkResult<Vec<RadioStationInput>> {
    if raw_text.len() > MAX_PLAYLIST_IMPORT_BYTES {
        return Err(NetworkError::LimitExceeded(format!(
            "playlist payload exceeds {MAX_PLAYLIST_IMPORT_BYTES} bytes"
        )));
    }
    let stripped = raw_text.strip_prefix('\u{feff}').unwrap_or(raw_text);
    let is_pls = hint_filename.is_some_and(|name| name.to_ascii_lowercase().ends_with(".pls"))
        || stripped
            .lines()
            .any(|line| line.trim().eq_ignore_ascii_case("[playlist]"))
        || stripped
            .lines()
            .any(|line| parse_pls_kv(line).is_some_and(|(k, _, _)| k == "file"));

    let entries = if is_pls {
        parse_pls_entries(stripped, allow_insecure_http)?
    } else {
        parse_m3u_entries(stripped, allow_insecure_http)?
    };
    Ok(entries)
}

fn parse_pls_entries(
    text: &str,
    allow_insecure_http: bool,
) -> NetworkResult<Vec<RadioStationInput>> {
    use std::collections::BTreeMap;

    let mut files: BTreeMap<usize, String> = BTreeMap::new();
    let mut titles: BTreeMap<usize, String> = BTreeMap::new();

    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with('[')
            || trimmed.starts_with(';')
            || trimmed.starts_with('#')
        {
            continue;
        }
        if let Some((kind, idx, val)) = parse_pls_kv(trimmed) {
            match kind {
                "file" => {
                    files.insert(idx, val.to_owned());
                }
                "title" => {
                    titles.insert(idx, val.to_owned());
                }
                _ => {}
            }
        }
    }

    let mut out = Vec::new();
    let mut seen_urls = HashSet::new();
    for (idx, raw_url) in files {
        if out.len() >= MAX_PLAYLIST_IMPORT_ENTRIES {
            break;
        }
        let Ok(validated) = validate_http_url(raw_url.trim(), allow_insecure_http) else {
            continue;
        };
        let url_str = validated.to_string();
        if !seen_urls.insert(url_str.clone()) {
            continue;
        }
        let name = titles
            .remove(&idx)
            .map(|t| t.trim().to_owned())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| derive_station_name_from_url(&validated));
        let insecure = validated.scheme() == "http";
        out.push(RadioStationInput {
            name,
            url: url_str,
            homepage_url: None,
            favicon_url: None,
            country: None,
            language: None,
            codec: None,
            bitrate: None,
            tags: Vec::new(),
            source_station_uuid: None,
            allow_insecure_http: insecure,
        });
    }
    Ok(out)
}

fn parse_pls_kv(line: &str) -> Option<(&'static str, usize, &str)> {
    let (lhs, rhs) = line.split_once('=')?;
    let lhs_trimmed = lhs.trim();
    let lower = lhs_trimmed.to_ascii_lowercase();
    if let Some(num) = lower.strip_prefix("file")
        && let Ok(idx) = num.parse::<usize>()
    {
        return Some(("file", idx, rhs.trim()));
    }
    if let Some(num) = lower.strip_prefix("title")
        && let Ok(idx) = num.parse::<usize>()
    {
        return Some(("title", idx, rhs.trim()));
    }
    None
}

fn parse_m3u_entries(
    text: &str,
    allow_insecure_http: bool,
) -> NetworkResult<Vec<RadioStationInput>> {
    let mut out = Vec::new();
    let mut seen_urls = HashSet::new();
    let mut pending_title: Option<String> = None;

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line
            .strip_prefix("#EXTINF:")
            .or_else(|| line.strip_prefix("#extinf:"))
        {
            pending_title = rest
                .split_once(',')
                .map(|(_, title)| title.trim().to_owned())
                .filter(|t| !t.is_empty());
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        if out.len() >= MAX_PLAYLIST_IMPORT_ENTRIES {
            break;
        }

        let title = pending_title.take();
        let Ok(validated) = validate_http_url(line, allow_insecure_http) else {
            continue;
        };
        let url_str = validated.to_string();
        if !seen_urls.insert(url_str.clone()) {
            continue;
        }
        let name = title.unwrap_or_else(|| derive_station_name_from_url(&validated));
        let insecure = validated.scheme() == "http";
        out.push(RadioStationInput {
            name,
            url: url_str,
            homepage_url: None,
            favicon_url: None,
            country: None,
            language: None,
            codec: None,
            bitrate: None,
            tags: Vec::new(),
            source_station_uuid: None,
            allow_insecure_http: insecure,
        });
    }
    Ok(out)
}

/// Persistent manager for `radio-stations.json` with atomic versioned writes and `.bak` recovery.
#[derive(Clone)]
pub struct RadioService {
    store_path: PathBuf,
    write_lock: Arc<Mutex<()>>,
}

impl RadioService {
    /// Creates a radio station store backed by `store_path` (`radio-stations.json`).
    #[must_use]
    pub fn new(store_path: impl Into<PathBuf>) -> Self {
        Self {
            store_path: store_path.into(),
            write_lock: Arc::new(Mutex::new(())),
        }
    }

    /// Returns the path of `radio-stations.json`.
    #[must_use]
    pub fn store_path(&self) -> &Path {
        &self.store_path
    }

    /// Lists all saved radio stations.
    pub async fn list_stations(&self) -> NetworkResult<Vec<RadioStation>> {
        let (doc, _) = self.load_doc().await?;
        Ok(doc.stations)
    }

    /// Adds a validated station to `radio-stations.json`, preventing duplicate IDs or URLs.
    pub async fn add_station(&self, input: RadioStationInput) -> NetworkResult<RadioStation> {
        let _guard = self.write_lock.lock().await;
        let (mut doc, rev) = self.load_doc().await?;
        if doc.stations.len() >= MAX_RADIO_STATIONS {
            return Err(NetworkError::LimitExceeded(format!(
                "maximum saved radio stations ({MAX_RADIO_STATIONS}) reached"
            )));
        }

        let validated_url = validate_http_url(&input.url, input.allow_insecure_http)?;
        let normalized_url = validated_url.to_string();
        if doc
            .stations
            .iter()
            .any(|s| s.url == normalized_url)
        {
            return Err(NetworkError::InvalidInput("该电台已收藏".into()));
        }

        let name: String = input.name.trim().chars().take(120).collect();
        if name.is_empty() {
            return Err(NetworkError::InvalidInput(
                "radio station name cannot be empty".to_owned(),
            ));
        }

        let station = RadioStation {
            updated_at:None,
            id: Uuid::new_v4().to_string(),
            name,
            url: normalized_url,
            homepage_url: input.homepage_url.as_deref().and_then(validate_opt_url),
            favicon_url: input.favicon_url.as_deref().and_then(validate_opt_url),
            country: clean_opt_text_opt(input.country.as_deref()),
            language: clean_opt_text_opt(input.language.as_deref()),
            codec: clean_opt_text_opt(input.codec.as_deref()),
            bitrate: input.bitrate.filter(|&b| b > 0),
            tags: input
                .tags
                .into_iter()
                .map(|t| t.trim().chars().take(40).collect::<String>())
                .filter(|t| !t.is_empty())
                .take(16)
                .collect(),
            source_station_uuid: clean_opt_text_opt(input.source_station_uuid.as_deref()),
            allow_insecure_http: validated_url.scheme() == "http" || input.allow_insecure_http,
            added_at: Utc::now().to_rfc3339(),
            last_played_at: None,
        };

        doc.stations.insert(0, station.clone());
        save_versioned_json(
            &self.store_path,
            rev + 1,
            &doc,
            MAX_RADIO_STATIONS_FILE_BYTES,
        )
        .await?;
        Ok(station)
    }

    /// Removes a radio station by `station_id`, returning `true` if removed.
    pub async fn remove_station(&self, station_id: &str) -> NetworkResult<bool> {
        let _guard = self.write_lock.lock().await;
        let (mut doc, rev) = self.load_doc().await?;
        let before = doc.stations.len();
        doc.stations.retain(|s| s.id != station_id);
        if doc.stations.len() == before {
            return Ok(false);
        }
        save_versioned_json(
            &self.store_path,
            rev + 1,
            &doc,
            MAX_RADIO_STATIONS_FILE_BYTES,
        )
        .await?;
        Ok(true)
    }

    /// Parses and imports unique stations from M3U / M3U8 / PLS text.
    pub async fn import_playlist(
        &self,
        raw_text: &str,
        hint_filename: Option<&str>,
        allow_insecure_http: bool,
    ) -> NetworkResult<Vec<RadioStation>> {
        let parsed = parse_radio_playlist(raw_text, hint_filename, allow_insecure_http)?;
        let _guard = self.write_lock.lock().await;
        let (mut doc, rev) = self.load_doc().await?;

        let mut existing_urls: HashSet<String> = doc
            .stations
            .iter()
            .map(|s| s.url.clone())
            .collect();
        let now = Utc::now().to_rfc3339();
        let mut added = Vec::new();

        for input in parsed {
            if !existing_urls.insert(input.url.clone()) { continue; }
            if doc.stations.len() >= MAX_RADIO_STATIONS {
                return Err(NetworkError::LimitExceeded("电台数量已达上限".into()));
            }
            let station = RadioStation {
            updated_at:None,
                id: Uuid::new_v4().to_string(),
                name: input.name.chars().take(120).collect(),
                url: input.url,
                homepage_url: None,
                favicon_url: None,
                country: None,
                language: None,
                codec: None,
                bitrate: None,
                tags: Vec::new(),
                source_station_uuid: None,
                allow_insecure_http: input.allow_insecure_http || allow_insecure_http,
                added_at: now.clone(),
                last_played_at: None,
            };
            doc.stations.insert(0, station.clone());
            added.push(station);
        }

        if !added.is_empty() {
            save_versioned_json(
                &self.store_path,
                rev + 1,
                &doc,
                MAX_RADIO_STATIONS_FILE_BYTES,
            )
            .await?;
        }
        Ok(added)
    }

    async fn load_doc(&self) -> NetworkResult<(RadioStationsDocument, u64)> {
        let (opt, rev) =
            load_versioned_or_legacy(&self.store_path, MAX_RADIO_STATIONS_FILE_BYTES).await?;
        Ok((opt.unwrap_or_default(), rev))
    }
}

fn validate_opt_url(raw: &str) -> Option<String> {
    validate_http_url(raw, true).ok().map(|u| u.to_string())
}

fn clean_opt_text(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn clean_opt_text_opt(raw: Option<&str>) -> Option<String> {
    raw.and_then(clean_opt_text)
}

fn derive_station_name_from_url(url: &reqwest::Url) -> String {
    if let Some(last) = url
        .path_segments()
        .and_then(|mut s| s.rfind(|seg| !seg.trim().is_empty()))
    {
        return last.to_owned();
    }
    url.host_str().unwrap_or("Radio Station").to_owned()
}

fn percent_encode_segment(input: &str) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(input.len());
    for byte in input.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(*byte as char);
        } else {
            let _ = write!(&mut out, "%{byte:02X}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn env_override_routes_radio_browser_search_to_loopback() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let mirror = format!("http://127.0.0.1:{}", addr.port());

        let srv = tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = vec![0u8; 2048];
                let _ = sock.read(&mut buf).await;
                let payload = serde_json::json!([{
                    "stationuuid": "rb-uuid-1",
                    "name": "Loopback Jazz FM",
                    "url_resolved": "https://stream.example/jazz.mp3",
                    "homepage": "https://stream.example",
                    "favicon": "",
                    "country": "JP",
                    "language": "ja",
                    "codec": "MP3",
                    "bitrate": 192,
                    "tags": "jazz,hi-fi"
                }])
                .to_string();
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    payload.len(),
                    payload
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });

        let prev = std::env::var("TWILIGHT_RADIO_BROWSER_MIRRORS").ok();
        // SAFETY: isolated unit test restoring previous env value immediately after client construction.
        unsafe {
            std::env::set_var("TWILIGHT_RADIO_BROWSER_MIRRORS", &mirror);
        }
        let client = RadioBrowserClient::new().unwrap();
        unsafe {
            match prev {
                Some(v) => std::env::set_var("TWILIGHT_RADIO_BROWSER_MIRRORS", v),
                None => std::env::remove_var("TWILIGHT_RADIO_BROWSER_MIRRORS"),
            }
        }

        let hits = client.search("Jazz", 5, 0).await.unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].name, "Loopback Jazz FM");
        assert_eq!(hits[0].tags, vec!["jazz", "hi-fi"]);
        srv.abort();
    }
}
