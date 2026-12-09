use super::*;

impl TwilightDesktopApp {
    #[cfg(feature = "visual-tests")]
    pub(crate) fn stage_import_picker_for_probe(
        &mut self,
        result: Result<Option<Vec<String>>, String>,
    ) {
        self.local_domain.curation.import_fixture_pick = Some(result);
    }

    pub(super) fn import_committed_count(&self, cx: &gpui::App) -> usize {
        self.runtime
            .as_ref()
            .and_then(|r| {
                r.app()
                    .db()
                    .read(|c| {
                        Ok(c.query_row("SELECT COUNT(*) FROM tracks", [], |r| {
                            r.get::<_, usize>(0)
                        })?)
                    })
                    .ok()
            })
            .unwrap_or_else(|| self.local_pages.read(cx).model.total_library_tracks)
    }
    fn import_form_error(&mut self, msg: String, cx: &mut Context<Self>) {
        self.dialogs_host.update(cx, |h, cx| {
            h.model.import_dialog.form_error = Some(msg);
            cx.notify();
        });
    }
    pub(super) fn pick_import_folder(&mut self, cx: &mut Context<Self>) {
        let h = &self.dialogs_host.read(cx).model;
        if h.active_dialog != Some(DialogKind::Import)
            || h.import_dialog.choosing_folder
            || h.import_dialog.scanning
        {
            return;
        }
        self.dialogs_host.update(cx, |h, cx| {
            h.model.import_dialog.choosing_folder = true;
            h.model.import_dialog.form_error = None;
            cx.notify()
        });
        #[cfg(feature = "visual-tests")]
        if let Some(result) = self.local_domain.curation.import_fixture_pick.take() {
            self.finish_import_pick(result, cx);
            return;
        }
        let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("选择本地音乐文件夹".into()),
        });
        let epoch = self.local_domain.curation.import_epoch;
        cx.spawn(async move |this, cx| {
            let result = match picker.await {
                Ok(Ok(p)) => Ok(p.map(|v| {
                    v.into_iter()
                        .map(|p| p.to_string_lossy().into_owned())
                        .collect()
                })),
                Ok(Err(e)) => Err(e.to_string()),
                Err(e) => Err(e.to_string()),
            };
            let _ = this.update(cx, |app, cx| {
                if app.local_domain.curation.import_epoch == epoch {
                    app.finish_import_pick(result, cx)
                }
            });
        })
        .detach();
    }
    pub(super) fn finish_import_pick(
        &mut self,
        result: Result<Option<Vec<String>>, String>,
        cx: &mut Context<Self>,
    ) {
        self.dialogs_host.update(cx,|h,cx|{
            if h.model.active_dialog!=Some(DialogKind::Import){return}
            let m=&mut h.model.import_dialog;m.choosing_folder=false;
            match result {
                Ok(Some(paths))=>for path in paths.into_iter().filter(|p|!p.trim().is_empty()){
                    let same=|other:&str|twilight_core::twilight_db::identity::normalize_portable_library_path(other).eq_ignore_ascii_case(&twilight_core::twilight_db::identity::normalize_portable_library_path(&path));
                    let matched=h.model.import_folders.iter().find(|v|same(v)).cloned();
                    let canonical=matched.unwrap_or_else(||{h.model.import_folders.push(path.clone());path});
                    if !m.selected_folders.contains(&canonical){m.selected_folders.push(canonical)}m.folder_selection_initialized=true;
                },
                Ok(None)=>{},Err(e)=>m.form_error=Some(format!("选择文件夹失败：{e}")),
            }cx.notify();
        });
    }
    pub(super) fn remove_import_folder(&mut self, path: &str, cx: &mut Context<Self>) {
        let m = &self.dialogs_host.read(cx).model;
        if m.active_dialog != Some(DialogKind::Import)
            || m.import_dialog.scanning
            || m.import_dialog.choosing_folder
        {
            return;
        }
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        if rt
            .app()
            .settings()
            .snapshot()
            .library_folders
            .iter()
            .any(|f| f == path)
        {
            if let Err(e) = rt
                .app()
                .update_settings(|s| s.library_folders.retain(|f| f != path))
            {
                self.import_form_error(format!("移除文件夹失败：{e}"), cx);
                return;
            }
            let _ = rt.app().scan_service().sync_exclusions();
            self.refresh_settings_projection();
        }
        self.dialogs_host.update(cx, |h, cx| {
            h.model.import_folders.retain(|f| f != path);
            h.model.import_dialog.selected_folders.retain(|f| f != path);
            h.model.import_dialog.form_error = None;
            cx.notify();
        });
    }
    pub(super) fn read_import_policy(&mut self, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let epoch = self.local_domain.curation.import_epoch;
        let job = gpui_tokio::Tokio::spawn(cx, async move { rt.requested_metadata_policy().await });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |app, cx| {
                if app.local_domain.curation.import_epoch != epoch {
                    return;
                }
                app.dialogs_host.update(cx, |h, cx| {
                    if h.model.active_dialog != Some(DialogKind::Import) {
                        return;
                    }
                    let m = &mut h.model.import_dialog;
                    m.metadata_refreshing = false;
                    match result {
                        Ok(Ok(v)) => {
                            m.available_sources = v["options"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .filter(|s| s["available"] == true)
                                .filter_map(|s| {
                                    Some((
                                        s["provider"].as_str()?.to_owned(),
                                        s["label"].as_str()?.to_owned(),
                                    ))
                                })
                                .collect();
                            m.metadata_read_failed = false;
                        }
                        _ => {
                            m.available_sources.clear();
                            m.metadata_read_failed = true;
                        }
                    }
                    cx.notify()
                });
            });
        })
        .detach();
    }
    pub(super) fn start_import_scan(&mut self, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let dm = &self.dialogs_host.read(cx).model;
        if dm.active_dialog != Some(DialogKind::Import)
            || dm.import_dialog.choosing_folder
            || rt.app().scan_service().snapshot().state.is_active()
        {
            return;
        }
        let selected = dm
            .import_dialog
            .effective_selected_folders(&dm.import_folders);
        if selected.is_empty() {
            self.import_form_error("请先选择要扫描的文件夹。".into(), cx);
            return;
        }
        let auto = dm.import_dialog.auto_enrich;
        let available = if dm.import_dialog.metadata_refreshing {
            Vec::new()
        } else {
            dm.import_dialog.available_sources.clone()
        };
        let settings = rt.app().settings().snapshot();
        if settings.music_identification.setup.as_deref() != Some("pending") {
            if let Err(e) = rt.app().update_settings(|s| {
                s.music_identification.new_imports = auto;
                if auto {
                    for (p, _) in available {
                        if s.music_identification.sources.len() < 16
                            && !s.music_identification.sources.contains(&p)
                        {
                            s.music_identification.sources.push(p)
                        }
                    }
                }
            }) {
                self.import_form_error(format!("目录检查未完成：{e}。已提交曲目保留。"), cx);
                return;
            }
        }
        match rt
            .app()
            .scan_service()
            .import_roots(selected.iter().map(PathBuf::from).collect())
        {
            Ok(id) => {
                self.local_domain.curation.pending_import = Some(id);
                let snap = rt.app().scan_service().snapshot();
                let total = self.local_pages.read(cx).model.total_library_tracks;
                self.dialogs_host.update(cx, |h, cx| {
                    h.model.import_folders=rt.app().settings().snapshot().library_folders;
                    h.model.import_dialog.selected_folders=h.model.import_folders.iter().filter(|f|selected.iter().any(|s|twilight_core::twilight_db::identity::normalize_portable_library_path(s).eq_ignore_ascii_case(&twilight_core::twilight_db::identity::normalize_portable_library_path(f)))).cloned().collect();
                    h.model.import_dialog.form_error = None;
                    apply_scan_snapshot_to_import_dialog(&snap, total, &mut h.model.import_dialog);
                    cx.notify()
                });
            }
            Err(e) => self.import_form_error(format!("目录检查未完成：{e}。已提交曲目保留。"), cx),
        }
    }
    pub(super) fn settle_import_scan(&mut self, snap: &ScanJobSnapshot, cx: &mut Context<Self>) {
        if self.local_domain.curation.pending_import != Some(snap.job_id) || snap.state.is_active()
        {
            return;
        }
        self.local_domain.curation.pending_import = None;
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        self.refresh_settings_projection();
        if matches!(
            snap.state,
            ScanJobState::Completed | ScanJobState::Cancelled
        ) {
            let roots = rt.app().settings().snapshot().library_folders;
            self.dialogs_host.update(cx,|h,cx|{
                if h.model.active_dialog==Some(DialogKind::Import){
                    let selected=h.model.import_dialog.selected_folders.clone();
                    h.model.import_folders=roots.clone();
                    h.model.import_dialog.selected_folders=roots.into_iter().filter(|root|selected.iter().any(|s|twilight_core::twilight_db::identity::normalize_portable_library_path(s).eq_ignore_ascii_case(root))).collect();
                    h.model.import_dialog.exclusions=load_exclusion_items(rt.app().db());h.model.import_dialog.exclusion_count=h.model.import_dialog.exclusions.len();cx.notify();
                }
            });
        }
    }
}
