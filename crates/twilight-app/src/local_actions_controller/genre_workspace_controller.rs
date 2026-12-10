//! Attach independent native panel instances; renderer custom tiles have a separate persistence owner.
use super::*;
impl TwilightDesktopApp {
    pub(crate) fn attach_genre_workspaces(&mut self, cx: &mut Context<Self>) {
        use twilight_pages::genre_workspace::{Changed, Workspace};
        const KEY: &str = "twilight-echo:user-custom-genres:v1";
        let Some(rt) = self.runtime.as_ref() else {
            return;
        };
        if self.local_pages.read(cx).genre_workspace.is_some() {
            let lp = self.local_pages.read(cx);
            if let Some(p) = lp.genre_workspace.clone()
                && p.read(cx).state.opened
                && (!lp.model.curation.genre_workspace_open
                    || !matches!(
                        lp.model.detail_section,
                        LibraryDetailSection::GenreBrowse | LibraryDetailSection::GenreWorkspace
                    ))
            {
                p.update(cx, |v, cx| v.unmount(cx))
            }
            let dh = self.dialogs_host.read(cx);
            if let Some(p) = dh.genre_workspace.clone()
                && p.read(cx).state.opened
                && (dh.model.active_dialog
                    != Some(twilight_pages::dialogs::DialogKind::LibraryInbox)
                    || dh.model.maintenance.active_section != "genres")
            {
                p.update(cx, |v, cx| v.unmount(cx));
            }
            return;
        }
        let db = rt.app().db();
        let page = cx.new(|_| Workspace::new(db.clone(), false));
        let inbox = cx.new(|_| Workspace::new(db.clone(), true));
        let saved =
            twilight_core::twilight_db::personal::get_app_kv_domain(db, KEY).and_then(|row| {
                Ok(if let Some((_, v)) = row {
                    serde_json::from_str::<Vec<String>>(&v)?
                } else {
                    vec![]
                })
            });
        for panel in [&page, &inbox] {
            cx.subscribe(panel, |v, _, _: &Changed, cx| {
                if v.local_pages
                    .read(cx)
                    .model
                    .curation
                    .genre_override_target_id
                    .is_some()
                {
                    v.reload_genres_state(cx)
                }
                cx.notify()
            })
            .detach();
        }
        self.local_pages.update(cx, |lp, cx| {
            lp.genre_workspace = Some(page);
            match saved {
                Ok(v) => lp.custom_genres = v,
                Err(e) => lp.model.curation.genre_error = Some(e.to_string()),
            }
            cx.notify();
        });
        self.dialogs_host.update(cx, |host, cx| {
            host.genre_workspace = Some(inbox);
            cx.notify();
        });
    }
    pub(super) fn custom_genre(
        &mut self,
        add: bool,
        name: String,
        close: bool,
        cx: &mut Context<Self>,
    ) {
        const KEY: &str = "twilight-echo:user-custom-genres:v1";
        let name = name.trim().to_owned();
        if name.is_empty() || self.local_pages.read(cx).genre_custom_busy {
            return;
        }
        let Some(rt) = self.runtime.as_ref() else {
            return;
        };
        let db = rt.app().db().clone();
        self.local_pages.update(cx, |lp, cx| {
            lp.genre_custom_busy = true;
            cx.notify()
        });
        let task=cx.background_executor().spawn(async move{
            let (names,changed)=db.write(|tx|{let saved:Option<String>=tx.query_row("SELECT (SELECT payload_json FROM app_kv_domains WHERE domain=?)",[KEY],|r|r.get(0))?;
                let mut names:Vec<String>=serde_json::from_str(saved.as_deref().unwrap_or("[]"))?;let exists=names.iter().any(|n|n.eq_ignore_ascii_case(&name));let changed=add!=exists;
                if changed{if add{names.push(name.clone())}else{names.retain(|n|!n.eq_ignore_ascii_case(&name))}
                    tx.execute("INSERT INTO app_kv_domains(domain,revision,payload_json,updated_at) VALUES(?1,1,?2,?3) ON CONFLICT(domain) DO UPDATE SET revision=app_kv_domains.revision+1,payload_json=excluded.payload_json,updated_at=excluded.updated_at",(KEY,serde_json::to_string(&names)?,chrono::Utc::now().timestamp_millis()))?;
                }Ok((names,changed))
            }).map_err(|e|e.to_string())?;
            let note=if add&&changed{
                let r=(||{let revision=twilight_core::twilight_db::library::get_browse_revision(&db,"genres")?;twilight_core::twilight_db::genre_store::workspace_edit(&db,&serde_json::json!({"action":"create","revision":revision,"name":name,"nameEn":name}))})();
                r.err().map(|e|format!("已添加到自定义流派；分类词典未变更：{e}"))
            }else{None};Ok::<_,String>((names,note))
        });
        cx.spawn(async move |weak, cx| {
            let out = task.await;
            let _ = weak.update(cx, |v, cx| {
                v.local_pages.update(cx, |lp, cx| {
                    lp.genre_custom_busy = false;
                    match out {
                        Ok((names, note)) => {
                            lp.custom_genres = names;
                            if close {
                                lp.genre_custom_open = false;
                                lp.genre_custom_draft.clear()
                            }
                            lp.model.curation.genre_error = note;
                        }
                        Err(e) => {
                            lp.model.curation.genre_error = Some(format!("自定义流派保存失败：{e}"))
                        }
                    }
                    cx.notify()
                });
            });
        })
        .detach();
    }
}
