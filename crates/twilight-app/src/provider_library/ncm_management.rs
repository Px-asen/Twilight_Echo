//! NetEase-owned and saved playlist editing. Keep confirmed remote writes, dialog
//! drafts and acknowledgement checkpoints separate from the current browsing scope.
use super::*;
use gpui::{
    AnyElement, ClickEvent, Context, InteractiveElement, IntoElement, MouseButton, Pixels, Point,
    PromptButton, PromptLevel, SharedString, Window, div, point, prelude::*, px, rgba,
};
use twilight_core::{
    BrowseSelection,
    ncm_playlists::{Account, Draft, EditKind, TrackProof},
};
use twilight_ui::{BohrInput, BohrPalette, ContextMenuEntry, ContextMenuOverlay};
#[derive(Clone)]
pub(super) enum Request {
    Create,
    Pick,
    Add(Value),
    Remove(Value),
    Delete(Value),
}
#[derive(Clone)]
enum Layer {
    None,
    Menu(Value, Point<Pixels>),
    Form(Request),
}
pub(super) struct Management {
    layer: Layer,
    picker: bool,
    focus: Vec<gpui::FocusHandle>,
    name: String,
    proof: TrackProof,
    account: Option<Account>,
    draft: Option<Draft>,
    generic_provider_id: Option<String>,
    generic_track_ids: Vec<Value>,
    error: String,
    busy: bool,
    write_key: String,
    cancel: Flag,
}
impl Default for Management {
    fn default() -> Self {
        Self {
            layer: Layer::None,
            picker: false,
            focus: vec![],
            name: String::new(),
            proof: TrackProof::default(),
            account: None,
            draft: None,
            generic_provider_id: None,
            generic_track_ids: Vec::new(),
            error: String::new(),
            busy: false,
            write_key: String::new(),
            cancel: flag(),
        }
    }
}
impl Management {
    pub(super) fn selected_count(&self) -> usize {
        self.proof.count().max(self.generic_track_ids.len())
    }
    pub(super) fn reset(&mut self) {
        self.cancel.store(true, Ordering::Release);
        *self = Self::default()
    }
    pub(super) fn observed(&self) -> Value {
        json!({"view":match &self.layer{Layer::None=>None,Layer::Menu(..)=>Some("menu"),Layer::Form(r)=>Some(match r{Request::Create=>"create",Request::Pick=>"pick",Request::Add(_)=>"add",Request::Remove(_)=>"remove",Request::Delete(_)=>"delete"})},"busy":self.busy,"name":self.name,"error":self.error,"count":self.proof.count(),"created":self.draft.as_ref().and_then(|d|d.created.as_ref().map(|v|v["id"].clone())),"acknowledged":self.draft.as_ref().map(|d|d.acknowledged)})
    }
}
impl Library {
    pub(super) fn ncm_batch(&mut self, remove: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.detail.as_ref() else {
            return;
        };
        let active_id = self
            .home
            .as_ref()
            .and_then(|h| h.active.as_ref())
            .map(|p| p.id.clone());
        let Some(lease) = d
            .scope
            .as_ref()
            .filter(|l| active_id.as_deref() == Some(l.scope.provider.as_str()))
        else {
            return;
        };
        let req = if remove {
            if !self.ncm_owned_detail() || !self.active_supports("removeTracksFromPlaylist") {
                return;
            }
            super::ncm_management::Request::Remove(d.card.clone())
        } else {
            if !self.active_supports("addTracksToPlaylist") {
                return;
            }
            super::ncm_management::Request::Pick
        };
        let Some(first) = d.selection.ranges().first().map(|r| r.start) else {
            return;
        };
        let mut selection = BrowseSelection {
            row: first,
            track_id: String::new(),
            ranges: d.selection.ranges().to_vec(),
            order: d.order.clone(),
        };
        let scope = lease.scope.clone();
        for (offset, page) in &d.pages {
            if let Some((i, id)) = page.iter().enumerate().find_map(|(i, v)| {
                let i = offset + i;
                d.selection
                    .contains(i)
                    .then(|| v["id"].as_str().map(|id| (i, id.to_owned())))
                    .flatten()
            }) {
                selection.row = i;
                selection.track_id = id;
                self.ncm_begin(req, Some((scope, selection)), w, cx);
                return;
            }
        }
        let cancel = self.query_cancel.clone();
        let f = cancel.clone();
        let rt = lease.rt.clone();
        let src = scope.clone();
        let order = selection.order.clone();
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            rt.provider_browse_window(&src, first, 1, &order, &cancel)
                .await
        });
        cx.spawn_in(w, async move |weak, cx| {
            let result = job.await;
            let _ = weak.update_in(cx, |s, w, cx| {
                if f.load(Ordering::Acquire) {
                    return;
                }
                match result {
                    Ok(Ok(page)) => {
                        if let Some(id) = page.items.first().and_then(|v| v["id"].as_str()) {
                            selection.track_id = id.into();
                            s.ncm_begin(req, Some((scope, selection)), w, cx)
                        }
                    }
                    Ok(Err(e)) => s.notice(e.to_string(), true, cx),
                    Err(e) => s.notice(e.to_string(), true, cx),
                }
            });
        })
        .detach()
    }
    pub(super) fn playlist_edit_enabled(&self) -> bool {
        self.home.as_ref().is_some_and(|h| {
            h.logged_in
                && h.active.as_ref().is_some_and(|p| {
                    (p.id == "ncm"
                        && p.plugin_id == twilight_core::twilight_plugins::INTERNAL_NCM_PLUGIN_ID)
                        || p.supported_methods.iter().any(|m| {
                            matches!(
                                m.as_str(),
                                "createPlaylist"
                                    | "deletePlaylist"
                                    | "addTracksToPlaylist"
                                    | "removeTracksFromPlaylist"
                            )
                        })
                })
        })
    }
    pub(super) fn ncm_owned_detail(&self) -> bool {
        self.playlist_edit_enabled()
            && self.sections.songs.is_none()
            && self.detail.as_ref().is_some_and(|d| {
                self.home.as_ref().is_some_and(|h| {
                    h.playlists
                        .iter()
                        .any(|p| p["id"] == d.card["id"] && p["owned"] == true)
                })
            })
    }
    pub(super) fn ncm_enabled(&self) -> bool {
        self.home.as_ref().is_some_and(|h| {
            h.logged_in
                && h.active.as_ref().is_some_and(|p| {
                    p.id == "ncm"
                        && p.plugin_id == twilight_core::twilight_plugins::INTERNAL_NCM_PLUGIN_ID
                })
        })
    }
    pub(super) fn ncm_dismiss(&mut self, cx: &mut Context<Self>) -> bool {
        if matches!(self.ncm.layer, Layer::None) {
            return false;
        }
        if !self.ncm.busy {
            let restore = self
                .ncm
                .draft
                .as_ref()
                .is_some_and(|d| d.created.is_some() || d.acknowledged > 0)
                .then(|| self.detail.as_ref().map(|d| d.card.clone()))
                .flatten();
            self.ncm.reset();
            if let Some(card) = restore {
                self.open_with(card, true, cx);
            }
            cx.notify()
        }
        true
    }
    pub(super) fn ncm_menu(&mut self, card: Value, pos: Point<Pixels>, cx: &mut Context<Self>) {
        if !self.active_supports("deletePlaylist") || self.ncm.busy {
            return;
        }
        self.ncm.reset();
        self.ncm.layer = Layer::Menu(card, pos);
        cx.notify()
    }
    pub(super) fn ncm_begin(
        &mut self,
        req: Request,
        rows: Option<(ProviderBrowse, BrowseSelection)>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ncm_begin_with_proof(req, rows, None, w, cx);
    }

    pub(crate) fn open_search_editor(&mut self, tracks:Vec<Value>, w:&mut Window, cx:&mut Context<Self>) {
        self.search_editor_only=true;self.search_editor_opener=w.focused(cx);
        self.active=true;
        let Some(rt)=self.rt.clone() else{return};
        let proof=TrackProof::from_tracks(&tracks);
        if proof.count()==0 { self.notice("所选曲目没有可写入网易云歌单的歌曲 ID".into(),true,cx);return; }
        let epoch=rt.plugin_manager().provider_epoch();
        let cancel=self.nav.clone();let flag=cancel.clone();
        let job=gpui_tokio::Tokio::spawn(cx,async move{
            let home=rt.provider_library(Some("ncm".into()),false,cancel).await?;
            anyhow::ensure!(epoch==rt.plugin_manager().provider_epoch() && home.logged_in && home.active.as_ref().is_some_and(|p|p.id=="ncm" && p.plugin_id==twilight_core::twilight_plugins::INTERNAL_NCM_PLUGIN_ID),"网易云账号或音源已变化，请重新打开歌单");
            if let Some(error)=home.error.as_deref() {anyhow::bail!("{error}");}
            Ok::<_,anyhow::Error>(home)
        });
        cx.spawn_in(w,async move|weak,cx|{
            let result=job.await;let _=weak.update_in(cx,|s,w,cx|{
                if flag.load(Ordering::Acquire){return;}
                match result {Ok(Ok(home))=>{s.home=Some(Arc::new(home));s.ncm_begin_with_proof(Request::Pick,None,Some(proof),w,cx);},Ok(Err(e))=>s.notice(e.to_string(),true,cx),Err(e)=>s.notice(e.to_string(),true,cx)}
            });
        }).detach();
    }

    fn ncm_begin_with_proof(&mut self, req:Request, rows:Option<(ProviderBrowse,BrowseSelection)>, prepared:Option<TrackProof>,w:&mut Window,cx:&mut Context<Self>) {
        if !self.playlist_edit_enabled() || self.ncm.busy {
            return;
        }
        let (Some(rt), Some(home)) = (self.rt.clone(), self.home.clone()) else {
            return;
        };
        let is_ncm = self.ncm_enabled();
        let pid = home
            .active
            .as_ref()
            .map(|p| p.id.clone())
            .unwrap_or_else(|| "ncm".into());
        let expected = home.profile["userId"].clone();
        self.ncm.reset();
        self.ncm.busy = true;
        self.ncm.picker = matches!(req, Request::Pick);
        self.ncm.generic_provider_id = if is_ncm { None } else { Some(pid) };
        self.ncm.focus = (0..(home.playlists.iter().filter(|v| v["owned"] == true).count() + 2)
            .max(3))
            .map(|_| cx.focus_handle())
            .collect();
        self.ncm.layer = Layer::Form(req.clone());
        self.ncm.write_key = uuid::Uuid::new_v4().to_string();
        let cancel = self.ncm.cancel.clone();
        let f = cancel.clone();
        let work = gpui_tokio::Tokio::spawn(cx, async move {
            if is_ncm {
                let account = Account::capture(&rt, &expected).await?;
                let proof = if let Some((scope, sel)) = rows {
                    TrackProof::from_browse(&rt, &scope, &sel, &account, &cancel).await?
                } else {
                    prepared.unwrap_or_default()
                };
                Ok::<_, twilight_core::CoreError>((Some(account), proof, Vec::new()))
            } else {
                let track_ids = if let Some((scope, sel)) = rows {
                    let tracks = rt.collect_browse_tracks(&scope, &sel, &cancel).await?;
                    tracks
                        .into_iter()
                        .filter_map(|t| {
                            t["sourceTrackId"]
                                .as_str()
                                .filter(|s| !s.is_empty())
                                .map(|s| Value::String(s.to_owned()))
                                .or_else(|| t["ncmSongId"].as_u64().map(|n| Value::Number(n.into())))
                                .or_else(|| (!t["id"].is_null()).then(|| t["id"].clone()))
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                Ok((None, TrackProof::default(), track_ids))
            }
        });
        cx.spawn_in(w, async move |weak, cx| {
            let answer = work.await;
            let _ = weak.update_in(cx, |s, w, cx| {
                if f.load(Ordering::Acquire) {
                    return;
                }
                s.ncm.busy = false;
                match answer {
                    Ok(Ok((a, p, ids))) => {
                        s.ncm.proof = p;
                        s.ncm.account = a;
                        s.ncm.generic_track_ids = ids;
                        match req {
                            Request::Add(_) => s.ncm_commit(cx),
                            Request::Pick => w.focus(&s.ncm.focus[0], cx),
                            Request::Remove(ref card) | Request::Delete(ref card) => {
                                let message = if matches!(req, Request::Remove(_)) {
                                    format!(
                                        "确定从歌单「{}」移除所选 {} 首歌曲？",
                                        card["name"].as_str().unwrap_or(""),
                                        s.ncm.selected_count()
                                    )
                                } else {
                                    format!(
                                        "{}「{}」？此操作不可撤销。",
                                        if card["owned"] == false {
                                            "取消收藏该歌单"
                                        } else {
                                            "删除该歌单"
                                        },
                                        card["name"].as_str().unwrap_or("")
                                    )
                                };
                                s.ncm.busy = true;
                                let prompt = w.prompt(
                                    PromptLevel::Warning,
                                    &message,
                                    None,
                                    &[
                                        PromptButton::Cancel("取消".into()),
                                        PromptButton::Ok("确定".into()),
                                    ],
                                    cx,
                                );
                                let f = f.clone();
                                cx.spawn(async move |weak, cx| {
                                    let result = prompt.await;
                                    let _ = weak.update(cx, |s, cx| {
                                        if f.load(Ordering::Acquire) {
                                            return;
                                        }
                                        s.ncm.busy = false;
                                        if result == Ok(1) {
                                            s.ncm_commit(cx)
                                        } else {
                                            s.ncm.reset();
                                            cx.notify()
                                        }
                                    });
                                })
                                .detach()
                            }
                            _ => {}
                        }
                    }
                    Ok(Err(e)) => {
                        s.ncm.reset();
                        s.notice(e.to_string(), true, cx)
                    }
                    Err(e) => {
                        s.ncm.reset();
                        s.notice(e.to_string(), true, cx)
                    }
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
    fn ncm_commit(&mut self, cx: &mut Context<Self>) {
        if self.ncm.busy {
            return;
        }
        let Layer::Form(req) = self.ncm.layer.clone() else {
            return;
        };
        let Some(rt) = self.rt.clone() else {
            return;
        };
        if matches!(req, Request::Create) && self.ncm.name.trim().is_empty() {
            return;
        }
        if let Some(pid) = self.ncm.generic_provider_id.clone() {
            let track_ids = self.ncm.generic_track_ids.clone();
            let selected_count = track_ids.len();
            let name = self.ncm.name.clone();
            let request = req.clone();
            let f = self.ncm.cancel.clone();
            let cancel = f.clone();
            self.ncm.busy = true;
            self.ncm.error.clear();
            let job = gpui_tokio::Tokio::spawn(cx, async move {
                let mut created_card = None;
                let res = match &request {
                    Request::Create => {
                        match rt
                            .provider_playlist_action(&pid, "createPlaylist", vec![name.trim().into(), json!({"privacy":0})])
                            .await
                        {
                            Ok(card) => {
                                created_card = Some(card.clone());
                                if !track_ids.is_empty() && !card["id"].is_null() {
                                    rt.provider_playlist_action(
                                        &pid,
                                        "addTracksToPlaylist",
                                        vec![card["id"].clone(), Value::Array(track_ids)],
                                    )
                                    .await
                                    .map(|_| ())
                                } else {
                                    Ok(())
                                }
                            }
                            Err(e) => Err(e),
                        }
                    }
                    Request::Delete(card) => rt
                        .provider_playlist_action(&pid, "deletePlaylist", vec![card["id"].clone()])
                        .await
                        .map(|_| ()),
                    Request::Add(card) => rt
                        .provider_playlist_action(
                            &pid,
                            "addTracksToPlaylist",
                            vec![card["id"].clone(), Value::Array(track_ids)],
                        )
                        .await
                        .map(|_| ()),
                    Request::Remove(card) => rt
                        .provider_playlist_action(
                            &pid,
                            "removeTracksFromPlaylist",
                            vec![card["id"].clone(), Value::Array(track_ids)],
                        )
                        .await
                        .map(|_| ()),
                    Request::Pick => Ok(()),
                };
                let lib = if res.is_ok() && !cancel.load(Ordering::Acquire) {
                    Some(rt.provider_library(Some(pid), true, cancel).await)
                } else {
                    None
                };
                (res, created_card, lib)
            });
            cx.spawn(async move |weak, cx| {
                let result = job.await;
                let _ = weak.update(cx, |s, cx| {
                    if f.load(Ordering::Acquire) {
                        return;
                    }
                    s.ncm.busy = false;
                    let (res, created_card, lib) = match result {
                        Ok(v) => v,
                        Err(e) => {
                            s.ncm.error = e.to_string();
                            cx.notify();
                            return;
                        }
                    };
                    if let Err(e) = res {
                        if matches!(req, Request::Create) || s.ncm.picker {
                            s.ncm.error = e.to_string();
                        } else {
                            s.ncm.reset();
                            s.notice(e.to_string(), true, cx);
                        }
                        cx.notify();
                        return;
                    }
                    let card = s.detail.as_ref().map(|d| d.card.clone());
                    let message = match &req {
                        Request::Create => "已创建歌单".to_string(),
                        Request::Delete(p) => {
                            if p["owned"] == true {
                                "已删除歌单".into()
                            } else {
                                "已取消收藏歌单".into()
                            }
                        }
                        Request::Add(_) => format!("已将 {selected_count} 首歌曲添加到歌单"),
                        Request::Remove(c) => format!(
                            "已从歌单「{}」移除 {selected_count} 首歌曲",
                            c["name"].as_str().unwrap_or("")
                        ),
                        Request::Pick => String::new(),
                    };
                    s.ncm.reset();
                    if let Some(Ok(mut fresh)) = lib {
                        if let Request::Delete(c) = &req {
                            fresh.playlists.retain(|v| v["id"] != c["id"]);
                        }
                        if let Some(new_card) = created_card
                            && !fresh.playlists.iter().any(|p| p["id"] == new_card["id"])
                        {
                            fresh.playlists.insert(0, new_card);
                        }
                        let latest = card.as_ref().map(|old| {
                            fresh
                                .playlists
                                .iter()
                                .find(|p| p["id"] == old["id"])
                                .cloned()
                                .unwrap_or_else(|| old.clone())
                        });
                        s.home = Some(Arc::new(fresh));
                        if let Some(card) = latest {
                            s.open_with(card, true, cx);
                        }
                    }
                    s.notice(message, false, cx);
                    cx.notify();
                });
            })
            .detach();
            cx.notify();
            return;
        }
        let Some(account) = self.ncm.account.clone() else {
            return;
        };
        let mut draft = if let Request::Delete(_) = req {
            None
        } else if let Some(d) = self.ncm.draft.take() {
            Some(d)
        } else {
            let (kind, card) = match &req {
                Request::Create => (EditKind::Create, None),
                Request::Add(card) => (EditKind::Add, Some(&card["id"])),
                Request::Remove(card) => (EditKind::Remove, Some(&card["id"])),
                _ => return,
            };
            match Draft::new(account.clone(), kind, self.ncm.proof.clone(), card) {
                Ok(d) => Some(d),
                Err(e) => {
                    self.ncm.error = e.to_string();
                    cx.notify();
                    return;
                }
            }
        };
        self.ncm.busy = true;
        self.ncm.error.clear();
        let key = self.ncm.write_key.clone();
        let name = self.ncm.name.clone();
        let f = self.ncm.cancel.clone();
        let cancel = f.clone();
        let request = req.clone();
        let external = self.external.clone();
        let proof = self.ncm.proof.clone();
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            let res = match (&request, draft.as_mut()) {
                (Request::Delete(card), _) => match card["owned"].as_bool() {
                    Some(owned) => {
                        account
                            .remove_playlist(&rt, &card["id"], owned, &key, &cancel)
                            .await
                    }
                    None => Err(twilight_core::CoreError::Conflict(
                        "无法确认歌单归属，请刷新音乐库".into(),
                    )),
                },
                (_, Some(d)) => d.submit(&rt, &name, &cancel).await,
                _ => unreachable!(),
            };
            let acknowledged = draft
                .as_ref()
                .is_some_and(|d| d.created.is_some() || d.acknowledged > 0);
            let lib = if (res.is_ok() || acknowledged) && !cancel.load(Ordering::Acquire) {
                Some(
                    rt.provider_library(Some("ncm".into()), true, cancel.clone())
                        .await,
                )
            } else {
                None
            };
            let external = if (res.is_ok() || acknowledged) && !cancel.load(Ordering::Acquire) {
                if let Some(src) = external {
                    Some(src.restamp_after_edit(&rt, &account, &proof, cancel).await)
                } else {
                    None
                }
            } else {
                None
            };
            (draft, res, lib, external)
        });
        cx.spawn(async move |weak, cx| {
            let result = job.await;
            let _ = weak.update(cx, |s, cx| {
                if f.load(Ordering::Acquire) {
                    return;
                }
                s.ncm.busy = false;
                let (draft, res, lib, external) = match result {
                    Ok(v) => v,
                    Err(e) => {
                        s.ncm.error = e.to_string();
                        cx.notify();
                        return;
                    }
                };
                if let Some(ext) = external {
                    match ext {
                        Ok(src) => s.external = Some(src),
                        Err(e) => {
                            s.ncm.reset();
                            s.error = e.to_string();
                            cx.notify();
                            return;
                        }
                    }
                }
                if let Some(Ok(ref fresh)) = lib
                    && !s
                        .ncm
                        .account
                        .as_ref()
                        .is_some_and(|a| fresh.logged_in && a.matches_profile(&fresh.profile))
                {
                    s.ncm.reset();
                    s.load(Some("ncm".into()), true, cx);
                    return;
                }
                if let Err(e) = res {
                    let ack = draft.as_ref().map_or(0, |d| d.acknowledged);
                    let hint = if ack > 0 {
                        format!("{e}；前 {ack} 首已提交。")
                    } else {
                        e.to_string()
                    };
                    if let Some(Ok(mut fresh)) = lib
                        && fresh.error.is_none()
                    {
                        if let Some(card) = draft.as_ref().and_then(|d| d.created.as_ref())
                            && !fresh.playlists.iter().any(|p| p["id"] == card["id"])
                        {
                            fresh.playlists.insert(0, card.clone());
                        }
                        s.home = Some(Arc::new(fresh));
                    }
                    if matches!(req, Request::Create) || s.ncm.picker {
                        s.ncm.error = if draft.as_ref().is_some_and(|d| d.created.is_some()) {
                            format!("{hint}；歌单已创建，再次提交仅重试添加歌曲。")
                        } else {
                            hint
                        };
                        s.ncm.draft = draft;
                    } else {
                        s.ncm.reset();
                        if ack > 0
                            && let Some(card) = s.detail.as_ref().map(|d| d.card.clone())
                        {
                            s.open_with(card, true, cx);
                        }
                        s.notice(hint, true, cx)
                    }
                    cx.notify();
                    return;
                }
                let card = s.detail.as_ref().map(|d| d.card.clone());
                let created = draft.as_ref().and_then(|d| d.created.clone());
                let message = match &req {
                    Request::Create => "已创建网易云歌单".to_string(),
                    Request::Delete(p) => {
                        if p["owned"] == true {
                            "已删除歌单".into()
                        } else {
                            "已取消收藏歌单".into()
                        }
                    }
                    Request::Add(_) => format!("已将 {} 首歌曲添加到歌单", s.ncm.selected_count()),
                    Request::Remove(c) => format!(
                        "已从歌单「{}」移除 {} 首歌曲",
                        c["name"].as_str().unwrap_or(""),
                        s.ncm.selected_count()
                    ),
                    _ => String::new(),
                };
                s.ncm.reset();
                match lib {
                    Some(Ok(mut lib)) if lib.logged_in && lib.error.is_none() => {
                        if let Request::Delete(card) = &req {
                            lib.playlists.retain(|v| v["id"] != card["id"]);
                        }
                        if let Some(new) = created {
                            let pid = &new["id"];
                            if !lib.playlists.iter().any(|p| p["id"] == *pid) {
                                lib.playlists.insert(0, new)
                            }
                        }
                        let latest = card.as_ref().map(|old| {
                            lib.playlists
                                .iter()
                                .find(|p| p["id"] == old["id"])
                                .cloned()
                                .unwrap_or_else(|| old.clone())
                        });
                        s.home = Some(Arc::new(lib));
                        if let Some(card) = latest {
                            // Write receipts update provider state: reopen the source with its fresh
                            // context even for a non-target detail, rather than retaining a stale lease.
                            s.open_with(card, true, cx);
                        }
                        s.notice(message, false, cx)
                    }
                    other => {
                        s.error = match other {
                            Some(Err(e)) => e.to_string(),
                            Some(Ok(l)) => l.error.unwrap_or_else(|| "请重新登录网易云音乐".into()),
                            None => "请刷新音乐库".into(),
                        };
                        s.notice(format!("{message}；刷新音乐库失败"), true, cx)
                    }
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
    pub(super) fn ncm_create_button(&self, p: &BohrPalette, cx: &mut Context<Self>) -> AnyElement {
        super::view::button(
            "stream-ncm-create",
            "plus",
            "创建歌单",
            38.,
            p.primary_soft,
            p.primary,
            p.primary_line,
            cx.listener(|s, _, w, cx| s.ncm_begin(Request::Create, None, w, cx)),
        )
    }
    pub(super) fn ncm_more_button(
        &self,
        card: &Value,
        p: &BohrPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let card = card.clone();
        let key = card.clone();
        let id = format!("stream-ncm-more-{}", super::view::label(&card["id"]));
        let b = super::view::row()
            .id(SharedString::from(id.clone()))
            .aria_label(format!("更多操作：{}", card["name"].as_str().unwrap_or("")))
            .role(gpui::Role::Button)
            .focusable()
            .tab_stop(true)
            .opacity(0.)
            .group_hover("ncm-playlist-card", |d| d.opacity(1.))
            .focus_visible(|d| d.opacity(1.).border_1().border_color(p.primary))
            .size(px(34.))
            .rounded(px(10.))
            .justify_center()
            .bg(p.hover_bg)
            .hover(|d| d.bg(p.danger_soft))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |s, e: &ClickEvent, _, cx| {
                cx.stop_propagation();
                s.ncm_menu(card.clone(), e.position(), cx)
            }))
            .on_key_down(cx.listener(move |s, e: &gpui::KeyDownEvent, w, cx| {
                if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                    cx.stop_propagation();
                    s.ncm_menu(key.clone(), w.mouse_position(), cx)
                }
            }))
            .child(twilight_ui::icons::prime_icon(
                "ellipsis-h",
                px(14.),
                p.fg_muted,
            ));
        div()
            .absolute()
            .top(px(18.))
            .right(px(48.))
            .child(super::view::audit(&id, b))
            .into_any_element()
    }
    pub(super) fn search_editor_layer(&mut self,p:&BohrPalette,w:&mut Window,cx:&mut Context<Self>)->Option<AnyElement>{
        let target=match &self.ncm.layer{
            Layer::Form(_) if self.ncm.busy && self.ncm.account.is_none()=>None,
            Layer::Form(Request::Create)=>Some("search-ncm-create"),
            Layer::Form(Request::Pick|Request::Add(_))=>Some("search-ncm-picker"),
            _=>None,
        };
        if target.is_none() && !self.search_editor_motion.mounted(){return None}
        let tier=self.rt.as_ref().map_or(0,|r|match r.app().settings().snapshot().motion_preference{
            twilight_core::MotionPreference::Off=>0,twilight_core::MotionPreference::Reduced=>120,
            twilight_core::MotionPreference::System if crate::app_controller::reduced_motion()=>120,_=>280});
        self.search_editor_motion.update_scoped(target,tier,self.search_editor_opener.as_ref(),"search-ncm-dialog-motion",w,cx);
        if let Some(leaving)=self.search_editor_motion.leaving(){
            let v=w.viewport_size();
            return Some(gpui::deferred(gpui::anchored().position(point(px(0.),px(0.))).child(div().w(v.width).h(v.height).child(leaving))).with_priority(35).into_any_element())
        }
        self.ncm_overlay(p,w,cx)
    }
    pub(super) fn ncm_overlay(
        &self,
        p: &BohrPalette,
        w:&Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        match &self.ncm.layer {
            Layer::None => None,
            Layer::Menu(card, pos) => {
                let c = card.clone();
                let v = cx.entity();
                let dismiss = v.clone();
                let label = if card["owned"] == false {
                    "取消收藏歌单"
                } else {
                    "删除歌单"
                };
                Some(
                    ContextMenuOverlay::new(
                        "ncm-card-menu",
                        vec![ContextMenuEntry::action("remove", label)],
                    )
                    .min_width(px(156.))
                    .position(*pos)
                    .on_select(move |_, w, cx| {
                        v.update(cx, |s, cx| {
                            s.ncm_begin(Request::Delete(c.clone()), None, w, cx)
                        })
                    })
                    .on_dismiss(move |_, cx| {
                        dismiss.update(cx, |s, cx| {
                            s.ncm_dismiss(cx);
                        })
                    })
                    .into_any_element(),
                )
            }
            Layer::Form(_) if self.ncm.busy && self.ncm.account.is_none() => None,
            Layer::Form(Request::Delete(_) | Request::Remove(_)) => None,
            Layer::Form(Request::Add(_)) if !self.ncm.picker => None,
            Layer::Form(request) => Some(self.ncm_form(request,p,w,cx)),
        }
    }
    fn select_ncm_target(&mut self, item: Value, cx: &mut Context<Self>) {
        if self.ncm.busy {
            return;
        }
        let target = self
            .ncm
            .draft
            .as_ref()
            .and_then(|v| v.target())
            .map(|v| v.to_string());
        if target.as_deref() != Some(&super::view::label(&item["id"])) {
            self.ncm.draft = None;
        }
        self.ncm.layer = Layer::Form(Request::Add(item));
        self.ncm_commit(cx)
    }
    fn ncm_keyboard(&mut self, e: &gpui::KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let Layer::Form(ref req) = self.ncm.layer else {
            return;
        };
        let create = matches!(req, Request::Create);
        let field = self.ncm.focus.iter().position(|h| h.is_focused(w));
        let lists = self
            .home
            .as_ref()
            .map(|h| {
                h.playlists
                    .iter()
                    .filter(|p| p["owned"] == true)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        match e.keystroke.key.as_str() {
            "tab" => {
                cx.stop_propagation();
                if self.ncm.busy {
                    return;
                }
                let indices = if create {
                    (0..3)
                        .filter(|&i| {
                            i != 0 || !self.ncm.draft.as_ref().is_some_and(|d| d.created.is_some())
                        })
                        .filter(|&i| i != 2 || !self.ncm.name.trim().is_empty())
                        .collect::<Vec<_>>()
                } else {
                    (0..(lists.len() + 2).min(self.ncm.focus.len())).collect()
                };
                if indices.is_empty() {
                    return;
                }
                let n = indices.len();
                let index = field
                    .and_then(|i| indices.iter().position(|v| *v == i))
                    .map(|i| {
                        if e.keystroke.modifiers.shift {
                            (i + n - 1) % n
                        } else {
                            (i + 1) % n
                        }
                    })
                    .unwrap_or(0);
                w.focus(&self.ncm.focus[indices[index]], cx);
            }
            "escape" if !(create && field == Some(0)) => {
                self.ncm_dismiss(cx);
                cx.stop_propagation();
            }
            "space" | "enter" if !(create && field == Some(0)) && !self.ncm.busy => {
                let Some(i) = field else { return };
                cx.stop_propagation();
                if create {
                    if i == 1 {
                        self.ncm_dismiss(cx);
                    } else {
                        self.ncm_commit(cx)
                    }
                } else if i == 0 {
                    self.ncm.draft = None;
                    self.ncm.layer = Layer::Form(Request::Create);
                    self.ncm.error.clear();
                    cx.notify()
                } else if let Some(v) = lists.get(i - 1) {
                    let item = (*v).clone();
                    self.select_ncm_target(item, cx)
                } else {
                    self.ncm_dismiss(cx);
                }
            }
            _ => {}
        }
    }
    fn ncm_form(
        &self,
        request: &Request,
        p: &BohrPalette,
        w:&Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let size=w.viewport_size();
        let edge=px(w.scale_factor().floor()/w.scale_factor());
        let body=p.font_size_body.as_f32()/14.;
        let tokens=twilight_ui::ActiveThemeState::for_window(w,cx);
        let token=|name:&str,fallback:gpui::Hsla|tokens.and_then(|t|t.runtime.css_variables.get(name)).and_then(|v|twilight_ui::parse_css_color(v)).unwrap_or(fallback);
        let row_color=token("--te-neutral-800",gpui::rgb(0x1e293b).into());
        let primary=token("--te-primary-600",gpui::rgb(0x4f46e5).into());
        let muted=token("--te-neutral-500",p.neutral_500);
        let busy=self.ncm.busy;
        let create = matches!(request, Request::Create);
        let completed = self.ncm.draft.as_ref().is_some_and(|d| d.created.is_some());
        let heading = if create {
            if self.ncm_enabled() {
                "创建网易云歌单"
            } else {
                "创建在线歌单"
            }
        } else if self.ncm_enabled() {
            "添加到网易云歌单"
        } else {
            "添加到在线歌单"
        };
        let mut panel = super::view::col()
            .id("stream-ncm-form")
            .role(gpui::Role::Dialog)
            .aria_label(heading)
            .capture_key_down(cx.listener(|s, e, w, cx| s.ncm_keyboard(e, w, cx)))
            .w(px(420.).min(size.width - px(48.)))
            .max_h(size.height * 0.78)
            .overflow_y_scroll()
            .p(px(22.))
            .rounded(px(20.))
            .border_1()
            .border_color(p.card_border)
            .bg(p.card_bg)
            .shadow_lg()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(super::view::ink(heading,18.*body,p.neutral_900,true).font_weight(gpui::FontWeight::EXTRA_BOLD).line_height(px(21.24*body)).mb(px(14.)));
        if create {
            let input = cx.entity();
            let enter = input.clone();
            let exit = input.clone();
            panel = panel.child(super::view::audit(
                "stream-ncm-name",
                BohrInput::new("stream-ncm-name-editor", self.ncm.name.clone()).playlist_name_motion(true)
                    .track_focus(self.ncm.focus[0].clone())
                    .max_length(50)
                    .select_on_mount(true)
                    .disabled(self.ncm.busy || completed)
                    .placeholder("请输入歌单名称")
                    .on_change(move |v, _, cx| {
                        input.update(cx, |s, cx| {
                            s.ncm.name = v;
                            cx.notify()
                        })
                    })
                    .on_submit(move |_, _, cx| enter.update(cx, |s, cx| s.ncm_commit(cx)))
                    .on_cancel(move |_, cx| {
                        exit.update(cx, |s, cx| {
                            s.ncm_dismiss(cx);
                        })
                    }),
            ))
        } else {
            panel = panel.child(
                super::view::ink(
                    format!("已选 {} 首，选择目标歌单", self.ncm.selected_count()),
                    13.*body,
                    muted,
                    false,
                ).line_height(px(21.45*body)).mb(px(12.)),
            );
            let mut choices = super::view::col()
                .id("stream-ncm-targets")
                .max_h(px(360.))
                .overflow_y_scroll()
                .gap(px(8.));
            let row_style=|d:gpui::Stateful<gpui::Div>|d.w_full().flex_shrink_0().gap(px(12.)).px(px(12.)).py(px(10.))
                .rounded(px(14.)).border(edge).border_color(p.card_border).bg(p.subtle_bg)
                .when(busy,|d|d.opacity(0.55)).when(!busy,|d|d.cursor_pointer().hover(|d|d.bg(p.primary.opacity(0.08)).border_color(p.primary.opacity(0.4))));
            let icon_bg:gpui::Hsla=rgba(0x6366f11a).into();
            choices = choices.child(super::view::audit("stream-ncm-picker-create",
                row_style(super::view::row().id("stream-ncm-picker-create")).border_dashed()
                   .track_focus(&self.ncm.focus[0]).tab_stop(!busy).focus_visible(|d|d.border_color(p.primary))
                   .role(gpui::Role::Button).aria_label("新建歌单并添加")
                   .on_click(cx.listener(|s,_,_,cx|{if !s.ncm.busy{s.ncm.draft=None;s.ncm.layer=Layer::Form(Request::Create);s.ncm.error.clear();cx.notify();}}))
                   .child(super::view::row().size(px(40.)).justify_center().rounded(px(10.)).bg(icon_bg).child(twilight_ui::icons::prime_icon("plus",px(14.*body),primary)))
                   .child(super::view::ink("新建歌单并添加",14.*body,primary,true).line_height(px(23.1*body)))
            ));
            let mut count = 0;
            if let Some(h) = &self.home {
                for list in h.playlists.iter().filter(|p| p["owned"] == true) {
                    let item = list.clone();
                    let id = format!("stream-ncm-target-{}", super::view::label(&item["id"]));
                    choices = choices.child(super::view::audit(
                        &id,
                        row_style(super::view::row().id(SharedString::from(id.clone())))
                            .when_some(self.ncm.focus.get(count + 1), |d, handle| {
                                d.track_focus(handle)
                                    .focus_visible(|d| d.border_color(p.primary))
                            })
                            .role(gpui::Role::Button)
                            .aria_label(list["name"].as_str().unwrap_or_default().to_string())
                            .on_click(
                                cx.listener(move |s, _, _, cx| {
                                    s.select_ncm_target(item.clone(), cx)
                                }),
                            )
                            .child(super::view::art(
                                list,
                                &["coverSource", "cover", "coverSmall"],
                                40.,
                                10.,
                                "list",
                                icon_bg,
                                row_color,
                                self.rt.as_deref(),
                            ))
                            .child(
                                super::view::col().gap(px(2.))
                                    .child(super::view::ink(
                                        list["name"].as_str().unwrap_or_default(),
                                        14.*body,
                                        row_color,
                                        false,
                                    ).line_height(px(23.1*body)).text_ellipsis())
                                    .child(super::view::ink(
                                        format!("{} 首", list["trackCount"].as_u64().unwrap_or(0)),
                                        12.*body,
                                        muted,
                                        false,
                                    ).line_height(px(19.8*body))),
                            ),
                    ));
                    count += 1
                }
            }
            if count == 0 {
                choices = choices.child(super::view::ink(
                    "暂无自建歌单，可先新建一个",
                    13.,
                    p.fg_muted,
                    false,
                ))
            }
            panel = panel.child(choices);
        }
        if !self.ncm.error.is_empty() {
            panel = panel
                .child(super::view::ink(self.ncm.error.clone(), 12., p.danger, false).mt(px(10.)))
        }
        let button = |id:&'static str,text:&str,primary:bool,disabled:bool|{
            super::view::row().id(id).role(gpui::Role::Button).aria_label(text.to_owned()).justify_center().px(px(16.)).py(px(9.))
              .rounded_full().border(edge).border_color(if primary{gpui::Hsla::transparent_black()}else{p.card_border}).bg(if primary{p.primary}else{p.subtle_bg})
              .text_color(if primary{gpui::white()}else{p.neutral_700}).text_size(px(13.*body)).line_height(px(21.45*body)).font_weight(gpui::FontWeight::BOLD)
              .when(disabled,|d|d.opacity(0.55)).when(!disabled,|d|d.cursor_pointer()).child(text.to_owned())
        };
        let cancel_index=if create{1}else{1+self.home.as_ref().map_or(0,|h|h.playlists.iter().filter(|p|p["owned"]==true).count())};
        let cancel=button("stream-ncm-cancel","取消",false,busy)
            .when_some(self.ncm.focus.get(cancel_index),|d,h|d.track_focus(h).tab_stop(!busy).focus_visible(|d|d.border_color(p.primary)))
            .on_click(cx.listener(|s,_,_,cx|{s.ncm_dismiss(cx);}));
        let mut actions=super::view::row().justify_end().gap(px(10.)).mt(px(16.)).child(super::view::audit("stream-ncm-cancel",cancel));
        if create{
            let disabled=busy||self.ncm.name.trim().is_empty();
            let label=match(completed,busy){(true,true)=>"添加中…",(true,false)=>"重试添加歌曲",(false,true)=>"创建中…",(false,false)=>"创建"};
            let submit=button("stream-ncm-submit",label,true,disabled)
                .track_focus(&self.ncm.focus[2]).tab_stop(!disabled).focus_visible(|d|d.border_color(p.primary))
                .when(!disabled,|d|d.on_click(cx.listener(|s,_,_,cx|s.ncm_commit(cx))));
            actions=actions.child(super::view::audit("stream-ncm-submit",submit));
        }
        panel = panel.child(actions);
        let dismiss = cx.entity();
        let surface=div().id("stream-ncm-scrim").w(size.width).h(size.height).occlude().flex().items_center().justify_center()
            .on_click(move|_,_,cx|dismiss.update(cx,|s,cx|{s.ncm_dismiss(cx);}));
        let shade=div().absolute().inset_0().bg(rgba(0x0f172a6b)).child(twilight_ui::BackdropBlur::new("stream-ncm-dialog-blur",px(8.)));
        let surface=if let Some(planes)=self.search_editor_motion.grouped_planes(){
            planes.composite(surface.child(planes.backdrop(shade)).child(planes.panel(panel)))
        }else{surface.child(shade).child(panel).into_any_element()};
        gpui::deferred(gpui::anchored().position(point(px(0.),px(0.))).child(surface))
        .with_priority(35)
        .into_any_element()
    }
}
