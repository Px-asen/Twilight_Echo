//! Search deletion captures the clicked rows before opening the confirmation.
//! Local files are excluded from the index; online tracks are unliked at their provider.
use super::*;
use std::{collections::HashSet, sync::atomic::AtomicBool};
use twilight_core::{
    SongSearchPage,
    twilight_db::{browse_actions, library_removal as files},
};
use twilight_ui::overlays::{GlobalNoticeRequest, ToastKind};

#[derive(Debug, Clone, Default)]
pub struct Outcome {
    removed: Vec<String>,
    errors: Vec<String>,
    requested: usize,
    local_changed: bool,
}
struct Selection {
    local: Vec<(String, String)>, // displayed row key, database track ID
    files: Result<Vec<files::FileSelection>, String>,
    online: Vec<(String, String, serde_json::Value)>, // row key, provider ID, immutable track snapshot
}
impl Selection {
    fn capture(
        rt: &TwilightRuntime,
        page: &SongSearchPage,
        keys: Vec<String>,
    ) -> Result<Self, String> {
        let mut records = Vec::new();
        let mut local = Vec::new();
        let mut online = Vec::new();
        for key in keys {
            let v = page.row(&key).ok_or("搜索结果已变化，请重新选择")?;
            if v.local {
                let id = v.track["id"].as_str().ok_or("本地曲目缺少 ID")?;
                records.push(page.local_records.get(id).ok_or("本地曲目已变化")?.clone());
                local.push((key, id.to_owned()));
            } else {
                online.push((key, v.source.clone(), v.track.clone()));
            }
        }
        Ok(Self {
            local,
            online,
            files: files::capture(rt.app().db(), &records).map_err(|e| e.to_string()),
        })
    }
}

async fn execute(rt: Arc<TwilightRuntime>, plan: Selection) -> Outcome {
    let count = plan.local.len() + plan.online.len();
    let mut result = Outcome {
        requested: count,
        ..Default::default()
    };
    // Accepted edits belong to the captured selection; navigation no longer owns the job.
    let providers = rt.plugin_manager().list_registered_providers().await;
    let mut generations = std::collections::HashMap::new();
    for reg in providers.iter().filter(|p| {
        plan.online
            .iter()
            .any(|(_, src, t)| *src == p.id || p.id == "ncm" && !t["ncmSongId"].is_null())
    }) {
        if let Some(g) = rt
            .plugin_manager()
            .account_generation(&reg.plugin_id, &reg.id)
            .await
        {
            generations.insert(reg.id.clone(), g);
        }
    }
    if !plan.local.is_empty() {
        let db = rt.app().db().clone();
        let local = tokio::task::spawn_blocking(
            move || -> Result<Vec<(String, Result<(), String>)>, String> {
                let captured = plan.files?;
                let results = files::exclude_batch(&db, &captured).map_err(|e| e.to_string())?;
                let mut per_id = std::collections::HashMap::new();
                for (file, r) in captured.iter().zip(results) {
                    for id in file.track_ids() {
                        per_id.insert(id.to_owned(), r.clone().map(|_| ()));
                    }
                }
                Ok(plan
                    .local
                    .into_iter()
                    .map(|(key, id)| {
                        (
                            key,
                            per_id
                                .remove(&id)
                                .unwrap_or_else(|| Err("本地曲目已变化".into())),
                        )
                    })
                    .collect())
            },
        )
        .await
        .map_err(|e| e.to_string())
        .and_then(|r| r);
        match local {
            Ok(rows) => {
                for (key, status) in rows {
                    match status {
                        Ok(()) => {
                            result.local_changed = true;
                            result.removed.push(key);
                        }
                        Err(e) => result.errors.push(e),
                    }
                }
            }
            Err(e) => result
                .errors
                .extend((0..count - plan.online.len()).map(|_| e.clone())),
        }
        if result.local_changed {
            if let Err(e) = rt.app().scan_service().sync_exclusions() {
                tracing::warn!("同步目录监控失败：{e}");
            }
        }
    }
    for (key, source, track) in plan.online {
        let one = async {
            let supports = |id: &str| {
                providers
                    .iter()
                    .find(|p| p.id == id && p.supported_methods.iter().any(|m| m == "likeTrack"))
            };
            let ncm = track.get("ncmSongId").filter(|id| !id.is_null());
            let reg = supports(&source)
                .or_else(|| ncm.and_then(|_| supports("ncm")))
                .ok_or_else(|| format!("音源 {source} 不支持取消收藏"))?;
            let raw = track["id"].as_str().ok_or("曲目缺少 ID")?;
            let id = if reg.id == "ncm" { ncm.cloned() } else { None }.unwrap_or_else(|| {
                serde_json::Value::from(raw.strip_prefix(&format!("{}:", reg.id)).unwrap_or(raw))
            });
            let value = rt
                .plugin_manager()
                .invoke_account_provider(
                    &reg.plugin_id,
                    &reg.id,
                    *generations.get(&reg.id).ok_or("音源或账号已变化")?,
                    "likeTrack",
                    &[id, false.into()],
                )
                .await
                .map_err(|e| e.to_string())?;
            if value == serde_json::Value::Bool(false) {
                return Err("音源未确认取消收藏".into());
            }
            // The provider acknowledged the write. Finish the matching snapshot even if the user navigates away.
            let db = rt.app().db().clone();
            tokio::task::spawn_blocking(move || {
                browse_actions::set_favorites(
                    &db,
                    std::iter::once(Ok(track)),
                    false,
                    &AtomicBool::new(false),
                )
            })
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())
        }
        .await;
        match one {
            Ok(()) => result.removed.push(key),
            Err(e) => result.errors.push(e),
        }
    }
    result
}

// Provider catalog searches may still return a track after it was unliked. Keep the
// current result and its playback candidates in agreement without hiding future searches.
pub(super) fn hide_removed(page: &mut crate::search_page::Page, keys: &[String]) {
    let hidden: HashSet<_> = keys.iter().collect();
    page.rows.retain(|r| !hidden.contains(&r.id));
    page.metadata_links.retain(|k, _| !hidden.contains(k));
    if let Some(songs) = &mut page.songs {
        let songs = Arc::make_mut(songs);
        let keep = |track: &serde_json::Value| {
            !SongSearchPage::row_key(track).is_ok_and(|k| hidden.contains(&k))
        };
        songs.items.retain(|v| keep(&v.track));
        songs.logical_items.retain_mut(|g| {
            g.variants.retain(|v| keep(&v.track));
            !g.variants.is_empty() && (g.preference_unavailable || keep(&g.preferred_track))
        });
    }
}

impl TwilightDesktopApp {
    pub(super) fn confirm_search_removal(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let Some(page) = self.search_song_page.as_ref() else {
            return;
        };
        let keys = {
            let Ok(s) = self.shared.lock() else { return };
            let m = &s.streaming;
            if s.active_page_id != "search" || m.search_loading || m.search_status.busy {
                return;
            }
            if m.search_status.context_menu_row.is_some() {
                m.search_status.context_menu_track_ids.clone()
            } else {
                m.search_tracks
                    .iter()
                    .filter(|r| m.selected_track_ids.contains(&r.id))
                    .map(|r| r.id.clone())
                    .collect()
            }
        };
        if keys.is_empty() {
            return;
        }
        let plan = match Selection::capture(&rt, page, keys) {
            Ok(p) => p,
            Err(e) => {
                self.report_error(e, cx);
                return;
            }
        };
        let (l, r) = (plan.local.len(), plan.online.len());
        let n = l + r;
        let en = twilight_ui::ActiveLocaleState::current(cx).is_en();
        let mut effects = Vec::new();
        if l > 0 {
            effects.push(if en {
                format!("{l} will be removed from the local library")
            } else {
                format!("{l} 首将从本地曲库移除")
            });
        }
        if r > 0 {
            effects.push(if en {
                format!("{r} will be removed from favorites")
            } else {
                format!("{r} 首将取消收藏")
            });
        }
        let consequence = if en {
            format!("{}. This cannot be undone.", effects.join("; "))
        } else {
            format!("{}。此操作不可撤销。", effects.join("，"))
        };
        let question = if en {
            format!("Delete {n} selected tracks?")
        } else {
            format!("确定删除所选 {n} 首歌曲？")
        };
        self.cancel_search_work();
        let request = self.search_request;
        if let Ok(mut s) = self.shared.lock() {
            s.streaming.search_status.busy = true;
        }
        let answer = w.prompt(
            gpui::PromptLevel::Warning,
            &question,
            Some(&consequence),
            &[
                gpui::PromptButton::Cancel(if en { "Cancel" } else { "取消" }.into()),
                gpui::PromptButton::Ok(if en { "Delete" } else { "删除" }.into()),
            ],
            cx,
        );
        cx.spawn(async move |weak, cx| {
            let yes = answer.await == Ok(1);
            let _ = weak.update(cx, |v, cx| {
                if v.search_request != request {
                    return;
                }
                if !yes || !v.shared.lock().is_ok_and(|s| s.active_page_id == "search") {
                    if let Ok(mut s) = v.shared.lock() {
                        s.streaming.search_status.busy = false;
                    }
                    cx.notify();
                    return;
                }
                let queue = v.event_queue.clone();
                gpui_tokio::Tokio::spawn(cx, async move {
                    let result = execute(rt, plan).await;
                    push_event(&queue, AppEvent::SearchRemovalFinished(request, result));
                })
                .detach();
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn finish_search_removal(
        &mut self,
        request: u64,
        out: Outcome,
        cx: &mut Context<Self>,
    ) {
        if !out.removed.is_empty() {
            self.refresh_library(cx);
        }
        let current = self.search_request == request;
        if current && let Ok(mut s) = self.shared.lock() {
            s.streaming.search_status.busy = false;
            s.streaming.selected_track_ids.clear();
            s.streaming.search_status.selection_anchor = None;
        }
        let en = twilight_ui::ActiveLocaleState::current(cx).is_en();
        let removed = out.removed.len();
        let failures = out.errors.len();
        let (kind, message) = if failures == 0 {
            (
                ToastKind::Success,
                if en {
                    format!("Deleted {removed} tracks")
                } else {
                    format!("已删除 {removed} 首歌曲")
                },
            )
        } else {
            let why = out
                .errors
                .iter()
                .take(3)
                .cloned()
                .collect::<Vec<_>>()
                .join("；");
            (
                ToastKind::Error,
                if en {
                    format!(
                        "Deleted {removed}/{}; {failures} failed: {why}",
                        out.requested
                    )
                } else {
                    format!(
                        "已删除 {removed}/{} 首；{failures} 首失败：{why}",
                        out.requested
                    )
                },
            )
        };
        if current && removed > 0 {
            if let Some(detail) = self.search_detail.clone() {
                self.open_search_collection(
                    &crate::search_page::collection_key(&detail.item),
                    detail.offset,
                    cx,
                );
            } else {
                self.start_search_page(false, cx);
                self.search_removal_hidden = Some((self.search_request, out.removed));
            }
        }
        self.push_center_notice(GlobalNoticeRequest::new(kind, message), cx);
        cx.notify();
    }
}
