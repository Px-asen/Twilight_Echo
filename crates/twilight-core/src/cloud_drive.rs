//! The personal NCM cloud. Authentication and media URLs remain inside the registered provider.
use super::{TwilightRuntime, ncm_quality_str, provider_audio};
use crate::{CoreError, CoreResult, PlaybackCoordinatorState};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use twilight_plugins::INTERNAL_NCM_PLUGIN_ID as PLUGIN;
#[path = "cloud_drive/transfers.rs"]
mod transfers;
pub use transfers::{Board, EXTENSIONS, SelectedFile, Snapshot, Task, safe_filename};
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudSong {
    pub cloud_song_id: Value,
    pub file_name: String,
    pub add_time: Option<i64>,
    pub track: Value,
}
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub items: Vec<CloudSong>,
    pub total: usize,
    pub next_offset: usize,
    pub has_more: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    stamp: u64,
    account: String,
}
#[derive(Clone, Debug)]
pub enum Access {
    Disabled,
    Guest,
    Ready(Session),
}
impl Session {
    pub async fn open(rt: &TwilightRuntime) -> CoreResult<Access> {
        let locale = rt.app.resolved_locale();
        if !rt
            .list_plugins()
            .await
            .into_iter()
            .any(|p| p.enabled && p.manifest.id == PLUGIN)
        {
            return Ok(Access::Disabled);
        }
        rt.plugin_manager.ensure_plugin_active(PLUGIN).await?;
        let Some(stamp) = rt.plugin_manager.account_generation(PLUGIN, "ncm").await else {
            return Ok(Access::Disabled);
        };
        let auth = rt
            .plugin_manager
            .invoke_provider(PLUGIN, "ncm", "checkLogin", &[], None)
            .await?;
        if auth["loggedIn"] != true {
            return Ok(Access::Guest);
        }
        let account = key(&auth["profile"]["userId"])
            .ok_or_else(|| {
                CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "网易云账号资料不完整，请重新登录",
                        "NetEase account profile is incomplete; please sign in again",
                    )
                    .into(),
                )
            })?;
        let s = Self { stamp, account };
        s.check(rt).await?;
        Ok(Access::Ready(s))
    }
    async fn check(&self, rt: &TwilightRuntime) -> CoreResult<()> {
        if rt.plugin_manager.account_generation(PLUGIN, "ncm").await != Some(self.stamp) {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    rt.app.resolved_locale(),
                    "网易云账号已变化，请重新打开云盘",
                    "NetEase account changed; please reopen Cloud Drive",
                )
                .into(),
            ));
        }
        Ok(())
    }
    async fn call(
        &self,
        rt: &TwilightRuntime,
        method: &str,
        args: &[Value],
        id: Option<&str>,
    ) -> CoreResult<Value> {
        self.check(rt).await?;
        let v = if method == "fetchCloudSongsPage" {
            rt.plugin_manager
                .invoke_provider(PLUGIN, "ncm", method, args, None)
                .await?
        } else {
            rt.plugin_manager
                .cloud_transfer_call(method, args, id)
                .await?
        };
        self.check(rt).await?;
        Ok(v)
    }
    pub async fn page(&self, rt: &TwilightRuntime, offset: usize) -> CoreResult<Page> {
        let raw = self
            .call(rt, "fetchCloudSongsPage", &[json!(offset), json!(50)], None)
            .await?;
        let page: Page = serde_json::from_value(raw)?;
        if page.has_more && page.next_offset <= offset {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    rt.app.resolved_locale(),
                    "云盘分页没有前进，请刷新",
                    "Cloud Drive pagination did not advance; please refresh",
                )
                .into(),
            ));
        }
        Ok(page)
    }
    /// Like the Electron cloud panel, play the *loaded* rows, including duplicate recording occurrences.
    pub async fn play(
        &self,
        rt: &Arc<TwilightRuntime>,
        songs: &[CloudSong],
        ordinal: usize,
        cancel: Arc<AtomicBool>,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let locale = rt.app.resolved_locale();
        self.check(rt).await?;
        let expected = rt.app.playback().snapshot();
        let quality = ncm_quality_str(rt.app.settings().snapshot().ncm_playback_quality);
        let items = songs
            .iter()
            .map(|s| provider_audio::queue_item_for(&s.track, "ncm", PLUGIN, quality, locale))
            .collect::<CoreResult<Vec<_>>>()?;
        let chosen = items
            .get(ordinal)
            .ok_or_else(|| {
                CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "所选曲目已不在云盘列表中",
                    "Selected track is no longer in the Cloud Drive list",
                ))
            })?;
        let host = rt
            .network_input_provider
            .provider_audio
            .get()
            .ok_or_else(|| {
                CoreError::Conflict(
                    crate::i18n::pick(locale, "音频服务未就绪", "Audio service is not ready")
                        .into(),
                )
            })?;
        tokio::select! {biased;_=super::music_search::cancellation(&cancel)=>return Err(CoreError::Conflict(crate::i18n::pick(locale, "播放已取消", "Playback cancelled").into())),r=host.prime(chosen)=>r?}
        self.check(rt).await?;
        let app = rt.app.clone();
        tokio::task::spawn_blocking(move || {
            app.playback()
                .play_prepared_collection(&expected, &cancel, |db| {
                    twilight_db::queue::create_browse_queue(
                        db,
                        items.len(),
                        ordinal,
                        twilight_db::queue::QueueOrder::Original,
                        r#"{"providerId":"ncm","collection":"cloud"}"#,
                        |i| {
                            if cancel.load(Ordering::Acquire) {
                                return Err(twilight_db::DbError::invalid_arg(crate::i18n::pick(
                                    locale,
                                    "播放已取消",
                                    "Playback cancelled",
                                )));
                            }
                            Ok(items[i].clone())
                        },
                    )
                })
        })
        .await
        .map_err(|e| CoreError::Conflict(e.to_string()))?
    }
}
fn key(v: &Value) -> Option<String> {
    v.as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| v.as_u64().map(|n| n.to_string()))
}
