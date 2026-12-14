//! A saved song can come solely from its provider snapshot. Keep menu authority on the
//! captured playlist occurrences rather than asking the local library for synthetic tracks.
use super::*;
#[path = "manual_picker.rs"]
mod picker;
#[path = "manual_track_actions.rs"]
mod track_actions;
use std::sync::Arc;
use twilight_core::twilight_db::{
    browse_actions::set_favorites,
    manual_members::{Edit, Members},
    music_search::favorite_states,
};
use twilight_ui::ContextMenuEntry as Entry;
#[derive(Default)]
pub(super) struct MenuState {
    held: Option<Arc<Captured>>,
    pub(super) running: bool,
    creating: Option<Arc<Captured>>,
    moving: Option<Arc<Captured>>,
}
struct Captured {
    members: Arc<Members>,
    favorite: bool,
    targets: Vec<(String, String)>,
    aggregates: Vec<(String, String)>,
    lease: u64,
}
fn entries(c: &Captured, local: Option<&crate::library_context::TrackContext>, locale: twilight_ui::UiLocale) -> Vec<Entry> {
    use twilight_ui::l;
    let n = c.members.tracks.len();
    let suf = if n > 1 {
        format!(" ({n})")
    } else {
        String::new()
    };
    let command =
        |id: &str, label: &str| Entry::action(format!("manual:{id}"), format!("{label}{suf}"));
    let mut out = vec![command("append", l(locale, "添加到播放队列", "Add to Queue"))];
    if n == 1 {
        out.push(command("next", l(locale, "下一首播放", "Play Next")));
        if local.is_none() {
            out.push(command("movie", l(locale, "播放 MV", "Play Music Video")).disabled(matches!(
                c.members.tracks[0].item.source.as_str(),
                "radio" | "podcast"
            )));
        }
    }
    out.push(command("copy", l(locale, "复制歌曲名-作者", "Copy Title and Artist")));
    if n == 1 && local.is_none() {
        out.push(command("artist", l(locale, "查看歌手", "View Artist")));
        out.push(command("album", l(locale, "查看专辑", "View Album")));
        out.push(command("info", l(locale, "歌曲信息", "Track Info")));
    }
    if let Some(local) = local {
        for e in local.entries_for(locale) {
            match &e {
                Entry::Action { id, .. }
                    if !matches!(
                        id.as_ref(),
                        "append"
                            | "next"
                            | "copy"
                            | "favorite"
                            | "source-picker"
                            | "playlist-create"
                            | "playlist-remove"
                    ) && !id.starts_with("playlist:") =>
                {
                    out.push(e)
                }
                Entry::Submenu { id, .. } if id.as_ref() != "playlists" => out.push(e),
                _ => {}
            }
        }
    }
    out.push(command(
        "favorite",
        if c.favorite {
            l(locale, "移出应用收藏", "Remove from Favorites")
        } else {
            l(locale, "加入应用收藏", "Add to Favorites")
        },
    ));
    if n == 1 {
        out.push(command("source", l(locale, "选择播放来源", "Choose Playback Source")));
        if c.members.tracks[0].item.source == "local" {
            out.push(command("metadata-rematch", l(locale, "重新匹配流媒体元数据", "Rematch Streaming Metadata")));
            if c.members
                .snapshots()
                .is_ok_and(|v| v[0]["metadataMatch"].is_object())
            {
                out.push(command("metadata-clear", l(locale, "取消流媒体匹配", "Remove Streaming Match")));
            }
        } else {
            out.push(command("rematch", l(locale, "重新匹配音源", "Rematch Source")));
        }
    }
    for (key, title) in [("add", l(locale, "加入到歌单", "Add to Playlist"))] {
        let mut items = vec![Entry::action("manual:create", l(locale, "创建新歌单", "New Playlist…"))];
        for (id, name) in &c.targets {
            items.push(Entry::action(format!("manual:{key}:{id}"), name.clone()));
        }
        if !items.is_empty() {
            out.push(Entry::Submenu {
                id: format!("manual:targets:{key}").into(),
                label: format!("{title}{suf}").into(),
                entries: items,
            });
        }
    }
    let mut aggregate = vec![Entry::action("manual:aggregate-create", l(locale, "新建聚合歌单…", "New Combined Playlist…"))];
    aggregate.extend(
        c.aggregates
            .iter()
            .map(|(id, name)| Entry::action(format!("manual:aggregate:{id}"), name.clone())),
    );
    if c.aggregates.is_empty() {
        aggregate.push(Entry::action("manual:aggregate-empty", l(locale, "暂无聚合歌单", "No combined playlists")).disabled(true));
    }
    out.push(Entry::Submenu {
        id: "manual:targets:aggregate".into(),
        label: format!("{}{suf}", l(locale, "添加到聚合歌单", "Add to Combined Playlist")).into(),
        entries: aggregate,
    });
    out.push(command("remove", l(locale, "从当前歌单移除", "Remove from This Playlist")));
    out.push(Entry::action("manual:appearance", l(locale, "定制此区域外观", "Customize Appearance")));
    out
}
impl TwilightDesktopApp {
    pub(super) fn handle_manual_member_action(
        &mut self,
        a: &LocalPagesAction,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.local_pages.read(cx).manual_member_tools_enabled {
            self.local_pages.update(cx, |p, cx| {
                p.manual_member_tools_enabled = true;
                cx.notify();
            });
        }
        let cmd = match a {
            LocalPagesAction::ContextCommand(k) if k.starts_with("manual:") => {
                Some(k.trim_start_matches("manual:").to_owned())
            }
            _ => None,
        };
        if matches!(a, LocalPagesAction::DismissContext) {
            self.manual_members.held = None;
            return false;
        }
        let Some(view) = self
            .playlist_view
            .clone()
            .filter(|v| v.playlist.kind == "manual")
        else {
            return false;
        };
        if let LocalPagesAction::SetManualView(change) = a {
            let mut state = self.local_pages.read(cx).model.manual_view.clone();
            if *change == twilight_pages::local_pages::AlbumViewChange::Reset {
                state = twilight_core::twilight_db::album_view::AlbumViewState::playlist_default();
            } else if let Err(error) = change.clone().apply(&mut state) {
                self.report_error(error, cx);
                return true;
            }
            if let Some(rt) = self.runtime.as_ref()
                && let Err(error) = state.save_playlist(rt.app().db(), &view.playlist.name)
            {
                self.report_error(error.to_string(), cx);
                return true;
            }
            self.local_pages.update(cx, |p, cx| {
                p.model.manual_view = state;
                p.selection.clear();
                cx.notify();
            });
            self.refresh_library_view(cx);
            return true;
        }
        if let LocalPagesAction::ReorderManualDrag {
            generation,
            source,
            target,
            ranges,
        } = a
        {
            if *generation != self.local_pages.read(cx).model.content_revision || source == target {
                return true;
            }
            let Some(rt) = self.runtime.clone() else {
                return true;
            };
            let intent =
                twilight_core::twilight_db::playlist_lifecycle::PlaylistOrderIntent::capture_drag(
                    rt.app().db(),
                    &view,
                    *source,
                    ranges,
                    *target,
                );
            match intent.and_then(|intent| {
                twilight_core::twilight_db::playlist_lifecycle::reorder_playlist(
                    rt.app().db(),
                    &intent,
                    None,
                )
            }) {
                Ok(_) => {
                    self.local_pages.update(cx, |p, cx| {
                        p.selection.clear();
                        p.model.maintenance.playlist_action_notice = Some("已更新歌单顺序".into());
                        cx.notify();
                    });
                    self.refresh_library_view(cx);
                }
                Err(e) => self.report_error(e.to_string(), cx),
            }
            return true;
        }
        {
            let p = self.local_pages.read(cx);
            if p.model.route != LocalPageRoute::SongList
                || p.model.detail_section != LibraryDetailSection::PlaylistDetail
            {
                return false;
            }
        }
        if let Some(spec) = cmd.as_ref().and_then(|s| s.strip_prefix("sort:")) {
            if let Some((key, order)) = spec.split_once(':') {
                let mut state = self.local_pages.read(cx).model.manual_view.clone();
                if let Ok(key) = serde_json::from_value(serde_json::json!(key)) {
                    state.sort_key = key;
                }
                state.sort_direction = if order == "desc" {
                    twilight_core::twilight_db::library::SortDirection::Desc
                } else {
                    Default::default()
                };
                if let Some(rt) = self.runtime.as_ref() {
                    let _ = state.save_playlist(rt.app().db(), &view.playlist.name);
                }
                self.local_pages
                    .update(cx, |p, _| p.model.manual_view = state);
            }
            self.local_pages.update(cx, |p, cx| {
                p.model.sort_label = format!("manual:{spec}");
                p.selection.clear();
                cx.notify();
            });
            self.refresh_library_view(cx);
            return true;
        }
        if cmd.as_deref() == Some("batch:cancel") {
            self.local_pages.update(cx, |p, cx| {
                p.selection.clear();
                cx.notify();
            });
            return true;
        }
        let Some(rt) = self.runtime.clone() else {
            return false;
        };
        if let Some(cmd) = &cmd
            && !cmd.starts_with("batch:")
        {
            if let Some(states) = self.manual_members.held.clone() {
                self.dismiss_track_context(cx);
                self.manual_run(cmd.clone(), states, cx);
            }
            return true;
        }
        let (index, clicked, anchor, after, ranges, lease) = {
            let page = self.local_pages.read(cx);
            let ranges = page.selection.selected_ranges.clone();
            let lease = page.selection.lease_id;
            match a {
                LocalPagesAction::CatalogRow { id, index, gesture }
                    if matches!(
                        gesture,
                        twilight_pages::local_pages::catalog_table::Gesture::Info
                            | twilight_pages::local_pages::catalog_table::Gesture::Artist
                            | twilight_pages::local_pages::catalog_table::Gesture::Album
                    ) =>
                {
                    use twilight_pages::local_pages::catalog_table::Gesture;
                    (
                        *index,
                        Some(id.clone()),
                        (0., 0.),
                        Some(
                            match gesture {
                                Gesture::Info => "info",
                                Gesture::Artist => "artist",
                                _ => "album",
                            }
                            .into(),
                        ),
                        vec![],
                        lease,
                    )
                }
                LocalPagesAction::OpenTrackContext {
                    track_id,
                    row_index: Some(i),
                    x,
                    y,
                } => (*i, Some(track_id.clone()), (*x, *y), None, ranges, lease),
                LocalPagesAction::ContextCommand(_) if cmd.is_some() => {
                    let Some((i, _)) = ranges.first() else {
                        return true;
                    };
                    (
                        *i,
                        None,
                        (180., 180.),
                        cmd.as_ref()
                            .and_then(|s| s.strip_prefix("batch:"))
                            .map(str::to_owned),
                        ranges,
                        lease,
                    )
                }
                _ => return false,
            }
        };
        self.dismiss_track_context(cx);
        let request = self.track_context_request;
        let id = view.playlist.id.clone();
        let task = gpui_tokio::Tokio::spawn(cx, async move {
            tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
                let db = rt.app().db();
                let m = Members::capture(db, &view, index, &ranges)?;
                let actual = &m.tracks[m.clicked].item.track_id;
                anyhow::ensure!(
                    clicked.as_ref().is_none_or(|v| v == actual),
                    "歌单条目已变化，请重新选择"
                );
                let local = if m.tracks.iter().all(|r| r.track.is_some()) {
                    Some(crate::library_context::TrackContext::capture_playlist(
                        rt.app(),
                        &view,
                        index,
                        actual,
                        &ranges,
                    )?)
                } else {
                    None
                };
                let fav = favorite_states(db, &m.snapshots()?)?.iter().all(|v| *v);
                let targets = m
                    .destinations(db)?
                    .into_iter()
                    .map(|p| (p.id, p.name))
                    .collect();
                let mut aggregates = twilight_core::twilight_db::personal::list_playlists(db)?
                    .into_iter()
                    .filter(|p| p.kind == "aggregate")
                    .map(|p| (p.id, p.name))
                    .collect::<Vec<_>>();
                let order = twilight_core::twilight_db::playlist_order::ordered_ids(db)?;
                aggregates.sort_by_key(|(id, _)| {
                    order.iter().position(|k| k == id).unwrap_or(usize::MAX)
                });
                Ok((
                    Arc::new(Captured {
                        members: Arc::new(m),
                        favorite: fav,
                        targets,
                        aggregates,
                        lease,
                    }),
                    local,
                ))
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|x| x.map_err(|e| e.to_string()))
        });
        cx.spawn(async move |weak, cx| {
            let res = task.await.map_err(|e| e.to_string()).and_then(|r| r);
            let _ = weak.update(cx, |s, cx| {
                if request != s.track_context_request
                    || s.playlist_view.as_ref().is_none_or(|v| v.playlist.id != id)
                {
                    return;
                }
                match res {
                    Ok((c, local)) => {
                        let menu = entries(&c, local.as_ref(), twilight_ui::ActiveLocaleState::current(cx));
                        s.track_context = local.map(Arc::new);
                        s.manual_members.held = Some(c.clone());
                        if let Some(op) = after
                            && op != "menu"
                        {
                            s.manual_run(op, c, cx);
                        } else {
                            s.local_pages.update(cx, |p, cx| {
                                p.context_menu =
                                    Some((gpui::point(px(anchor.0), px(anchor.1)), menu));
                                cx.notify();
                            });
                        }
                    }
                    Err(e) => s.report_error(e, cx),
                }
            });
        })
        .detach();
        true
    }
    fn manual_run(&mut self, cmd: String, c: Arc<Captured>, cx: &mut Context<Self>) {
        if self.manual_track_command(&cmd, &c, cx) {
            return;
        }
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        if self.manual_members.running {
            return;
        }
        if cmd == "move-dialog" {
            let choices = c
                .targets
                .iter()
                .filter(|(id, _)| id != &c.members.playlist_id)
                .cloned()
                .collect::<Vec<_>>();
            if choices.is_empty() {
                self.report_error("请先创建目标歌单".into(), cx);
                return;
            }
            self.manual_members.moving = Some(c);
            self.dialogs_host.update(cx, |host, cx| {
                host.model.playlist_dialog_mode = PlaylistDialogMode::Move;
                host.model.playlist_move_target = choices[0].0.clone();
                host.model.playlist_move_choices = choices;
                host.model.playlist_dialog_error.clear();
                host.model.playlist_save_pending = false;
                host.model.active_dialog = Some(DialogKind::PlaylistAction);
                cx.notify();
            });
            return;
        }
        if cmd == "create" || cmd == "aggregate-create" {
            let count = c.members.tracks.len();
            self.manual_members.creating = Some(c);
            self.playlist_create_tracks.clear();
            self.playlist_edit_target = None;
            self.dialogs_host.update(cx, |host, cx| {
                host.model.playlist_dialog_mode = if cmd == "create" {
                    PlaylistDialogMode::CreateAlbum
                } else {
                    PlaylistDialogMode::CreateAggregateMembers
                };
                host.model.playlist_member_count = count;
                host.model.playlist_name_input.clear();
                host.model.playlist_dialog_error.clear();
                host.model.playlist_save_pending = false;
                host.model.active_dialog = Some(DialogKind::PlaylistAction);
                cx.notify();
            });
            return;
        }
        if cmd == "copy" {
            match c.members.snapshots() {
                Ok(rows) => {
                    let text = rows
                        .iter()
                        .map(|v| {
                            [
                                v["title"].as_str().unwrap_or(""),
                                v["artist"].as_str().unwrap_or(""),
                            ]
                            .into_iter()
                            .filter(|s| !s.is_empty())
                            .collect::<Vec<_>>()
                            .join(" - ")
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                }
                Err(e) => self.report_error(e.to_string(), cx),
            }
            return;
        }
        if cmd == "source" {
            self.manual_choose_source(c, cx);
            return;
        }
        let id = c.members.playlist_id.clone();
        let lease = c.lease;
        let playing = matches!(cmd.as_str(), "next" | "append");
        let submit = cmd.clone();
        self.manual_members.running = true;
        let task = gpui_tokio::Tokio::spawn(cx, async move {
            let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
            if playing {
                return rt
                    .enqueue_saved_members(c.members.clone(), submit == "next", cancel)
                    .await
                    .map(|_| ())
                    .map_err(|e| e.to_string());
            }
            tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
                let db = rt.app().db();
                if submit == "favorite" {
                    set_favorites(
                        db,
                        c.members.snapshots()?.into_iter().map(Ok),
                        !c.favorite,
                        &cancel,
                    )?;
                } else if let Some(target) = submit.strip_prefix("aggregate:") {
                    c.members.aggregate(db, Some(target), "", &cancel)?;
                } else {
                    let op = if submit == "remove" {
                        Edit::Remove
                    } else if let Some(id) = submit.strip_prefix("move:") {
                        Edit::Move(id.into())
                    } else if let Some(id) = submit.strip_prefix("add:") {
                        Edit::Add(id.into())
                    } else {
                        anyhow::bail!("未知歌单操作")
                    };
                    c.members.edit(db, op)?;
                }
                Ok(())
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|x| x.map_err(|e| e.to_string()))
        });
        cx.spawn(async move |weak, cx| {
            let out = task.await.map_err(|e| e.to_string()).and_then(|r| r);
            let _ = weak.update(cx, |s, cx| {
                s.manual_members.running = false;
                match out {
                    Ok(()) => {
                        s.refresh_playlist_shelf(cx);
                        if s.playlist_view
                            .as_ref()
                            .is_some_and(|v| v.playlist.id == id)
                        {
                            s.local_pages.update(cx, |p, cx| {
                                p.selection.clear_if_lease(lease);
                                cx.notify();
                            });
                            s.refresh_library_view(cx);
                        }
                        if playing && let Some(r) = s.runtime.clone() {
                            s.project_playback(&r, &r.app().playback().snapshot(), cx);
                        }
                    }
                    Err(e) => s.report_error(e, cx),
                }
            });
        })
        .detach()
    }
}
impl TwilightDesktopApp {
    pub(super) fn dismiss_manual_create(&mut self) {
        self.manual_members.creating = None;
        self.manual_members.moving = None;
    }
    pub(super) fn manual_playlist_created(&mut self, cx: &mut Context<Self>) {
        if let Some(c) = self.manual_members.creating.take() {
            self.local_pages.update(cx, |p, cx| {
                p.selection.clear_if_lease(c.lease);
                cx.notify();
            });
        }
    }
    pub(super) fn confirm_manual_create(
        &mut self,
        kind: DialogKind,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.confirm_manual_move(kind, cx) {
            return true;
        }
        let Some(c) = self.manual_members.creating.clone() else {
            return false;
        };
        let dm = self.dialogs_host.read(cx).model.clone();
        if kind != DialogKind::PlaylistAction
            || dm.active_dialog != Some(kind)
            || !matches!(
                dm.playlist_dialog_mode,
                PlaylistDialogMode::CreateAlbum | PlaylistDialogMode::CreateAggregateMembers
            )
        {
            return false;
        }
        if dm.playlist_save_pending || dm.playlist_name_input.trim().is_empty() {
            return true;
        }
        let Some(rt) = self.runtime.clone() else {
            return true;
        };
        self.playlist_create_request += 1;
        let request = self.playlist_create_request;
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.playlist_create_cancel = Some(cancel.clone());
        let queue = self.event_queue.clone();
        self.dialogs_host.update(cx, |host, cx| {
            host.model.playlist_save_pending = true;
            host.model.playlist_dialog_error.clear();
            cx.notify();
        });
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = tokio::task::spawn_blocking(move || {
                if dm.playlist_dialog_mode == PlaylistDialogMode::CreateAggregateMembers {
                    c.members
                        .aggregate(rt.app().db(), None, &dm.playlist_name_input, &cancel)
                } else {
                    c.members
                        .create(rt.app().db(), &dm.playlist_name_input, Some(&cancel))
                }
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r.map(|(id, _)| id).map_err(|e| e.to_string()));
            push_event(&queue, AppEvent::PlaylistCreated(request, result));
        })
        .detach();
        true
    }
    fn confirm_manual_move(&mut self, kind: DialogKind, cx: &mut Context<Self>) -> bool {
        let Some(c) = self.manual_members.moving.clone() else {
            return false;
        };
        let dm = self.dialogs_host.read(cx).model.clone();
        if kind != DialogKind::PlaylistAction
            || dm.active_dialog != Some(kind)
            || dm.playlist_dialog_mode != PlaylistDialogMode::Move
        {
            return false;
        }
        if dm.playlist_save_pending || dm.playlist_move_target.is_empty() {
            return true;
        }
        let Some(rt) = self.runtime.clone() else {
            return true;
        };
        self.playlist_create_request += 1;
        let request = self.playlist_create_request;
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.playlist_create_cancel = Some(cancel.clone());
        self.dialogs_host.update(cx, |h, cx| {
            h.model.playlist_save_pending = true;
            h.model.playlist_dialog_error.clear();
            cx.notify();
        });
        let task = gpui_tokio::Tokio::spawn(cx, async move {
            tokio::task::spawn_blocking(move || {
                c.members.edit_cancellable(
                    rt.app().db(),
                    Edit::Move(dm.playlist_move_target),
                    Some(&cancel),
                )
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r.map_err(|e| e.to_string()))
        });
        cx.spawn(async move |weak, cx| {
            let result = task.await.map_err(|e| e.to_string()).and_then(|r| r);
            let _ = weak.update(cx, |s, cx| {
                if request != s.playlist_create_request {
                    return;
                }
                s.playlist_create_cancel = None;
                match result {
                    Ok(count) => {
                        let selected = s.manual_members.moving.take();
                        s.dialogs_host.update(cx, |h, cx| {
                            h.model.active_dialog = None;
                            h.model.playlist_save_pending = false;
                            cx.notify();
                        });
                        s.local_pages.update(cx, |p, cx| {
                            if let Some(c) = selected {
                                p.selection.clear_if_lease(c.lease);
                            }
                            p.model.maintenance.playlist_action_notice =
                                Some(format!("已移动 {count} 首歌曲"));
                            cx.notify();
                        });
                        s.refresh_playlist_shelf(cx);
                        s.refresh_library_view(cx);
                    }
                    Err(error) => s.dialogs_host.update(cx, |h, cx| {
                        h.model.playlist_save_pending = false;
                        h.model.playlist_dialog_error = error;
                        cx.notify();
                    }),
                }
            });
        })
        .detach();
        true
    }
    fn manual_choose_source(&mut self, c: Arc<Captured>, cx: &mut Context<Self>) {
        if c.members.tracks.len() != 1 {
            return;
        }
        let Some(service) = self.external_import.read(cx).service() else {
            return;
        };
        let row = &c.members.tracks[0];
        let source = if row.item.source == "local" {
            "本地音乐".into()
        } else {
            self.local_pages
                .read(cx)
                .aggregate_source_labels
                .get(&row.item.source)
                .cloned()
                .unwrap_or_else(|| row.item.source.clone())
        };
        let v = match c.members.snapshots() {
            Ok(mut x) => x.remove(0),
            Err(e) => {
                self.report_error(e.to_string(), cx);
                return;
            }
        };
        let picker = cx.new(|_| {
            picker::Picker::new(
                service,
                row.item.track_id.clone(),
                c.members.playlists_revision,
                v,
                source,
            )
        });
        let id = c.members.playlist_id.clone();
        cx.subscribe(&picker, move |s, _, ev, cx| {
            s.local_pages.update(cx, |p, cx| {
                p.manual_source_picker = None;
                cx.notify();
            });
            if let picker::ResultEvent::Changed(n) = ev {
                if *n > 0 {
                    s.refresh_library_view(cx);
                    s.refresh_playlist_shelf(cx);
                }
            }
        })
        .detach();
        self.local_pages.update(cx, |p, cx| {
            p.manual_source_picker = Some((id, picker.into()));
            cx.notify();
        });
    }
}
