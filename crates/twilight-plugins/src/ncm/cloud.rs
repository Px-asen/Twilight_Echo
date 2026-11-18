//! NetEase Cloud Drive upload (NOS direct upload + `cloud/upload/token` +
//! `cloud/upload/complete` + `cloud/pub`) and bounded track download helper.

use crate::error::{PluginError, Result};
use crate::ncm::crypto::hex_md5;
use crate::ncm::gateway::PureRustNcmGateway;
use crate::proxy::{SafeFetchOptions, read_response_bounded, read_stream_bounded_to_file};
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use url::Url;

pub const MAX_NCM_CLOUD_UPLOAD_BYTES: usize = 200 * 1024 * 1024;
pub const MAX_NCM_CLOUD_DOWNLOAD_BYTES: u64 = 250 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedCloudFilename {
    pub artist: String,
    pub title: String,
    pub ext: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NcmCloudUploadResult {
    pub song_id: String,
    pub file_name: String,
    pub md5: String,
    pub size_bytes: usize,
    pub object_key: String,
    pub private_cloud_published: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NcmCloudDownloadResult {
    pub song_id: String,
    pub saved_path: PathBuf,
    pub size_bytes: u64,
    pub sha256: String,
}

/// Parses `"Artist - Title.ext"` or `"Title.ext"` filenames into upload metadata cleanly.
pub fn parse_cloud_filename(path: &Path) -> ParsedCloudFilename {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("mp3")
        .to_ascii_lowercase();
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Unknown")
        .trim();

    if let Some((artist, title)) = stem.split_once(" - ") {
        let a = artist.trim();
        let t = title.trim();
        if !a.is_empty() && !t.is_empty() {
            return ParsedCloudFilename {
                artist: a.to_string(),
                title: t.to_string(),
                ext,
            };
        }
    }
    ParsedCloudFilename {
        artist: "Unknown".into(),
        title: stem.to_string(),
        ext,
    }
}

/// Implements NCM Private Cloud Drive uploads and downloads directly in Rust.
#[derive(Clone)]
pub struct CoreNcmCloudTransferService {
    gateway: PureRustNcmGateway,
}

impl CoreNcmCloudTransferService {
    pub fn new(gateway: PureRustNcmGateway) -> Self {
        Self { gateway }
    }

    /// Uploads a local audio file via `cloud/upload/token` -> NOS `POST` -> `cloud/upload/complete` -> `cloud/pub`.
    pub async fn upload_file(
        &self,
        file_path: &Path,
        cookie: &str,
        title_override: Option<&str>,
        artist_override: Option<&str>,
        album_override: Option<&str>,
    ) -> Result<NcmCloudUploadResult> {
        let meta = fs::metadata(file_path)?;
        if !meta.is_file() {
            return Err(PluginError::InvalidInput(format!(
                "cloud upload target is not a file: {}",
                file_path.display()
            )));
        }
        if meta.len() as usize > MAX_NCM_CLOUD_UPLOAD_BYTES {
            return Err(PluginError::InvalidInput(format!(
                "cloud upload file exceeds {} bytes",
                MAX_NCM_CLOUD_UPLOAD_BYTES
            )));
        }

        let payload = fs::read(file_path)?;
        let md5 = hex_md5(&payload);
        let parsed = parse_cloud_filename(file_path);
        let file_name = file_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("track.mp3")
            .to_string();
        let song_name = title_override
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&parsed.title)
            .to_string();
        let artist_name = artist_override
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&parsed.artist)
            .to_string();
        let album_name = album_override
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Unknown")
            .to_string();

        let token_resp = self
            .gateway
            .invoke(
                "/cloud/upload/token",
                &json!({
                    "filename": file_name,
                    "ext": parsed.ext,
                    "md5": md5,
                    "cookie": cookie,
                }),
            )
            .await?;

        let result_obj = token_resp.body.get("result").unwrap_or(&token_resp.body);
        let object_key = result_obj
            .get("objectKey")
            .and_then(Value::as_str)
            .ok_or_else(|| PluginError::Network("cloud/upload/token missing objectKey".into()))?
            .to_string();
        let nos_token = result_obj
            .get("token")
            .and_then(Value::as_str)
            .ok_or_else(|| PluginError::Network("cloud/upload/token missing x-nos-token".into()))?
            .to_string();
        let resource_id = result_obj
            .get("resourceId")
            .and_then(|v| {
                v.as_str()
                    .map(ToString::to_string)
                    .or_else(|| v.as_i64().map(|n| n.to_string()))
            })
            .ok_or_else(|| PluginError::Network("cloud/upload/token missing resourceId".into()))?;
        let bucket = result_obj
            .get("bucket")
            .and_then(Value::as_str)
            .unwrap_or("jd-musicrep-privatecloud-audio-public");

        let escaped_key = object_key.replace('/', "%2F");
        let nos_url = format!(
            "{}/{bucket}/{escaped_key}?offset=0&complete=true&version=1.0",
            self.gateway
                .config()
                .nos_upload_domain
                .trim_end_matches('/'),
        );
        let parsed_nos = Url::parse(&nos_url).map_err(|e| {
            PluginError::InvalidInput(format!("invalid NOS upload URL `{nos_url}`: {e}"))
        })?;

        let mime = match parsed.ext.as_str() {
            "flac" => "audio/flac",
            "wav" => "audio/wav",
            "m4a" | "aac" => "audio/mp4",
            _ => "audio/mpeg",
        };
        let nos_headers = vec![
            ("x-nos-token".into(), nos_token),
            ("Content-MD5".into(), md5.clone()),
            ("Content-Type".into(), mime.into()),
        ];

        let nos_resp = self
            .gateway
            .http_client()
            .send_once(
                Method::POST,
                &parsed_nos,
                &nos_headers,
                Some(&payload),
                None,
            )
            .await?;
        let nos_status = nos_resp.status().as_u16();
        let _nos_body = read_response_bounded(nos_resp, 1024 * 1024).await?;
        if !(200..300).contains(&nos_status) {
            return Err(PluginError::Network(format!(
                "NOS cloud upload failed with HTTP {nos_status}"
            )));
        }

        let complete_resp = self
            .gateway
            .invoke(
                "/cloud/upload/complete",
                &json!({
                    "md5": md5,
                    "songid": resource_id,
                    "filename": file_name,
                    "song": song_name,
                    "album": album_name,
                    "artist": artist_name,
                    "bitrate": 320,
                    "resourceId": resource_id,
                    "cookie": cookie,
                }),
            )
            .await?;

        let song_id = complete_resp
            .body
            .get("songId")
            .or_else(|| complete_resp.body.pointer("/privateCloud/songId"))
            .and_then(|v| {
                v.as_str()
                    .map(ToString::to_string)
                    .or_else(|| v.as_i64().map(|n| n.to_string()))
            })
            .unwrap_or_else(|| resource_id.clone());

        let pub_resp = self
            .gateway
            .invoke(
                "/cloud/pub",
                &json!({
                    "songid": song_id,
                    "cookie": cookie,
                }),
            )
            .await?;

        let published = pub_resp
            .body
            .get("code")
            .and_then(Value::as_i64)
            .is_some_and(|c| c == 200);

        Ok(NcmCloudUploadResult {
            song_id,
            file_name,
            md5,
            size_bytes: payload.len(),
            object_key,
            private_cloud_published: published,
        })
    }

    /// Resolves `/song/cloud/download` or `/song/url/v1` and streams the cloud track safely to `dest_file`.
    pub async fn download_cloud_track(
        &self,
        song_id: &str,
        cookie: &str,
        dest_file: &Path,
    ) -> Result<NcmCloudDownloadResult> {
        let dl_resp = self
            .gateway
            .invoke(
                "/song/cloud/download",
                &json!({
                    "id": song_id,
                    "br": 999_000,
                    "cookie": cookie,
                }),
            )
            .await?;
        let url_str = dl_resp
            .body
            .pointer("/data/url")
            .or_else(|| dl_resp.body.pointer("/data/0/url"))
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| {
                PluginError::NotFound(format!("no cloud download URL for track {song_id}"))
            })?
            .to_string();

        if let Some(parent) = dest_file.parent() {
            fs::create_dir_all(parent)?;
        }
        let stream = self
            .gateway
            .http_client()
            .open_safe_stream(
                &url_str,
                SafeFetchOptions {
                    allow_loopback_http: self.gateway.config().allow_loopback_http,
                    max_bytes: MAX_NCM_CLOUD_DOWNLOAD_BYTES as usize,
                    max_redirects: 5,
                },
            )
            .await?;
        let (size_bytes, sha256) =
            read_stream_bounded_to_file(stream, dest_file, MAX_NCM_CLOUD_DOWNLOAD_BYTES).await?;

        Ok(NcmCloudDownloadResult {
            song_id: song_id.to_string(),
            saved_path: dest_file.to_path_buf(),
            size_bytes,
            sha256,
        })
    }
}
