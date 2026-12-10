//! Podcast RSS 2.0 & Atom feed parser, conditional HTTP refresh (`ETag` / `If-Modified-Since` / `304`),
//! episode playback progress preservation, concurrency-3 bulk refresh, and 6-hour scheduler.

use std::collections::{HashMap,VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use quick_xml::Reader;
use quick_xml::events::Event;
use reqwest::StatusCode;
use reqwest::header::{ETAG, IF_MODIFIED_SINCE, IF_NONE_MATCH, LAST_MODIFIED, USER_AGENT};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::{Mutex, Semaphore, watch};
use tokio::task::JoinHandle;
use uuid::Uuid;

use crate::adapters::{
    build_http_client, map_reqwest_error, push_xml_general_ref, push_xml_text_event,
    read_bounded_response_bytes, validate_http_url, xml_local_name,
};
use crate::error::{NetworkError, NetworkResult, NetworkSourceErrorCode};
use crate::store::{load_versioned_or_legacy, save_versioned_json};
use crate::types::hex_encode_lower;

/// Maximum podcast subscriptions persisted in `podcast-subscriptions.json`.
pub const MAX_PODCAST_SUBSCRIPTIONS: usize = 200;

/// Maximum episodes retained per podcast subscription feed.
pub const MAX_PODCAST_EPISODES_PER_FEED: usize = 200;

/// Maximum serialized byte size of `podcast-subscriptions.json` (`16 MiB`).
pub const MAX_PODCAST_SUBSCRIPTIONS_FILE_BYTES: usize = 16 * 1024 * 1024;

/// Maximum RSS/Atom XML payload accepted per fetch (`8 MiB`).
pub const MAX_PODCAST_FEED_XML_BYTES: usize = 8 * 1024 * 1024;

/// Default periodic podcast feed refresh interval (`6` hours).
pub const PODCAST_REFRESH_INTERVAL_SECS: u64 = 6 * 60 * 60;

/// Maximum concurrent feed fetches during `refresh_all`.
pub const PODCAST_REFRESH_CONCURRENCY: usize = 3;

const PODCAST_USER_AGENT: &str = "TwilightEcho/1.0 (Podcast Client)";
const PODCAST_FETCH_TIMEOUT_MS: u64 = 20_000;
const MAX_PLAIN_DURATION_SECS: u64 = 86_400 * 12;

/// Single podcast episode record matching `src/shared/podcastSubscriptions.ts`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PodcastEpisode {
    /// The portable format permits fractional feed durations.
    #[serde(default,rename="durationSeconds",skip_serializing_if="Option::is_none")]
    pub portable_duration_seconds:Option<f64>,
    pub id: String,
    pub guid: String,
    pub title: String,
    pub audio_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_secs: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<u64>,
    #[serde(default)]
    pub progress_secs: f64,
    #[serde(default)]
    pub completed: bool,
}

/// Persisted podcast feed subscription and its cached episodes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PodcastSubscription {
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub created_at:Option<String>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub updated_at:Option<String>,
    pub id: String,
    pub feed_url: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub etag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_modified: Option<String>,
    #[serde(default)]
    pub allow_insecure_http: bool,
    #[serde(default)]
    pub episodes: Vec<PodcastEpisode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_refreshed_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}

/// Inner document persisted inside `podcast-subscriptions.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PodcastSubscriptionsDocument {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub subscriptions: Vec<PodcastSubscription>,
    #[serde(default = "default_playback_rate")]
    pub default_playback_rate: f32,
}

const fn default_schema_version() -> u32 {
    1
}

const fn default_playback_rate() -> f32 {
    1.0
}

impl Default for PodcastSubscriptionsDocument {
    fn default() -> Self {
        Self {
            schema_version: 1,
            subscriptions: Vec::new(),
            default_playback_rate: 1.0,
        }
    }
}

/// Parsed podcast feed channel metadata and episode items prior to subscription merge.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedPodcastFeed {
    pub title: String,
    pub author: Option<String>,
    pub description: Option<String>,
    pub image_url: Option<String>,
    pub link: Option<String>,
    pub episodes: Vec<ParsedPodcastEpisode>,
}

/// Parsed raw episode extracted from an RSS 2.0 or Atom feed.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedPodcastEpisode {
    pub guid: String,
    pub title: String,
    pub audio_url: String,
    pub description: Option<String>,
    pub published_at: Option<String>,
    pub duration_secs: Option<u64>,
    pub image_url: Option<String>,
    pub mime_type: Option<String>,
    pub size_bytes: Option<u64>,
}

/// Builds the canonical episode track ID `podcast:<subscription_id>:<guid>`.
#[must_use]
pub fn build_podcast_track_id(subscription_id: &str, guid: &str) -> String {
    format!("podcast:{subscription_id}:{guid}")
}

/// Parses duration values (`HH:MM:SS`, `MM:SS`, or plain numeric seconds `< 1,036,800`).
#[must_use]
pub fn parse_podcast_duration(raw: &str) -> Option<u64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 32 {
        return None;
    }
    if trimmed.contains(':') {
        let parts: Vec<&str> = trimmed.split(':').collect();
        match parts.as_slice() {
            [h, m, s] => {
                let hours = h.trim().parse::<u64>().ok()?;
                let mins = m.trim().parse::<u64>().ok()?;
                let secs = parse_secs_component(s)?;
                Some(
                    hours
                        .saturating_mul(3600)
                        .saturating_add(mins.saturating_mul(60))
                        .saturating_add(secs),
                )
            }
            [m, s] => {
                let mins = m.trim().parse::<u64>().ok()?;
                let secs = parse_secs_component(s)?;
                Some(mins.saturating_mul(60).saturating_add(secs))
            }
            _ => None,
        }
    } else {
        let val = parse_secs_component(trimmed)?;
        (val < MAX_PLAIN_DURATION_SECS).then_some(val)
    }
}

fn parse_secs_component(raw: &str) -> Option<u64> {
    let f: f64 = raw.trim().parse().ok()?;
    if !f.is_finite() || f < 0.0 || f >= MAX_PLAIN_DURATION_SECS as f64 {
        return None;
    }
    Some(f.round() as u64)
}

/// Parses an RSS 2.0 or Atom podcast feed XML document up to `8 MiB`.
pub fn parse_podcast_feed(
    xml_text: &str,
    allow_insecure_http: bool,
) -> NetworkResult<ParsedPodcastFeed> {
    if xml_text.len() > MAX_PODCAST_FEED_XML_BYTES {
        return Err(NetworkError::LimitExceeded(format!(
            "podcast XML exceeds {MAX_PODCAST_FEED_XML_BYTES} bytes"
        )));
    }
    let clean = xml_text.strip_prefix('\u{feff}').unwrap_or(xml_text);
    let is_atom = detect_atom_root(clean);
    if is_atom {
        parse_atom_feed(clean, allow_insecure_http)
    } else {
        parse_rss2_feed(clean, allow_insecure_http)
    }
}

fn detect_atom_root(xml: &str) -> bool {
    let mut reader = Reader::from_str(xml);
    loop {
        match reader.read_event() {
            Ok(Event::Start(ev)) | Ok(Event::Empty(ev)) => {
                return xml_local_name(ev.name().as_ref()) == "feed";
            }
            Ok(Event::Eof) | Err(_) => return false,
            _ => {}
        }
    }
}

fn parse_rss2_feed(xml: &str, allow_insecure_http: bool) -> NetworkResult<ParsedPodcastFeed> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);

    let mut channel_title = None::<String>;
    let mut channel_author = None::<String>;
    let mut channel_desc = None::<String>;
    let mut channel_image = None::<String>;
    let mut channel_link = None::<String>;
    let mut in_image_block = false;

    let mut episodes = Vec::new();
    let mut current_item: Option<WorkingEpisode> = None;
    let mut text_buf = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(ev)) => {
                let raw_name = String::from_utf8_lossy(ev.name().as_ref()).to_ascii_lowercase();
                let local = xml_local_name(ev.name().as_ref());
                if local == "item" {
                    current_item = Some(WorkingEpisode::default());
                } else if local == "image" && current_item.is_none() {
                    if let Some(href) = attr_value(&ev, "href") {
                        channel_image = channel_image.or(Some(href));
                    } else {
                        in_image_block = true;
                    }
                } else if let Some(item) = current_item.as_mut() {
                    capture_episode_start_attrs(&raw_name, &local, &ev, item);
                }
                text_buf.clear();
            }
            Ok(Event::Empty(ev)) => {
                let raw_name = String::from_utf8_lossy(ev.name().as_ref()).to_ascii_lowercase();
                let local = xml_local_name(ev.name().as_ref());
                if local == "image" && current_item.is_none() {
                    if let Some(href) = attr_value(&ev, "href") {
                        channel_image = channel_image.or(Some(href));
                    }
                } else if let Some(item) = current_item.as_mut() {
                    capture_episode_start_attrs(&raw_name, &local, &ev, item);
                }
            }
            Ok(Event::Text(ev)) => push_xml_text_event(&mut text_buf, &ev)?,
            Ok(Event::GeneralRef(ev)) => push_xml_general_ref(&mut text_buf, &ev)?,
            Ok(Event::CData(ev)) => {
                let decoded = ev
                    .decode()
                    .map_err(|err| NetworkError::Parse(err.to_string()))?;
                text_buf.push_str(&decoded);
            }
            Ok(Event::End(ev)) => {
                let raw_name = String::from_utf8_lossy(ev.name().as_ref()).to_ascii_lowercase();
                let local = xml_local_name(ev.name().as_ref());
                let val = text_buf.trim();

                if let Some(item) = current_item.as_mut() {
                    match local.as_str() {
                        "title" if !val.is_empty() => item.title = Some(val.to_owned()),
                        "guid" if !val.is_empty() => item.guid = Some(val.to_owned()),
                        "description" | "summary"
                            if item.description.is_none() && !val.is_empty() =>
                        {
                            item.description = Some(val.to_owned());
                        }
                        "pubdate" if !val.is_empty() => item.published_at = Some(val.to_owned()),
                        "duration" if !val.is_empty() => {
                            item.duration_secs = parse_podcast_duration(val);
                        }
                        "item" => {
                            let finished = current_item.take().expect("just checked");
                            if episodes.len() < MAX_PODCAST_EPISODES_PER_FEED
                                && let Some(ep) = finished.into_episode(allow_insecure_http)
                            {
                                episodes.push(ep);
                            }
                        }
                        _ => {}
                    }
                } else if in_image_block {
                    if local == "url" && !val.is_empty() {
                        channel_image = channel_image.or_else(|| Some(val.to_owned()));
                    } else if local == "image" {
                        in_image_block = false;
                    }
                } else if !val.is_empty() {
                    match local.as_str() {
                        "title" if channel_title.is_none() => channel_title = Some(val.to_owned()),
                        "author" | "managingeditor" | "creator"
                            if channel_author.is_none() || raw_name == "itunes:author" =>
                        {
                            channel_author = Some(val.to_owned());
                        }
                        "description" | "summary" if channel_desc.is_none() => {
                            channel_desc = Some(val.to_owned());
                        }
                        "link" if channel_link.is_none() => channel_link = Some(val.to_owned()),
                        _ => {}
                    }
                }
                text_buf.clear();
            }
            Ok(Event::Eof) => break,
            Err(err) => {
                return Err(NetworkError::Parse(format!("invalid RSS 2.0 XML: {err}")));
            }
            _ => {}
        }
    }

    let title = channel_title
        .filter(|t| !t.is_empty())
        .ok_or_else(|| NetworkError::Parse("RSS 2.0 feed missing channel <title>".to_owned()))?;

    Ok(ParsedPodcastFeed {
        title,
        author: channel_author,
        description: channel_desc,
        image_url: channel_image.filter(|u| validate_http_url(u, true).is_ok()),
        link: channel_link.filter(|u| validate_http_url(u, true).is_ok()),
        episodes,
    })
}

fn parse_atom_feed(xml: &str, allow_insecure_http: bool) -> NetworkResult<ParsedPodcastFeed> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);

    let mut feed_title = None::<String>;
    let mut feed_author = None::<String>;
    let mut feed_desc = None::<String>;
    let mut feed_image = None::<String>;
    let mut feed_link = None::<String>;
    let mut in_author = false;

    let mut episodes = Vec::new();
    let mut current_entry: Option<WorkingEpisode> = None;
    let mut text_buf = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(ev)) => {
                let raw_name = String::from_utf8_lossy(ev.name().as_ref()).to_ascii_lowercase();
                let local = xml_local_name(ev.name().as_ref());
                if local == "entry" {
                    current_entry = Some(WorkingEpisode::default());
                } else if local == "author" && current_entry.is_none() {
                    in_author = true;
                } else if let Some(item) = current_entry.as_mut() {
                    capture_atom_start_attrs(&raw_name, &local, &ev, item);
                } else if local == "link"
                    && let Some(href) = attr_value(&ev, "href")
                {
                    let rel = attr_value(&ev, "rel").unwrap_or_else(|| "alternate".to_owned());
                    if rel == "alternate" && feed_link.is_none() {
                        feed_link = Some(href);
                    }
                }
                text_buf.clear();
            }
            Ok(Event::Empty(ev)) => {
                let raw_name = String::from_utf8_lossy(ev.name().as_ref()).to_ascii_lowercase();
                let local = xml_local_name(ev.name().as_ref());
                if let Some(item) = current_entry.as_mut() {
                    capture_atom_start_attrs(&raw_name, &local, &ev, item);
                } else if local == "link"
                    && let Some(href) = attr_value(&ev, "href")
                {
                    let rel = attr_value(&ev, "rel").unwrap_or_else(|| "alternate".to_owned());
                    if rel == "alternate" && feed_link.is_none() {
                        feed_link = Some(href);
                    }
                }
            }
            Ok(Event::Text(ev)) => push_xml_text_event(&mut text_buf, &ev)?,
            Ok(Event::GeneralRef(ev)) => push_xml_general_ref(&mut text_buf, &ev)?,
            Ok(Event::CData(ev)) => {
                let decoded = ev
                    .decode()
                    .map_err(|err| NetworkError::Parse(err.to_string()))?;
                text_buf.push_str(&decoded);
            }
            Ok(Event::End(ev)) => {
                let local = xml_local_name(ev.name().as_ref());
                let val = text_buf.trim();
                if let Some(item) = current_entry.as_mut() {
                    match local.as_str() {
                        "title" if !val.is_empty() => item.title = Some(val.to_owned()),
                        "id" if !val.is_empty() => item.guid = Some(val.to_owned()),
                        "summary" | "content" if item.description.is_none() && !val.is_empty() => {
                            item.description = Some(val.to_owned());
                        }
                        "published" | "updated"
                            if item.published_at.is_none() && !val.is_empty() =>
                        {
                            item.published_at = Some(val.to_owned());
                        }
                        "duration" if !val.is_empty() => {
                            item.duration_secs = parse_podcast_duration(val);
                        }
                        "entry" => {
                            let finished = current_entry.take().expect("just checked");
                            if episodes.len() < MAX_PODCAST_EPISODES_PER_FEED
                                && let Some(ep) = finished.into_episode(allow_insecure_http)
                            {
                                episodes.push(ep);
                            }
                        }
                        _ => {}
                    }
                } else {
                    match local.as_str() {
                        "title" if feed_title.is_none() && !val.is_empty() => {
                            feed_title = Some(val.to_owned());
                        }
                        "subtitle" if feed_desc.is_none() && !val.is_empty() => {
                            feed_desc = Some(val.to_owned());
                        }
                        "logo" | "icon" if feed_image.is_none() && !val.is_empty() => {
                            feed_image = Some(val.to_owned());
                        }
                        "name" if in_author && feed_author.is_none() && !val.is_empty() => {
                            feed_author = Some(val.to_owned());
                        }
                        "author" => in_author = false,
                        _ => {}
                    }
                }
                text_buf.clear();
            }
            Ok(Event::Eof) => break,
            Err(err) => {
                return Err(NetworkError::Parse(format!("invalid Atom XML: {err}")));
            }
            _ => {}
        }
    }

    let title = feed_title
        .filter(|t| !t.is_empty())
        .ok_or_else(|| NetworkError::Parse("Atom feed missing <title>".to_owned()))?;

    Ok(ParsedPodcastFeed {
        title,
        author: feed_author,
        description: feed_desc,
        image_url: feed_image.filter(|u| validate_http_url(u, true).is_ok()),
        link: feed_link.filter(|u| validate_http_url(u, true).is_ok()),
        episodes,
    })
}

#[derive(Debug, Default)]
struct WorkingEpisode {
    guid: Option<String>,
    title: Option<String>,
    audio_url: Option<String>,
    description: Option<String>,
    published_at: Option<String>,
    duration_secs: Option<u64>,
    image_url: Option<String>,
    mime_type: Option<String>,
    size_bytes: Option<u64>,
}

impl WorkingEpisode {
    fn into_episode(self, allow_insecure_http: bool) -> Option<ParsedPodcastEpisode> {
        let raw_audio = self.audio_url?;
        let url = validate_http_url(&raw_audio, allow_insecure_http).ok()?;
        let audio_url = url.to_string();
        let guid = self
            .guid
            .map(|g| g.trim().to_owned())
            .filter(|g| !g.is_empty())
            .unwrap_or_else(|| fallback_guid_hash(&audio_url));
        let title = self
            .title
            .map(|t| t.trim().to_owned())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| "Untitled Episode".to_owned());
        let image_url = self
            .image_url
            .filter(|u| validate_http_url(u, true).is_ok());

        Some(ParsedPodcastEpisode {
            guid,
            title,
            audio_url,
            description: self.description,
            published_at: self.published_at,
            duration_secs: self.duration_secs,
            image_url,
            mime_type: self.mime_type,
            size_bytes: self.size_bytes,
        })
    }
}

fn capture_episode_start_attrs(
    raw_name: &str,
    local: &str,
    ev: &quick_xml::events::BytesStart<'_>,
    item: &mut WorkingEpisode,
) {
    if local == "enclosure" || raw_name == "media:content" {
        if item.audio_url.is_none()
            && let Some(url) = attr_value(ev, "url")
        {
            item.audio_url = Some(url);
            item.mime_type = attr_value(ev, "type");
            item.size_bytes = attr_value(ev, "length")
                .or_else(|| attr_value(ev, "filesize"))
                .and_then(|s| s.parse::<u64>().ok());
        }
    } else if (raw_name == "itunes:image" || raw_name == "media:thumbnail")
        && item.image_url.is_none()
    {
        item.image_url = attr_value(ev, "href").or_else(|| attr_value(ev, "url"));
    }
}

fn capture_atom_start_attrs(
    raw_name: &str,
    local: &str,
    ev: &quick_xml::events::BytesStart<'_>,
    item: &mut WorkingEpisode,
) {
    if local == "link" {
        let rel = attr_value(ev, "rel").unwrap_or_default();
        if rel == "enclosure"
            && item.audio_url.is_none()
            && let Some(href) = attr_value(ev, "href")
        {
            item.audio_url = Some(href);
            item.mime_type = attr_value(ev, "type");
            item.size_bytes = attr_value(ev, "length").and_then(|s| s.parse::<u64>().ok());
        }
    } else if (raw_name == "itunes:image" || raw_name == "media:thumbnail")
        && item.image_url.is_none()
    {
        item.image_url = attr_value(ev, "href").or_else(|| attr_value(ev, "url"));
    }
}

fn attr_value(ev: &quick_xml::events::BytesStart<'_>, name: &str) -> Option<String> {
    for attr in ev.attributes().flatten() {
        if xml_local_name(attr.key.as_ref()) == name
            && let Ok(raw) = std::str::from_utf8(attr.value.as_ref())
            && let Ok(val) = quick_xml::escape::unescape(raw)
        {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_owned());
            }
        }
    }
    None
}

fn fallback_guid_hash(audio_url: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(audio_url.as_bytes());
    hex_encode_lower(&hasher.finalize())
}

/// The last episode progress write that reached the versioned subscription store.
#[derive(Debug)]
pub struct SavedEpisodeProgress {
    pub subscription: String,
    pub guid: String,
    pub seconds: f64,
    pub completed: bool,
}

/// Persistent manager and conditional-HTTP refresher for podcast subscriptions.
#[derive(Clone)]
pub struct PodcastService {
    store_path: PathBuf,
    client: reqwest::Client,
    write_lock: Arc<Mutex<()>>,
    undo_cache: Arc<Mutex<VecDeque<(String,PodcastSubscription)>>>,
    progress: tokio::sync::watch::Sender<Option<Arc<SavedEpisodeProgress>>>,
}

/// Summary of a bulk `refresh_all` run across subscriptions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PodcastRefreshReport {
    pub refreshed: usize,
    pub not_modified: usize,
    pub failed: usize,
}

enum FeedFetchOutcome {
    NotModified,
    Updated {
        parsed: ParsedPodcastFeed,
        etag: Option<String>,
        last_modified: Option<String>,
    },
}

impl PodcastService {
    /// Creates a podcast manager storing `podcast-subscriptions.json` at `store_path`.
    pub fn new(store_path: impl Into<PathBuf>) -> NetworkResult<Self> {
        let client = build_http_client(
            PODCAST_FETCH_TIMEOUT_MS,
            PODCAST_FETCH_TIMEOUT_MS,
            false,
            true,
        )?;
        Ok(Self {
            store_path: store_path.into(),
            client,
            write_lock: Arc::new(Mutex::new(())),
            undo_cache: Arc::new(Mutex::new(VecDeque::new())),
            progress: tokio::sync::watch::channel(None).0,
        })
    }

    /// Returns the path of `podcast-subscriptions.json`.
    #[must_use]
    pub fn store_path(&self) -> &Path {
        &self.store_path
    }

    /// Lists all saved podcast subscriptions.
    pub async fn list_subscriptions(&self) -> NetworkResult<Vec<PodcastSubscription>> {
        let (doc, _) = self.load_doc().await?;
        Ok(doc.subscriptions)
    }

    /// Returns the persisted default podcast playback rate (`0.5..=3.0`, default `1.0`).
    pub async fn get_default_playback_rate(&self) -> NetworkResult<f32> {
        let (doc, _) = self.load_doc().await?;
        Ok(normalize_playback_rate(doc.default_playback_rate))
    }

    /// Persists the default podcast playback rate (`0.5..=3.0`) atomically.
    pub async fn set_default_playback_rate(&self, rate: f32) -> NetworkResult<f32> {
        if !rate.is_finite() || rate <= 0.0 {
            return Err(NetworkError::InvalidInput(
                "playback rate must be a positive finite number".into(),
            ));
        }
        let normalized = normalize_playback_rate(rate);
        let _guard = self.write_lock.lock().await;
        let (mut doc, rev) = self.load_doc().await?;
        doc.default_playback_rate = normalized;
        save_versioned_json(
            &self.store_path,
            rev + 1,
            &doc,
            MAX_PODCAST_SUBSCRIPTIONS_FILE_BYTES,
        )
        .await?;
        Ok(normalized)
    }

    /// Subscribes to `feed_url`, fetches and parses its RSS/Atom feed, and persists atomically.
    pub async fn subscribe(
        &self,
        feed_url: &str,
        allow_insecure_http: bool,
    ) -> NetworkResult<PodcastSubscription> {
        let parsed_url = validate_http_url(feed_url, allow_insecure_http)?;
        let normalized_url = parsed_url.to_string();

        let existing = self.list_subscriptions().await?;
        if existing.len() >= MAX_PODCAST_SUBSCRIPTIONS {
            return Err(NetworkError::LimitExceeded(format!(
                "maximum podcast subscriptions ({MAX_PODCAST_SUBSCRIPTIONS}) reached"
            )));
        }
        if existing
            .iter()
            .any(|s| s.feed_url.eq_ignore_ascii_case(&normalized_url))
        {
            return Err(NetworkError::InvalidInput(format!(
                "already subscribed to '{normalized_url}'"
            )));
        }

        let effective_http = allow_insecure_http || parsed_url.scheme() == "http";
        let outcome = self
            .fetch_feed(&normalized_url, None, None, effective_http)
            .await?;
        let FeedFetchOutcome::Updated {
            parsed,
            etag,
            last_modified,
        } = outcome
        else {
            return Err(NetworkError::source(
                NetworkSourceErrorCode::Network,
                "initial podcast subscription fetch returned HTTP 304",
            ));
        };

        let id = Uuid::new_v4().to_string();
        let now = Utc::now().to_rfc3339();
        let episodes = materialize_episodes(&id, parsed.episodes, &[]);

        let subscription = PodcastSubscription {
            created_at:Some(now.clone()),updated_at:Some(now.clone()),
            id,
            feed_url: normalized_url,
            title: parsed.title,
            author: parsed.author,
            description: parsed.description,
            image_url: parsed.image_url,
            link: parsed.link,
            etag,
            last_modified,
            allow_insecure_http: effective_http,
            episodes,
            last_refreshed_at: Some(now),
            last_error: None,
        };

        let _guard = self.write_lock.lock().await;
        let (mut doc, rev) = self.load_doc().await?;
        doc.subscriptions.push(subscription.clone());
        save_versioned_json(
            &self.store_path,
            rev + 1,
            &doc,
            MAX_PODCAST_SUBSCRIPTIONS_FILE_BYTES,
        )
        .await?;
        Ok(subscription)
    }

    /// Removes a podcast subscription by `subscription_id`.
    pub async fn unsubscribe(&self, subscription_id: &str) -> NetworkResult<bool> {
        Ok(self.unsubscribe_with_undo(subscription_id).await?.is_some())
    }

    /// Removes a podcast subscription by `subscription_id` and caches an in-memory undo token
    /// so [`Self::restore_subscription`] can restore the subscription and its episode progress.
    pub async fn unsubscribe_with_undo(
        &self,
        subscription_id: &str,
    ) -> NetworkResult<Option<String>> {
        let removed_sub = {
            let _guard = self.write_lock.lock().await;
            let (mut doc, rev) = self.load_doc().await?;
            let Some(pos) = doc
                .subscriptions
                .iter()
                .position(|s| s.id == subscription_id)
            else {
                return Ok(None);
            };
            let sub = doc.subscriptions.remove(pos);
            save_versioned_json(
                &self.store_path,
                rev + 1,
                &doc,
                MAX_PODCAST_SUBSCRIPTIONS_FILE_BYTES,
            )
            .await?;
            sub
        };
        let token = Uuid::new_v4().to_string();
        let mut cache = self.undo_cache.lock().await;
        // CoreStreamsService retains the latest 50 receipts in insertion order.
        if cache.len() == 50 { cache.pop_front(); }
        cache.push_back((token.clone(), removed_sub));
        Ok(Some(token))
    }

    /// Restores a previously unsubscribed podcast subscription using its undo token.
    pub async fn restore_subscription(&self, undo_token: &str) -> NetworkResult<PodcastSubscription> {
        // Serialize restoration and retire this one-shot receipt only after persistence succeeds.
        let _guard = self.write_lock.lock().await;
        let restored = self.undo_cache.lock().await.iter().find(|(key,_)|key==undo_token).map(|(_,sub)|sub.clone()).ok_or_else(|| {
            NetworkError::source(NetworkSourceErrorCode::NotFound,"撤销记录已过期，请重新订阅")
        })?;
        let (mut doc, rev) = self.load_doc().await?;
        if doc.subscriptions.iter().any(|s|s.id==restored.id || s.feed_url==restored.feed_url) {
            return Err(NetworkError::InvalidInput("该播客已重新订阅，已保留当前订阅和进度".into()));
        }
        if doc.subscriptions.len() >= MAX_PODCAST_SUBSCRIPTIONS {
            return Err(NetworkError::LimitExceeded(format!(
                "maximum podcast subscriptions ({MAX_PODCAST_SUBSCRIPTIONS}) reached"
            )));
        }
        doc.subscriptions.push(restored.clone());
        save_versioned_json(&self.store_path,rev+1,&doc,MAX_PODCAST_SUBSCRIPTIONS_FILE_BYTES).await?;
        self.undo_cache.lock().await.retain(|(key,_)|key!=undo_token);
        Ok(restored)
    }

    pub fn saved_episode_progress(&self) -> Option<Arc<SavedEpisodeProgress>> {
        self.progress.borrow().clone()
    }

    /// Updates playback progress and completion flag for a specific episode.
    pub async fn set_episode_progress(
        &self,
        subscription_id: &str,
        guid: &str,
        progress_secs: f64,
        completed: bool,
    ) -> NetworkResult<()> {
        let _guard = self.write_lock.lock().await;
        let (mut doc, rev) = self.load_doc().await?;
        let sub = doc
            .subscriptions
            .iter_mut()
            .find(|s| s.id == subscription_id)
            .ok_or_else(|| {
                NetworkError::source(
                    NetworkSourceErrorCode::NotFound,
                    format!("podcast subscription '{subscription_id}' not found"),
                )
            })?;
        let ep = sub
            .episodes
            .iter_mut()
            .find(|e| e.guid == guid)
            .ok_or_else(|| {
                NetworkError::source(
                    NetworkSourceErrorCode::NotFound,
                    format!("podcast episode '{guid}' not found"),
                )
            })?;
        let seconds = progress_secs.max(0.0);
        if ep.progress_secs == seconds && ep.completed == completed { return Ok(()); }
        ep.progress_secs = seconds;
        ep.completed = completed;
        save_versioned_json(
            &self.store_path,
            rev + 1,
            &doc,
            MAX_PODCAST_SUBSCRIPTIONS_FILE_BYTES,
        )
        .await?;
        self.progress.send_replace(Some(Arc::new(SavedEpisodeProgress{
            subscription: subscription_id.to_owned(), guid: guid.to_owned(),
            seconds:progress_secs.max(0.0),completed
        })));
        Ok(())
    }

    /// Refreshes one subscription using `If-None-Match` / `If-Modified-Since` and preserves episode progress.
    pub async fn refresh_subscription(
        &self,
        subscription_id: &str,
    ) -> NetworkResult<PodcastSubscription> {
        let snapshot = self
            .list_subscriptions()
            .await?
            .into_iter()
            .find(|s| s.id == subscription_id)
            .ok_or_else(|| {
                NetworkError::source(
                    NetworkSourceErrorCode::NotFound,
                    format!("podcast subscription '{subscription_id}' not found"),
                )
            })?;

        let outcome = self
            .fetch_feed(
                &snapshot.feed_url,
                snapshot.etag.as_deref(),
                snapshot.last_modified.as_deref(),
                snapshot.allow_insecure_http,
            )
            .await?;

        let now = Utc::now().to_rfc3339();
        let _guard = self.write_lock.lock().await;
        let (mut doc, rev) = self.load_doc().await?;
        let slot = doc
            .subscriptions
            .iter_mut()
            .find(|s| s.id == subscription_id)
            .ok_or_else(|| {
                NetworkError::source(
                    NetworkSourceErrorCode::NotFound,
                    format!("podcast subscription '{subscription_id}' not found"),
                )
            })?;

        apply_fetch_outcome(slot, outcome, &now);
        let updated = slot.clone();
        save_versioned_json(
            &self.store_path,
            rev + 1,
            &doc,
            MAX_PODCAST_SUBSCRIPTIONS_FILE_BYTES,
        )
        .await?;
        Ok(updated)
    }

    /// Refreshes all subscriptions concurrently (bounded to `PODCAST_REFRESH_CONCURRENCY = 3`).
    pub async fn refresh_all(&self) -> NetworkResult<PodcastRefreshReport> {
        let subscriptions = self.list_subscriptions().await?;
        if subscriptions.is_empty() {
            return Ok(PodcastRefreshReport {
                refreshed: 0,
                not_modified: 0,
                failed: 0,
            });
        }

        let sem = Arc::new(Semaphore::new(PODCAST_REFRESH_CONCURRENCY));
        let mut handles = Vec::with_capacity(subscriptions.len());

        for sub in subscriptions {
            let permit = sem.clone();
            let svc = self.clone();
            handles.push(tokio::spawn(async move {
                let _guard = permit.acquire_owned().await;
                let res = svc
                    .fetch_feed(
                        &sub.feed_url,
                        sub.etag.as_deref(),
                        sub.last_modified.as_deref(),
                        sub.allow_insecure_http,
                    )
                    .await;
                (sub.id, res)
            }));
        }

        let mut outcomes = HashMap::new();
        let mut refreshed = 0usize;
        let mut not_modified = 0usize;
        let mut failed = 0usize;

        for handle in handles {
            if let Ok((sub_id, res)) = handle.await {
                match res {
                    Ok(FeedFetchOutcome::NotModified) => {
                        not_modified += 1;
                        outcomes.insert(sub_id, Ok(FeedFetchOutcome::NotModified));
                    }
                    Ok(upd @ FeedFetchOutcome::Updated { .. }) => {
                        refreshed += 1;
                        outcomes.insert(sub_id, Ok(upd));
                    }
                    Err(err) => {
                        failed += 1;
                        outcomes.insert(sub_id, Err(err.to_string()));
                    }
                }
            } else {
                failed += 1;
            }
        }

        let now = Utc::now().to_rfc3339();
        let _guard = self.write_lock.lock().await;
        let (mut doc, rev) = self.load_doc().await?;
        for sub in &mut doc.subscriptions {
            match outcomes.remove(&sub.id) {
                Some(Ok(outcome)) => apply_fetch_outcome(sub, outcome, &now),
                Some(Err(err_msg)) => {
                    sub.last_error = Some(err_msg);
                    sub.last_refreshed_at = Some(now.clone());
                }
                None => {}
            }
        }
        save_versioned_json(
            &self.store_path,
            rev + 1,
            &doc,
            MAX_PODCAST_SUBSCRIPTIONS_FILE_BYTES,
        )
        .await?;

        Ok(PodcastRefreshReport {
            refreshed,
            not_modified,
            failed,
        })
    }

    async fn fetch_feed(
        &self,
        feed_url: &str,
        etag: Option<&str>,
        last_modified: Option<&str>,
        allow_insecure_http: bool,
    ) -> NetworkResult<FeedFetchOutcome> {
        let url = validate_http_url(feed_url, allow_insecure_http)?;
        let mut req = self.client.get(url).header(USER_AGENT, PODCAST_USER_AGENT);
        if let Some(tag) = etag {
            req = req.header(IF_NONE_MATCH, tag);
        }
        if let Some(lm) = last_modified {
            req = req.header(IF_MODIFIED_SINCE, lm);
        }

        let resp = req.send().await.map_err(|err| map_reqwest_error(&err))?;
        if resp.status() == StatusCode::NOT_MODIFIED {
            return Ok(FeedFetchOutcome::NotModified);
        }
        if !resp.status().is_success() {
            return Err(NetworkError::HttpStatus {
                status: resp.status().as_u16(),
                message: format!("podcast feed returned HTTP {}", resp.status()),
            });
        }

        let new_etag = resp
            .headers()
            .get(ETAG)
            .and_then(|v| v.to_str().ok())
            .map(ToOwned::to_owned);
        let new_last_modified = resp
            .headers()
            .get(LAST_MODIFIED)
            .and_then(|v| v.to_str().ok())
            .map(ToOwned::to_owned);

        let bytes = read_bounded_response_bytes(resp, MAX_PODCAST_FEED_XML_BYTES).await?;
        let xml_text = String::from_utf8_lossy(&bytes);
        let parsed = parse_podcast_feed(&xml_text, allow_insecure_http)?;
        Ok(FeedFetchOutcome::Updated {
            parsed,
            etag: new_etag,
            last_modified: new_last_modified,
        })
    }

    async fn load_doc(&self) -> NetworkResult<(PodcastSubscriptionsDocument, u64)> {
        let (opt, rev) =
            load_versioned_or_legacy(&self.store_path, MAX_PODCAST_SUBSCRIPTIONS_FILE_BYTES)
                .await?;
        Ok((opt.unwrap_or_default(), rev))
    }
}

/// Spawns a periodic background scheduler (`6` hours default) refreshing all podcast feeds
/// until `shutdown` transitions to `true`.
pub fn spawn_refresh_scheduler(
    service: PodcastService,
    interval_override: Option<Duration>,
    mut shutdown: watch::Receiver<bool>,
) -> JoinHandle<()> {
    let period =
        interval_override.unwrap_or_else(|| Duration::from_secs(PODCAST_REFRESH_INTERVAL_SECS));
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(period);
        // Consume the immediate initial tick so periodic runs happen on interval cadence.
        ticker.tick().await;
        loop {
            tokio::select! {
                _ = ticker.tick() => {
                    if *shutdown.borrow() {
                        break;
                    }
                    let _ = service.refresh_all().await;
                }
                changed = shutdown.changed() => {
                    if changed.is_err() || *shutdown.borrow() {
                        break;
                    }
                }
            }
        }
    })
}

fn normalize_playback_rate(rate: f32) -> f32 {
    if !rate.is_finite() || rate <= 0.0 {
        return 1.0;
    }
    rate.clamp(0.5, 3.0)
}

fn apply_fetch_outcome(sub: &mut PodcastSubscription, outcome: FeedFetchOutcome, now_iso: &str) {
    match outcome {
        FeedFetchOutcome::NotModified => {
            sub.last_refreshed_at = Some(now_iso.to_owned());
            sub.last_error = None;
        }
        FeedFetchOutcome::Updated {
            parsed,
            etag,
            last_modified,
        } => {
            sub.title = parsed.title;
            sub.author = parsed.author.or_else(|| sub.author.clone());
            sub.description = parsed.description.or_else(|| sub.description.clone());
            sub.image_url = parsed.image_url.or_else(|| sub.image_url.clone());
            sub.link = parsed.link.or_else(|| sub.link.clone());
            if etag.is_some() {
                sub.etag = etag;
            }
            if last_modified.is_some() {
                sub.last_modified = last_modified;
            }
            sub.episodes = materialize_episodes(&sub.id, parsed.episodes, &sub.episodes);
            sub.last_refreshed_at = Some(now_iso.to_owned());
            sub.last_error = None;
        }
    }
}

fn materialize_episodes(
    subscription_id: &str,
    parsed: Vec<ParsedPodcastEpisode>,
    prior: &[PodcastEpisode],
) -> Vec<PodcastEpisode> {
    let mut by_guid: HashMap<&str, (f64, bool)> = HashMap::new();
    let mut by_url: HashMap<&str, (f64, bool)> = HashMap::new();
    for old in prior {
        by_guid.insert(&old.guid, (old.progress_secs, old.completed));
        by_url.insert(&old.audio_url, (old.progress_secs, old.completed));
    }

    parsed
        .into_iter()
        .take(MAX_PODCAST_EPISODES_PER_FEED)
        .map(|ep| {
            let (progress_secs, completed) = by_guid
                .get(ep.guid.as_str())
                .or_else(|| by_url.get(ep.audio_url.as_str()))
                .copied()
                .unwrap_or((0.0, false));
            PodcastEpisode {
                portable_duration_seconds:None,
                id: build_podcast_track_id(subscription_id, &ep.guid),
                guid: ep.guid,
                title: ep.title,
                audio_url: ep.audio_url,
                description: ep.description,
                published_at: ep.published_at,
                duration_secs: ep.duration_secs,
                image_url: ep.image_url,
                mime_type: ep.mime_type,
                size_bytes: ep.size_bytes,
                progress_secs,
                completed,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tempfile::TempDir;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn default_playback_rate_persists_and_clamps() {
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join("podcast-subscriptions.json");
        let svc = PodcastService::new(&path).unwrap();
        assert!((svc.get_default_playback_rate().await.unwrap() - 1.0).abs() < 1e-6);

        let saved = svc.set_default_playback_rate(1.5).await.unwrap();
        assert!((saved - 1.5).abs() < 1e-6);
        // Reload a fresh service instance pointing at the same file to confirm persistence.
        let reloaded = PodcastService::new(&path).unwrap();
        assert!((reloaded.get_default_playback_rate().await.unwrap() - 1.5).abs() < 1e-6);

        assert!((reloaded.set_default_playback_rate(9.0).await.unwrap() - 3.0).abs() < 1e-6);
        assert!((reloaded.set_default_playback_rate(0.1).await.unwrap() - 0.5).abs() < 1e-6);
    }

    #[tokio::test]
    async fn etag_304_refresh_and_unsubscribe_undo_preserve_progress() {
        let tmp = TempDir::new().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let base = format!("http://127.0.0.1:{}", addr.port());
        let feed_url = format!("{base}/feed.xml");
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_bg = Arc::clone(&hits);
        let base_bg = base.clone();

        let srv = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let h = Arc::clone(&hits_bg);
                let b = base_bg.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    h.fetch_add(1, Ordering::AcqRel);
                    let has_etag = req
                        .lines()
                        .any(|l| l.to_ascii_lowercase().starts_with("if-none-match:") && l.contains("\"v1\""));
                    if has_etag {
                        let resp = "HTTP/1.1 304 Not Modified\r\nETag: \"v1\"\r\nConnection: close\r\n\r\n";
                        let _ = sock.write_all(resp.as_bytes()).await;
                    } else {
                        let xml = format!(
                            r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd">
  <channel>
    <title>Twilight HiFi Pod</title>
    <itunes:author>Echo Studio</itunes:author>
    <item>
      <guid>ep-001</guid>
      <title>Episode One</title>
      <enclosure url="{b}/ep1.wav" length="4096" type="audio/wav" />
      <itunes:duration>00:10:00</itunes:duration>
    </item>
  </channel>
</rss>"#
                        );
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/rss+xml\r\nETag: \"v1\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            xml.len(),
                            xml
                        );
                        let _ = sock.write_all(resp.as_bytes()).await;
                    }
                });
            }
        });

        let svc = PodcastService::new(tmp.path().join("podcasts.json")).unwrap();
        let sub = svc.subscribe(&feed_url, true).await.unwrap();
        assert_eq!(sub.title, "Twilight HiFi Pod");
        assert_eq!(sub.etag.as_deref(), Some("\"v1\""));
        assert_eq!(sub.episodes.len(), 1);
        assert_eq!(sub.episodes[0].guid, "ep-001");

        // Persist episode progress and completion state.
        svc.set_episode_progress(&sub.id, "ep-001", 142.5, false)
            .await
            .unwrap();

        // Refresh hits 304 Not Modified and preserves progress.
        let report = svc.refresh_all().await.unwrap();
        assert_eq!(report.not_modified, 1);
        assert_eq!(report.failed, 0);
        assert_eq!(hits.load(Ordering::Acquire), 2);
        let after_304 = svc.list_subscriptions().await.unwrap();
        assert!((after_304[0].episodes[0].progress_secs - 142.5).abs() < 1e-6);

        // Unsubscribe with undo removes from disk, restore_subscription brings it back with progress intact.
        let token = svc
            .unsubscribe_with_undo(&sub.id)
            .await
            .unwrap()
            .expect("undo token");
        assert!(svc.list_subscriptions().await.unwrap().is_empty());

        // A new subscription to this feed owns its own identity and progress.
        // Reject the old undo without consuming it or replacing the new subscription.
        let fresh=svc.subscribe(&feed_url,true).await.unwrap();
        assert_ne!(fresh.id,sub.id);
        assert!(svc.restore_subscription(&token).await.unwrap_err().to_string().contains("已重新订阅"));
        assert_eq!(svc.list_subscriptions().await.unwrap()[0].id,fresh.id);
        svc.unsubscribe(&fresh.id).await.unwrap();
        let restored = svc.restore_subscription(&token).await.unwrap();
        assert_eq!(svc.restore_subscription(&token).await.unwrap_err().source_code(),NetworkSourceErrorCode::NotFound);
        assert_eq!(restored.id, sub.id);
        assert!((restored.episodes[0].progress_secs - 142.5).abs() < 1e-6);
        assert_eq!(svc.list_subscriptions().await.unwrap().len(), 1);

        let (mut doc,revision)=svc.load_doc().await.unwrap();
        doc.subscriptions=(0..51).map(|n|PodcastSubscription{
            id:format!("history-{n}"),feed_url:format!("{feed_url}?history={n}"),..restored.clone()
        }).collect();
        save_versioned_json(&svc.store_path,revision+1,&doc,MAX_PODCAST_SUBSCRIPTIONS_FILE_BYTES).await.unwrap();
        let mut tokens=Vec::new();
        for n in 0..51 {tokens.push(svc.unsubscribe_with_undo(&format!("history-{n}")).await.unwrap().unwrap());}
        assert_eq!(svc.restore_subscription(&tokens[0]).await.unwrap_err().source_code(),NetworkSourceErrorCode::NotFound);
        assert_eq!(svc.restore_subscription(&tokens[1]).await.unwrap().id,"history-1");
        assert_eq!(svc.restore_subscription(&tokens[50]).await.unwrap().id,"history-50");

        srv.abort();
    }
}
