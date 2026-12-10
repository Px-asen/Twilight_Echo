//! Isolated acceptance transport for the unchanged NCM provider. This module is absent
//! from production builds; normal media validation runs before the request reaches it.
use crate::error::{PluginError, Result};
use reqwest::Response;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};
pub const HOST: &str = "ncm-audio.fixture.invalid";
#[derive(Clone)]
pub struct Media {
    profile: PathBuf,
    waves: Arc<[OnceLock<Arc<[u8]>>; 3]>,
}
impl Media {
    pub fn new(profile: &Path) -> Self {
        Self {
            profile: profile.to_owned(),
            waves: Arc::new(Default::default()),
        }
    }
    pub(crate) fn get(&self, url: &url::Url, headers: &[(String, String)]) -> Result<Response> {
        let (i, id, hz) = match url.path() {
            "/session-41021/501.wav" => (0u8, 501, 330.),
            "/session-41021/502.wav" => (1, 502, 660.),
            "/session-41021/503.wav" => (2, 503, 880.),
            _ => return Err(PluginError::Security("not a test recording".into())),
        };
        if url.scheme() != "https"
            || url.host_str() != Some(HOST)
            || url.port().is_some()
            || url.query().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err(PluginError::Security(
                "not an authorized fixture CDN".into(),
            ));
        }
        if self.profile.join(format!("unavailable-{id}")).is_file() {
            return Ok(http::Response::builder()
                .status(503)
                .body(reqwest::Body::from("offline fixture unavailable"))
                .unwrap()
                .into());
        }
        let wav = self.waves[i as usize].get_or_init(|| wave(hz));
        let mut start = 0usize;
        let mut end = wav.len() - 1;
        let mut status = 200;
        if let Some(range) = headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("range"))
            .map(|(_, v)| v.as_str())
        {
            let (l, r) = range
                .strip_prefix("bytes=")
                .and_then(|v| v.split_once('-'))
                .ok_or_else(|| PluginError::InvalidInput("invalid fixture range".into()))?;
            start = l
                .parse()
                .map_err(|_| PluginError::InvalidInput("invalid fixture offset".into()))?;
            if !r.is_empty() {
                end = r
                    .parse::<usize>()
                    .map_err(|_| PluginError::InvalidInput("invalid end".into()))?
                    .min(end);
            }
            if start > end {
                return Ok(http::Response::builder()
                    .status(416)
                    .body(reqwest::Body::from(""))
                    .unwrap()
                    .into());
            }
            status = 206;
        }
        let mut res = http::Response::builder()
            .status(status)
            .header("content-type", "audio/wav")
            .header("accept-ranges", "bytes")
            .header("content-length", end - start + 1);
        if status == 206 {
            res = res.header(
                "content-range",
                format!("bytes {start}-{end}/{}", wav.len()),
            );
        }
        Ok(res
            .body(reqwest::Body::from(wav[start..=end].to_vec()))
            .unwrap()
            .into())
    }
}
fn wave(hz: f32) -> Arc<[u8]> {
    let rate = 48000u32;
    let frames = rate * 18;
    let bytes = frames * 4;
    let mut v = Vec::with_capacity(44 + bytes as usize);
    v.extend(b"RIFF");
    v.extend((bytes + 36).to_le_bytes());
    v.extend(b"WAVEfmt ");
    v.extend(16u32.to_le_bytes());
    v.extend(1u16.to_le_bytes());
    v.extend(2u16.to_le_bytes());
    v.extend(rate.to_le_bytes());
    v.extend((rate * 4).to_le_bytes());
    v.extend(4u16.to_le_bytes());
    v.extend(16u16.to_le_bytes());
    v.extend(b"data");
    v.extend(bytes.to_le_bytes());
    for i in 0..frames {
        let s =
            (4500. * (i as f32 * hz * std::f32::consts::TAU / rate as f32).sin()).round() as i16;
        v.extend(s.to_le_bytes());
        v.extend(s.to_le_bytes());
    }
    v.into()
}
