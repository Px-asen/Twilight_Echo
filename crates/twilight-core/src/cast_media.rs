//! The renderer receives one logical recording, not the physical disc containing it.
use crate::{CoreError, CoreResult};
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use tempfile::TempDir;
use twilight_bridge::{CastDeviceInfo, remote::MediaStreamGrantStore};
use twilight_db::queue::QueueEntryView;
use twilight_media::cue::CueRange;

#[path = "cast_paths.rs"]
pub(super) mod paths;
pub(super) struct CastTrack {
    pub title: String,
    pub artist: String,
    pub album: String,
    source: String,
    range: Option<CueRange>,
    pub remote: bool,
    protected: Option<twilight_plugins::mv_media::GrantedMedia>,
}

impl CastTrack {
    pub fn selection(
        rt: &super::TwilightRuntime,
        entry: &QueueEntryView,
    ) -> CoreResult<(Value, Option<CueRange>)> {
        let db = rt.app().db();
        let snapshot: Option<Value> = entry
            .snapshot_json
            .as_deref()
            .map(serde_json::from_str)
            .transpose()?;
        let mut value = if let Some(row) = &entry.track {
            let mut data = db.read(|c| twilight_db::music_search::track_data(c, row))?;
            if let Some(s) = snapshot.as_ref() {
                // Queue snapshots can identify a provider or a CUE subrange even
                // when the library happens to have a row with the same track ID.
                if s["playlistSourceSnapshot"] == true
                    || s.get("source")
                        .and_then(Value::as_str)
                        .is_some_and(|v| v != row.source)
                    || s.get("filePath").and_then(Value::as_str).is_some_and(|v| {
                        !v.is_empty()
                            && twilight_db::identity::normalize_portable_library_path(v)
                                != row.portable_path
                    })
                {
                    data = s.clone();
                } else {
                    for k in [
                        "cueRange",
                        "cueStartSec",
                        "cueEndSec",
                        "subTrack",
                        "streamUrl",
                        "url",
                    ] {
                        if let Some(v) = s.get(k).filter(|v| !v.is_null()) {
                            data[k] = v.clone();
                        }
                    }
                }
            }
            data
        } else {
            snapshot.ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(
                        rt.app().resolved_locale(),
                        "当前曲目没有投送来源",
                        "Current track has no cast source",
                    )
                    .into(),
                )
            })?
        };
        let range = Self::parse_range(&mut value, rt.app().resolved_locale())?;
        Ok((value, range))
    }
    #[cfg(test)]
    async fn from_entry(rt: &super::TwilightRuntime, entry: &QueueEntryView) -> CoreResult<Self> {
        Self::resolve(rt, entry, Self::selection(rt, entry)?).await
    }
    pub async fn resolve(
        rt: &super::TwilightRuntime,
        entry: &QueueEntryView,
        (mut value, range): (Value, Option<CueRange>),
    ) -> CoreResult<Self> {
        let locale = rt.app().resolved_locale();
        if let Some(binding) = value
            .as_object_mut()
            .and_then(|v| v.remove("nativeProviderAudio"))
        {
            let provider = binding["providerId"]
                .as_str()
                .filter(|v| !v.is_empty())
                .ok_or_else(|| {
                    CoreError::invalid_arg(crate::i18n::pick(
                        locale,
                        "当前音源身份无效",
                        "Current audio source identity is invalid",
                    ))
                })?;
            if binding["token"].as_str().is_none_or(str::is_empty)
                || value["source"] != provider
                || value["id"] != entry.track_id
            {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "当前曲目的音源身份已改变",
                        "Audio source identity for current track has changed",
                    )
                    .into(),
                ));
            }
            let mgr = rt.plugin_manager();
            let (owner, _) = mgr
                .browse_identity(provider)
                .await?
                .filter(|(r, _)| {
                    (binding["pluginId"] == r.plugin_id
                        || binding["fromHistory"] == true && binding["pluginId"] == "")
                        && r.supported_methods.iter().any(|m| m == "getPlaybackUrl")
                        && r.health.as_ref().is_none_or(|h| h["available"] != false)
                })
                .ok_or_else(|| {
                    CoreError::NotFound(
                        crate::i18n::pick(
                            locale,
                            "当前曲目的音源未就绪",
                            "Audio source for current track is not ready",
                        )
                        .into(),
                    )
                })?;
            let epoch = mgr
                .account_generation(&owner.plugin_id, provider)
                .await
                .ok_or_else(|| {
                    CoreError::Conflict(
                        crate::i18n::pick(
                            locale,
                            "音源账号未就绪",
                            "Audio source account is not ready",
                        )
                        .into(),
                    )
                })?;
            let quality = binding["quality"].as_str().unwrap_or("auto");
            let raw = mgr.invoke_provider(&owner.plugin_id, provider, "getPlaybackUrl",
                &[value.clone(),serde_json::json!({"quality": quality,"force":false,"_twilightSourceIdentity":true})],None).await?;
            let actual = raw["streamUrl"]
                .as_str()
                .or_else(|| raw["url"].as_str())
                .or_else(|| raw.as_str())
                .ok_or_else(|| {
                    CoreError::invalid_arg(crate::i18n::pick(
                        locale,
                        "当前音源没有返回可投送地址",
                        "Current audio source did not return a castable URL",
                    ))
                })?;
            let track = if actual.starts_with("twilight-selfhost-media:") {
                Self::protected(
                    rt,
                    entry,
                    &value,
                    &owner.plugin_id,
                    provider,
                    quality,
                    range,
                )
                .await?
            } else {
                // A native provider cannot nominate a user's library file. As in the audio
                // host, the only provider-owned local source is the bundled NetEase cache.
                let source = if Path::new(actual).is_absolute() {
                    if owner.plugin_id != twilight_plugins::types::INTERNAL_NCM_PLUGIN_ID
                        || provider != "ncm"
                    {
                        return Err(CoreError::invalid_arg(crate::i18n::pick(
                            locale,
                            "此音源不能授权本机文件",
                            "This audio source cannot authorize local files",
                        )));
                    }
                    let p = std::fs::canonicalize(actual)?;
                    let cache =
                        std::fs::canonicalize(rt.app().paths().cache_dir.join("ncm-cache"))?;
                    if !p.starts_with(cache) || !p.is_file() {
                        return Err(CoreError::invalid_arg(crate::i18n::pick(
                            locale,
                            "不在已授权的网易云缓存中",
                            "Not inside authorized NetEase Cloud Music cache",
                        )));
                    }
                    p.to_string_lossy().into_owned()
                } else if url::Url::parse(actual)
                    .is_ok_and(|u| matches!(u.scheme(), "http" | "https"))
                {
                    actual.to_owned()
                } else {
                    return Err(CoreError::invalid_arg(crate::i18n::pick(
                        locale,
                        "此音源仅提供播放器内受控媒体，投送设备不可访问",
                        "This audio source only provides player-managed media unavailable to cast devices",
                    )));
                };
                value["streamUrl"] = source.into();
                value["url"] = Value::Null;
                value["filePath"] = Value::Null;
                Self::from_data(value, &entry.track_id, range, locale)?
            };
            if mgr.account_generation(&owner.plugin_id, provider).await != Some(epoch) {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "音源账号已变化，请重新选择",
                        "Audio source account changed; please re-select",
                    )
                    .into(),
                ));
            }
            return Ok(track);
        }
        Self::from_data(value, &entry.track_id, range, locale)
    }
    async fn protected(
        rt: &super::TwilightRuntime,
        entry: &QueueEntryView,
        value: &Value,
        plugin: &str,
        provider: &str,
        quality: &str,
        range: Option<CueRange>,
    ) -> CoreResult<Self> {
        let locale = rt.app().resolved_locale();
        // Both reviewed packages verify the selected origin when resolving the recording:
        // Jellyfin embeds the base in each ID; Navidrome's host verifies the stamped origin.
        let origin = match (provider, plugin) {
            ("jellyfin", "com.twilightecho.provider.jellyfin") => {
                let id = entry
                    .track_id
                    .strip_prefix("jellyfin:")
                    .and_then(|s| s.split_once(':'))
                    .map(|(s, _)| s)
                    .ok_or_else(|| {
                        CoreError::invalid_arg(crate::i18n::pick(
                            locale,
                            "缺少自建服务器曲目归属",
                            "Missing self-hosted server track ownership",
                        ))
                    })?;
                let mut pairs = url::form_urlencoded::parse(id.as_bytes());
                let (s, v) = pairs
                    .next()
                    .ok_or_else(|| {
                        CoreError::invalid_arg(crate::i18n::pick(
                            locale,
                            "自建服务器身份无效",
                            "Invalid self-hosted server identity",
                        ))
                    })?;
                if !v.is_empty() || pairs.next().is_some() {
                    return Err(CoreError::invalid_arg(crate::i18n::pick(
                        locale,
                        "自建服务器身份无效",
                        "Invalid self-hosted server identity",
                    )));
                }
                s.into_owned()
            }
            ("navidrome", "com.twilightecho.provider.navidrome") => value["nativeSelfhostOrigin"]
                .as_str()
                .ok_or_else(|| {
                    CoreError::invalid_arg(crate::i18n::pick(
                        locale,
                        "请重新打开服务器曲库以确认曲目归属",
                        "Please reopen the server library to confirm track ownership",
                    ))
                })?
                .to_owned(),
            _ => {
                return Err(CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "该受控音源不能投送",
                    "This controlled audio source cannot be cast",
                )));
            }
        };
        twilight_bridge::cast_media::authorize_cast_upstream(&origin)?;
        let result = rt
            .plugin_manager()
            .resolve_recording(plugin, provider, value, quality, false)
            .await?;
        let twilight_plugins::mv_media::RecordingSource::Remote { media, .. } = result else {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "自建音源未报告远端曲目",
                "Self-hosted source did not report a remote track",
            )));
        };
        let mut display = value.clone();
        display["streamUrl"] = origin.into();
        let mut t = Self::from_data(display, &entry.track_id, range, locale)?;
        t.protected = Some(media);
        Ok(t)
    }
    fn parse_range(
        value: &mut Value,
        locale: crate::i18n::AppLocale,
    ) -> CoreResult<Option<CueRange>> {
        if value["cueRange"].is_null() && value["cueStartSec"].is_number() {
            value["cueRange"] = serde_json::json!({"startSeconds":value["cueStartSec"],"endSeconds":value["cueEndSec"]});
        }
        let range = if !value["cueRange"].is_null() {
            let r: CueRange = serde_json::from_value(value["cueRange"].clone()).map_err(|_| {
                CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "无效的投送 CUE 区间",
                    "Invalid cast CUE range",
                ))
            })?;
            if !r.start_seconds.is_finite()
                || r.start_seconds < 0.
                || !r.end_seconds.is_some_and(|end| {
                    end.is_finite() && end > r.start_seconds && end <= 9_007_199_254_740_991.
                })
                || [
                    r.pregap_seconds,
                    r.source_pregap_seconds,
                    r.virtual_pregap_seconds,
                ]
                .iter()
                .any(|n| !n.is_finite() || *n < 0.)
                || r.source_pregap_seconds > r.start_seconds
            {
                return Err(CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "无效的投送 CUE 区间",
                    "Invalid cast CUE range",
                )));
            }
            Some(r)
        } else {
            if value["subTrack"].as_str().is_some_and(|s| !s.is_empty())
                || value["sacdIsoTrack"].is_number()
                || value["sacdSource"].is_string()
            {
                return Err(CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "投送设备不支持原生容器子轨，请在本机播放",
                    "Cast devices do not support native container subtracks; please play locally",
                )));
            }
            None
        };
        Ok(range)
    }
    fn from_data(
        value: Value,
        fallback: &str,
        range: Option<CueRange>,
        locale: crate::i18n::AppLocale,
    ) -> CoreResult<Self> {
        let source = ["streamUrl", "url", "filePath"]
            .into_iter()
            .find_map(|k| value[k].as_str().filter(|v| !v.trim().is_empty()))
            .ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(
                        locale,
                        "当前曲目缺少可投送的音频路径",
                        "Current track is missing a castable audio path",
                    )
                    .into(),
                )
            })?
            .to_owned();
        let remote = source
            .get(..7)
            .is_some_and(|s| s.eq_ignore_ascii_case("http://"))
            || source
                .get(..8)
                .is_some_and(|s| s.eq_ignore_ascii_case("https://"));
        if remote {
            twilight_bridge::cast_media::authorize_cast_upstream(&source)?;
        }
        Ok(Self {
            title: value["title"].as_str().unwrap_or(fallback).into(),
            artist: value["artist"].as_str().unwrap_or("").into(),
            album: value["album"].as_str().unwrap_or("").into(),
            source,
            range,
            remote,
            protected: None,
        })
    }

    pub async fn prepare(&self, rt: &super::TwilightRuntime) -> CoreResult<Prepared> {
        let locale = rt.app().resolved_locale();
        let cache = &rt.app().paths().cache_dir;
        let physical = if self.remote {
            None
        } else {
            Some(paths::authorize(rt, &self.source)?)
        };

        let controlled = if let Some(g) = &self.protected {
            Some(Arc::new(g.open().await.map_err(|_| {
                CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "自建服务器的投送媒体授权不可用",
                        "Self-hosted server cast media authorization is unavailable",
                    )
                    .into(),
                )
            })?))
        } else {
            None
        };
        let Some(range) = self.range else {
            return Ok(Prepared {
                source: physical
                    .as_ref()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_else(|| self.source.clone()),
                remote: self.remote,
                files: None,
                controlled,
            });
        };
        let dir = cache.join("cast-media");
        tokio::fs::create_dir_all(&dir).await?;
        let files = tempfile::Builder::new()
            .prefix("segment-")
            .tempdir_in(dir)?;
        let staged = files.path().join("source.audio");
        if let Some(reader) = &controlled {
            use tokio::io::AsyncWriteExt;
            let mut f = tokio::fs::File::create(&staged).await?;
            let mut off = 0;
            let mut bytes = vec![0; 64 * 1024];
            while off < reader.byte_len() {
                let n = reader
                    .read_at(off, &mut bytes)
                    .await
                    .map_err(|_| {
                        CoreError::Conflict(
                            crate::i18n::pick(
                                locale,
                                "自建服务器媒体授权已失效",
                                "Self-hosted server media authorization expired",
                            )
                            .into(),
                        )
                    })?;
                if n == 0 {
                    return Err(CoreError::Conflict(
                        crate::i18n::pick(locale, "投送源读取中断", "Cast source read interrupted")
                            .into(),
                    ));
                }
                f.write_all(&bytes[..n]).await?;
                off += n as u64;
            }
            f.flush().await?;
        } else if self.remote {
            twilight_bridge::cast_media::stage_cast_upstream(&self.source, &staged).await?;
        }
        let input = if self.remote {
            staged.clone()
        } else {
            physical.expect("authorized local track")
        };
        // Owning the directory inside the worker prevents an abandoned await from deleting an active render.
        let remote = self.remote;
        tokio::task::spawn_blocking(move || -> CoreResult<Prepared> {
            let output = files.path().join("audio.wav");
            tae::Engine::render_pcm_segment_to_file(
                &input.to_string_lossy(),
                &output,
                range.start_seconds,
                range.end_seconds.unwrap(),
                range.virtual_pregap_seconds,
            )?;
            if remote {
                std::fs::remove_file(staged)?;
            }
            Ok(Prepared {
                source: output.to_string_lossy().into_owned(),
                remote: false,
                files: Some(files),
                controlled,
            })
        })
        .await
        .map_err(|e| {
            CoreError::Conflict(match locale {
                crate::i18n::AppLocale::ZhCn => format!("投送音频准备被中断：{e}"),
                crate::i18n::AppLocale::EnUs => {
                    format!("Cast audio preparation was interrupted: {e}")
                }
            })
        })?
    }
}

#[path = "cast_reader.rs"]
mod guarded;
pub(super) struct Prepared {
    controlled: Option<Arc<twilight_plugins::mv_media::MediaReader>>,
    pub source: String,
    pub remote: bool,
    files: Option<TempDir>,
}
pub(super) struct CastLease {
    pub device: CastDeviceInfo,
    pub stop_acknowledged: bool,
    pub ready: bool,
    store: Arc<MediaStreamGrantStore>,
    token: String,
    files: Option<TempDir>,
}
impl Prepared {
    pub fn grant(
        self,
        store: Arc<MediaStreamGrantStore>,
        device: CastDeviceInfo,
        title: &str,
    ) -> CoreResult<(CastLease, String, String)> {
        let lower = self
            .source
            .split('?')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        let content = match Path::new(&lower).extension().and_then(|x| x.to_str()) {
            Some("flac") => "audio/flac",
            Some("mp3") => "audio/mpeg",
            Some("wav" | "wave") => "audio/wav",
            Some("ogg" | "oga") => "audio/ogg",
            Some("m4a" | "mp4" | "alac") => "audio/mp4",
            Some("aac") => "audio/aac",
            Some("aiff" | "aif") => "audio/aiff",
            Some("opus") => "audio/opus",
            Some("ape") => "audio/x-ape",
            Some("wv") => "audio/x-wavpack",
            _ => "application/octet-stream",
        }
        .to_owned();
        let target = if let Some(live) = self.controlled {
            let file = if self.remote {
                None
            } else {
                Some(PathBuf::from(&self.source))
            };
            twilight_bridge::remote::MediaGrantTarget::CastReader {
                reader: Arc::new(guarded::Reader::new(live, file)?),
            }
        } else if self.remote {
            twilight_bridge::remote::MediaGrantTarget::RemoteUrl { url: self.source }
        } else {
            twilight_bridge::remote::MediaGrantTarget::File {
                path: self.source.into(),
            }
        };
        let token = store.issue_cast_lease(target, content.clone(), title.to_owned())?;
        Ok((
            CastLease {
                device,
                stop_acknowledged: false,
                ready: false,
                store,
                token: token.clone(),
                files: self.files,
            },
            token,
            content,
        ))
    }
}
impl CastLease {
    pub fn release(&mut self) -> CoreResult<()> {
        self.store.revoke_media_token(&self.token);
        if let Some(dir) = &self.files {
            std::fs::remove_dir_all(dir.path())?;
            self.files.take();
        }
        Ok(())
    }
}
impl Drop for CastLease {
    fn drop(&mut self) {
        self.store.revoke_media_token(&self.token);
    }
}

#[cfg(test)]
#[path = "cast_source_identity_test.rs"]
mod source_tests;
