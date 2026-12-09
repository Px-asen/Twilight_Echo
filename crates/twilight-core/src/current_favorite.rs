//! Favorite for a queue occurrence. Remote hearts belong to the provider, not the local
//! "favorite track" table. Foreground and companion windows share reads and serialize writes.
use super::TwilightRuntime;
use crate::{CoreError, CoreResult};
use parking_lot::Mutex;
use serde::Serialize;
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::sync::{Mutex as AsyncMutex, watch};
use twilight_db::queue::QueueEntryView;

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CurrentFavorite {
    pub occurrence: Option<String>,
    pub available: bool,
    pub liked: bool,
    pub loading: bool,
}
#[derive(Clone, Debug)]
enum Who {
    Local,
    Provider { provider: String, id: Option<Value> },
}
fn who(entry: &QueueEntryView) -> Who {
    let raw = entry
        .snapshot_json
        .as_deref()
        .and_then(|s| serde_json::from_str::<Value>(s).ok())
        .unwrap_or(Value::Null);
    let id = &entry.track_id;
    let path = id.starts_with(['\\', '/'])
        || (id.as_bytes().get(1) == Some(&b':')
            && id
                .as_bytes()
                .get(2)
                .is_some_and(|v| matches!(v, b'/' | b'\\')));
    let source = raw["source"]
        .as_str()
        .filter(|v| !v.trim().is_empty())
        .or_else(|| {
            entry
                .track
                .as_ref()
                .map(|r| r.source.as_str())
                .filter(|s| !s.trim().is_empty())
        })
        .or_else(|| (!path).then(|| id.split_once(':').map(|s| s.0)).flatten())
        .unwrap_or("")
        .trim()
        .to_lowercase();
    if source.is_empty() || source == "local" {
        return Who::Local;
    }
    let suffix = id
        .strip_prefix(&format!("{source}:"))
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let key = if source == "ncm" {
        raw["ncmSongId"]
            .as_u64()
            .or_else(|| suffix?.parse().ok())
            .filter(|n| *n > 0)
            .map(Value::from)
    } else {
        suffix.map(Value::from)
    };
    Who::Provider {
        provider: source,
        id: key,
    }
}
struct Inner {
    value: CurrentFavorite,
    epoch: u64,
    generation: u64,
    who: Who,
    plugin: Option<String>,
    local_stamp: Option<twilight_db::music_search::FavoriteStamp>,
}
pub(super) struct Owner {
    inner: Mutex<Inner>,
    changed: watch::Sender<u64>,
    writes: AsyncMutex<()>,
}
impl Default for Owner {
    fn default() -> Self {
        Self {
            inner: Mutex::new(Inner {
                value: Default::default(),
                epoch: 0,
                generation: 0,
                who: Who::Local,
                plugin: None,
                local_stamp: None,
            }),
            changed: watch::channel(0).0,
            writes: AsyncMutex::new(()),
        }
    }
}
impl Owner {
    fn update(&self, generation: u64, op: impl FnOnce(&mut Inner)) {
        let mut s = self.inner.lock();
        if s.generation == generation {
            op(&mut s);
            self.changed.send_modify(|v| *v = v.wrapping_add(1));
        }
    }
}
impl TwilightRuntime {
    pub fn observe_favorite(&self, entry: Option<&QueueEntryView>) -> CurrentFavorite {
        let owner = &self.current_favorite;
        let mut s = owner.inner.lock();
        let occurrence = entry.map(|e| &e.entry_id);
        let epoch = self.plugin_manager.provider_epoch();
        if s.value.occurrence.as_ref() != occurrence || epoch != s.epoch {
            s.generation = s.generation.wrapping_add(1);
            s.epoch = epoch;
            s.plugin = None;
            s.local_stamp = None;
            s.value = CurrentFavorite {
                occurrence: occurrence.cloned(),
                ..Default::default()
            };
            s.who = entry.map_or(Who::Local, who);
            if let Who::Provider {
                provider,
                id: Some(id),
            } = &s.who
            {
                let (provider, id, generation) = (provider.clone(), id.clone(), s.generation);
                s.value.loading = true;
                let weak = self.weak.clone();
                self.network_input_provider.io_runtime.spawn(async move {
                    let Some(rt) = weak.upgrade() else { return };
                    let p = rt
                        .plugin_manager
                        .list_providers_in_registration_order()
                        .await
                        .into_iter()
                        .find(|p| p.id == provider);
                    let Some(p) = p else {
                        rt.current_favorite
                            .update(generation, |s| s.value.loading = false);
                        return;
                    };
                    let available = p.supported_methods.iter().any(|m| m == "likeTrack");
                    let read = p.supported_methods.iter().any(|m| m == "isTrackLiked");
                    rt.current_favorite.update(generation, |s| {
                        s.plugin = Some(p.plugin_id.clone());
                        s.value.available = available;
                    });
                    let liked = if read {
                        rt.plugin_manager
                            .invoke_provider(&p.plugin_id, &provider, "isTrackLiked", &[id], None)
                            .await
                            .ok()
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false)
                    } else {
                        false
                    };
                    rt.current_favorite.update(generation, |s| {
                        s.value.liked = liked;
                        s.value.loading = false;
                    });
                });
            }
            owner.changed.send_modify(|v| *v = v.wrapping_add(1));
        }
        if let Some(e) = entry
            && matches!(s.who, Who::Local)
        {
            s.value.available = true;
            // Only rebuild logical favorite membership when its inputs change; the player
            // and companion windows observe this path on every frame.
            match twilight_db::music_search::favorite_stamp(self.app.db(), s.local_stamp.as_ref()) {
                Ok(stamp) if s.local_stamp.as_ref() == Some(&stamp) => {}
                Ok(stamp) => match self.app.playback().entry_favorite(e) {
                    Ok(liked) => {
                        s.value.liked = liked;
                        s.local_stamp = Some(stamp);
                    }
                    Err(_) => {
                        s.value.liked = false;
                        s.local_stamp = None;
                    }
                },
                Err(_) => {
                    s.value.liked = false;
                    s.local_stamp = None;
                }
            }
        }
        s.value.clone()
    }
    pub fn submit_playing_favorite(
        &self,
        occurrence: String,
        finished: impl FnOnce(CoreResult<bool>) + Send + 'static,
    ) {
        let weak = self.weak.clone();
        self.network_input_provider.io_runtime.spawn(async move {
            if let Some(rt) = weak.upgrade() {
                finished(rt.toggle_playing_favorite(occurrence).await);
            }
        });
    }
    /// Once a provider write has started it finishes even if a window closes. It can
    /// only update the observed heart for the occurrence that initiated the write.
    pub async fn toggle_playing_favorite(self: &Arc<Self>, expected: String) -> CoreResult<bool> {
        let _serial = self.current_favorite.writes.lock().await;
        let mut changed = self.current_favorite.changed.subscribe();
        let locale = self.app.resolved_locale();
        let current = || {
            self.app
                .playback()
                .snapshot()
                .window
                .and_then(|w| w.current)
                .filter(|e| e.entry_id == expected)
                .ok_or_else(|| {
                    CoreError::Conflict(
                        crate::i18n::pick(locale, "播放条目已变化", "Playing item changed")
                            .into(),
                    )
                })
        };
        self.observe_favorite(Some(&current()?));
        let (generation, who, plugin, liked) = loop {
            current()?;
            let ready = {
                let s = self.current_favorite.inner.lock();
                if s.value.occurrence.as_deref() != Some(&expected) {
                    return Err(CoreError::Conflict(
                        crate::i18n::pick(locale, "播放条目已变化", "Playing item changed")
                            .into(),
                    ));
                }
                if s.value.loading {
                    None
                } else {
                    if !s.value.available {
                        return Err(CoreError::Conflict(
                            crate::i18n::pick(
                                locale,
                                "当前音源不支持收藏",
                                "Current audio source does not support favorites",
                            )
                            .into(),
                        ));
                    }
                    Some((
                        s.generation,
                        s.who.clone(),
                        s.plugin.clone(),
                        !s.value.liked,
                    ))
                }
            };
            if let Some(v) = ready {
                break v;
            }
            changed
                .changed()
                .await
                .map_err(|_| {
                    CoreError::Conflict(
                        crate::i18n::pick(locale, "播放器已关闭", "Player is closed").into(),
                    )
                })?;
        };
        current()?;
        self.current_favorite
            .update(generation, |s| s.value.loading = true);
        let result = match who {
            Who::Local => self.app.playback().toggle_entry_favorite(&expected),
            Who::Provider {
                provider,
                id: Some(id),
            } if plugin.is_some() => self
                .plugin_manager
                .invoke_provider(
                    plugin.as_deref().unwrap(),
                    &provider,
                    "likeTrack",
                    &[id, json!(liked)],
                    None,
                )
                .await
                .map(|_| liked)
                .map_err(CoreError::from),
            _ => Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "当前音源不支持收藏",
                    "Current audio source does not support favorites",
                )
                .into(),
            )),
        };
        self.current_favorite.update(generation, |s| {
            s.value.loading = false;
            if let Ok(liked) = result {
                s.value.liked = liked;
            } else {
                s.epoch = u64::MAX;
            }
        });
        result
    }
}
