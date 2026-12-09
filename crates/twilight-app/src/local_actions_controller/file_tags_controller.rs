//! Captured physical-file edits. The parent stays mounted in its model while the editor is shown.
use crate::app_controller::*;
use twilight_core::{
    file_tags::{self, Patch},
    maintenance::scan_duplicates,
    twilight_db::{file_tags as selection, library},
    twilight_media::duplicates::DuplicateDetectionOptions,
};
use twilight_pages::dialogs::file_tags::{Action, Model};

#[derive(Clone, Copy, Default, PartialEq)]
enum Origin {
    #[default]
    Inbox,
    TrackInfo,
    Recent,
}
#[derive(Default)]
pub(super) struct State {
    generation: u64,
    selection: Option<selection::Selection>,
    origin: Origin,
    applied: bool,
}
impl TwilightDesktopApp {
    pub(super) fn open_health_file_tags(&mut self,id:String,revision:i64,cx:&mut Context<Self>){self.open_file_tags(vec![id],revision,Origin::Inbox,cx);}
    pub(crate) fn open_recent_file_tags(&mut self, ids:Vec<String>,revision:i64,cx:&mut Context<Self>){
        self.open_file_tags(ids,revision,Origin::Recent,cx);
        cx.notify();
    }
    pub(super) fn open_file_tags_from_inbox(&mut self, cx: &mut Context<Self>) {
        let Some(view) = &self.local_domain.maintenance.files.view else {
            return;
        };
        let m = &self.dialogs_host.read(cx).model.maintenance.files;
        let mut ids = vec![];
        for index in &m.selected {
            if let Some(id) = view.items.get(*index).and_then(|r| r.track["id"].as_str())
                && !ids.iter().any(|i| i == id)
            {
                ids.push(id.to_owned());
            }
        }
        if !ids.is_empty() {
            self.open_file_tags(ids, view.library_revision, Origin::Inbox, cx);
        }
    }
    fn open_file_tags(
        &mut self,
        ids: Vec<String>,
        revision: i64,
        origin: Origin,
        cx: &mut Context<Self>,
    ) {
        if self.dialogs_host.read(cx).model.file_tags.is_some() {
            return;
        }
        let state = &mut self.local_domain.maintenance.file_tags;
        state.generation = state.generation.wrapping_add(1);
        state.selection = None;
        state.origin = origin;
        state.applied = false;
        let generation = state.generation;
        self.dialogs_host.update(cx, |h, cx| {
            h.model.file_tags = Some(Model {
                generation,
                embedded_track: origin == Origin::TrackInfo,
                local_tracks: ids.len(),
                busy: true,
                ..Default::default()
            });
            cx.notify();
        });
        self.capture_file_tag_selection(ids, revision, false, cx);
    }
    fn capture_file_tag_selection(
        &mut self,
        ids: Vec<String>,
        revision: i64,
        retry: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let generation = self.local_domain.maintenance.file_tags.generation;
        self.local_domain.maintenance.file_tags.selection = None;
        self.dialogs_host.update(cx, |h, cx| {
            if let Some(m) = &mut h.model.file_tags {
                m.busy = true;
                m.error.clear();
                m.preview = None;
                m.selection_ready = false;
            }
            cx.notify();
        });
        cx.spawn(async move |weak, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    selection::capture(rt.app().db(), &ids, revision).map_err(|e| e.to_string())
                })
                .await;
            let _ = weak.update(cx, |app, cx| {
                if app.local_domain.maintenance.file_tags.generation != generation
                    || app.dialogs_host.read(cx).model.file_tags.is_none()
                {
                    return;
                }
                match result {
                    Ok(selected) => {
                        app.dialogs_host.update(cx, |h, cx| {
                            let m = h.model.file_tags.as_mut().unwrap();
                            m.busy = false;
                            m.local_tracks = selected.local_tracks;
                            m.files = selected.files.clone();
                            m.selection_ready = true;
                            if !retry && let [file] = selected.files.as_slice() {
                                let value =
                                    |key| file.before[key].as_str().unwrap_or("").to_owned();
                                m.form = Patch {
                                    title: value("title"),
                                    artist: value("artist"),
                                    album: value("album"),
                                    album_artist: value("albumArtist"),
                                    genre: value("genre"),
                                    ..Default::default()
                                };
                            }
                            if retry {
                                m.preview = Some(m.form.clone());
                                m.preview_page = 0;
                            }
                            cx.notify();
                        });
                        app.local_domain.maintenance.file_tags.selection = Some(selected);
                    }
                    Err(error) => app.dialogs_host.update(cx, |h, cx| {
                        let m = h.model.file_tags.as_mut().unwrap();
                        m.busy = false;
                        m.error = error;
                        cx.notify();
                    }),
                }
            });
        })
        .detach();
    }
    pub(crate) fn handle_file_tags(&mut self, action: Action, cx: &mut Context<Self>) {
        if matches!(action, Action::OpenTrackInfo) {
            let h = self.dialogs_host.read(cx);
            if h.model.active_dialog != Some(DialogKind::TrackInfo) {
                return;
            }
            let id = h.model.track_info.recording.selection.track.clone();
            let Some(rt) = &self.runtime else { return };
            match library::get_browse_revision(rt.app().db(), "library") {
                Ok(revision) => self.open_file_tags(vec![id], revision, Origin::TrackInfo, cx),
                Err(e) => self.dialogs_host.update(cx, |h, cx| {
                    h.model.track_info.error = e.to_string();
                    cx.notify();
                }),
            }
            return;
        }
        let Some(m) = &self.dialogs_host.read(cx).model.file_tags else {
            return;
        };
        if m.busy {
            return;
        }
        match action {
            Action::Close => {
                let state = &mut self.local_domain.maintenance.file_tags;
                state.generation = state.generation.wrapping_add(1);
                state.selection = None;
                let reload = state.applied && state.origin == Origin::Inbox;
                let recent = state.applied && state.origin == Origin::Recent;
                self.dialogs_host.update(cx, |h, cx| {
                    h.model.file_tags = None;
                    cx.notify();
                });
                if reload {
                    self.load_inbox_files(false, cx);
                }
                if recent {self.provider_library.update(cx,|lib,cx|lib.refresh_recent(cx));}
                cx.notify();
            }
            Action::Field(key, value) => self.dialogs_host.update(cx, |h, cx| {
                let m = h.model.file_tags.as_mut().unwrap();
                let target = match key {
                    "title" => &mut m.form.title,
                    "artist" => &mut m.form.artist,
                    "album" => &mut m.form.album,
                    "albumArtist" => &mut m.form.album_artist,
                    "genre" => &mut m.form.genre,
                    "track" => &mut m.form.track,
                    "disc" => &mut m.form.disc,
                    "year" => &mut m.form.year,
                    _ => return,
                };
                *target = value.chars().take(1024).collect();
                m.preview = None;
                cx.notify();
            }),
            Action::Cover => self.pick_file_tag_cover(cx),
            Action::Preview(retry) => {
                let invalid = [&m.form.track, &m.form.disc, &m.form.year].iter().any(|v| {
                    !v.trim().is_empty()
                        && !v
                            .trim()
                            .parse::<u32>()
                            .is_ok_and(|n| (1..=9999).contains(&n))
                });
                if invalid {
                    self.dialogs_host.update(cx, |h, cx| {
                        h.model.file_tags.as_mut().unwrap().error =
                            "曲目号、碟号与年份应为 1 至 9999 的整数".into();
                        cx.notify();
                    });
                    return;
                }
                if m.form.values().is_empty() || !m.cover_error.is_empty() {
                    return;
                }
                if retry {
                    let ids = m
                        .receipt
                        .rows
                        .iter()
                        .filter(|r| r.status != "success")
                        .filter_map(|r| r.id.clone())
                        .collect::<Vec<_>>();
                    let revision = self
                        .runtime
                        .as_ref()
                        .and_then(|r| library::get_browse_revision(r.app().db(), "library").ok());
                    if let Some(revision) = revision {
                        self.capture_file_tag_selection(ids, revision, true, cx);
                    }
                } else if self.local_domain.maintenance.file_tags.selection.is_some() {
                    self.dialogs_host.update(cx, |h, cx| {
                        let m = h.model.file_tags.as_mut().unwrap();
                        m.preview = Some(m.form.clone());
                        m.preview_page = 0;
                        m.error.clear();
                        cx.notify();
                    });
                }
            }
            Action::Write | Action::Restore => {
                self.run_file_tag_operation(matches!(action, Action::Restore), cx)
            }
            Action::Detect => self.detect_file_tag_duplicates(cx),
            Action::View(duplicates) => {
                let start = duplicates && m.duplicates.is_none();
                self.dialogs_host.update(cx, |h, cx| {
                    h.model.file_tags.as_mut().unwrap().duplicates_view = duplicates;
                    cx.notify();
                });
                if start {
                    self.detect_file_tag_duplicates(cx);
                }
            }
            Action::PreviewPage(page) => self.dialogs_host.update(cx, |h, cx| {
                let m = h.model.file_tags.as_mut().unwrap();
                m.preview_page = page.min(m.files.len().saturating_sub(1) / 50);
                cx.notify();
            }),
            Action::ResultsPage(page) => self.dialogs_host.update(cx, |h, cx| {
                let m = h.model.file_tags.as_mut().unwrap();
                m.results_page = page.min(m.receipt.rows.len().saturating_sub(1) / 50);
                cx.notify();
            }),
            Action::ToggleResults => self.dialogs_host.update(cx, |h, cx| {
                let m = h.model.file_tags.as_mut().unwrap();
                m.results_open = !m.results_open;
                cx.notify();
            }),
            Action::DuplicateGroup(group) => self.dialogs_host.update(cx, |h, cx| {
                let m = h.model.file_tags.as_mut().unwrap();
                m.duplicate_group = group.min(
                    m.duplicates
                        .as_ref()
                        .map_or(0, |d| d.groups.len().saturating_sub(1)),
                );
                m.duplicate_page = 0;
                cx.notify();
            }),
            Action::DuplicatePage(page) => self.dialogs_host.update(cx, |h, cx| {
                let m = h.model.file_tags.as_mut().unwrap();
                let len = m
                    .duplicates
                    .as_ref()
                    .and_then(|d| d.groups.get(m.duplicate_group))
                    .map_or(0, |g| g.items.len());
                m.duplicate_page = page.min(len.saturating_sub(1) / 50);
                cx.notify();
            }),
            Action::OpenTrackInfo => {}
        }
    }
    fn pick_file_tag_cover(&mut self, cx: &mut Context<Self>) {
        let generation = self.local_domain.maintenance.file_tags.generation;
        let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("选择标签封面（PNG 或 JPEG）".into()),
        });
        cx.spawn(async move |weak, cx| {
            let result = match picker.await {
                Ok(Ok(Some(paths))) => {
                    cx.background_executor()
                        .spawn(async move {
                            use std::io::Read;
                            let Some(path) = paths.first() else {
                                return Ok(None);
                            };
                            let name = path
                                .file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned();
                            let ext = path
                                .extension()
                                .and_then(|s| s.to_str())
                                .unwrap_or("")
                                .to_ascii_lowercase();
                            let mime = match ext.as_str() {
                                "png" => "image/png",
                                "jpg" | "jpeg" => "image/jpeg",
                                _ => return Err("封面只支持 PNG 或 JPEG 图片".into()),
                            };
                            let mut bytes = vec![];
                            std::fs::File::open(path)
                                .map_err(|e| e.to_string())?
                                .take(8 * 1024 * 1024 + 1)
                                .read_to_end(&mut bytes)
                                .map_err(|e| e.to_string())?;
                            if bytes.len() > 8 * 1024 * 1024 {
                                return Err("封面不能超过 8 MiB".into());
                            }
                            twilight_core::twilight_media::tag_writer::validate_cover_image(
                                &bytes,
                                Some(mime),
                            )
                            .map_err(|e| e.to_string())?;
                            Ok::<_, String>(Some((name, bytes)))
                        })
                        .await
                }
                Ok(Ok(None)) => Ok(None),
                _ => Err("无法打开文件选择器".to_string()),
            };
            let _ = weak.update(cx, |app, cx| {
                if app.local_domain.maintenance.file_tags.generation != generation {
                    return;
                }
                app.dialogs_host.update(cx, |h, cx| {
                    let Some(m) = &mut h.model.file_tags else {
                        return;
                    };
                    match result {
                        Ok(Some(cover)) => {
                            m.form.cover = Some(cover);
                            m.cover_error.clear();
                            m.preview = None;
                        }
                        Ok(None) => {}
                        Err(error) => {
                            m.form.cover = None;
                            m.cover_error = error;
                            m.preview = None;
                        }
                    }
                    cx.notify();
                });
            });
        })
        .detach();
    }
    fn run_file_tag_operation(&mut self, restore: bool, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let Some(m) = &self.dialogs_host.read(cx).model.file_tags else {
            return;
        };
        let selection = self.local_domain.maintenance.file_tags.selection.clone();
        let patch = m.preview.clone();
        if !restore && (selection.is_none() || patch.is_none()) {
            return;
        }
        let generation = self.local_domain.maintenance.file_tags.generation;
        self.dialogs_host.update(cx, |h, cx| {
            let m = h.model.file_tags.as_mut().unwrap();
            m.busy = true;
            m.error.clear();
            cx.notify();
        });
        cx.spawn(async move |weak, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    if restore {
                        file_tags::restore(rt.app().clone())
                    } else {
                        file_tags::write(rt.app().clone(), selection.unwrap(), patch.unwrap())
                    }
                    .map_err(|e| e.to_string())
                })
                .await;
            let _ = weak.update(cx, |app, cx| {
                if app.local_domain.maintenance.file_tags.generation != generation {
                    return;
                }
                let success = result
                    .as_ref()
                    .is_ok_and(|r| r.rows.iter().any(|r| r.status == "success"));
                if !restore {
                    app.local_domain.maintenance.file_tags.selection = None;
                }
                app.dialogs_host.update(cx, |h, cx| {
                    let Some(m) = &mut h.model.file_tags else {
                        return;
                    };
                    m.busy = false;
                    m.preview = None;
                    if !restore {
                        m.selection_ready = false;
                    }
                    match result {
                        Ok(receipt) => {
                            m.receipt = receipt;
                            m.results_page = 0;
                            if !restore {
                                m.selection_ready = false;
                            }
                        }
                        Err(error) => m.error = error,
                    }
                    cx.notify();
                });
                if success {
                    app.local_domain.maintenance.file_tags.applied = true;
                    app.dialogs_host.update(cx, |h, cx| {
                        h.model.maintenance.files.notice =
                            "已显示逐文件结果；封面与其他文件标签可通过显式后台重扫刷新。".into();
                        cx.notify();
                    });
                    app.refresh_library_preserving_selection(cx);
                    if app.local_domain.maintenance.file_tags.origin == Origin::TrackInfo {
                        app.open_track_metadata(cx);
                    }
                }
            });
        })
        .detach();
    }
    fn detect_file_tag_duplicates(&mut self, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let generation = self.local_domain.maintenance.file_tags.generation;
        self.dialogs_host.update(cx, |h, cx| {
            let m = h.model.file_tags.as_mut().unwrap();
            m.busy = true;
            m.duplicate_error.clear();
            cx.notify();
        });
        cx.spawn(async move |weak, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let revision = library::get_browse_revision(rt.app().db(), "library")
                        .map_err(|e| e.to_string())?;
                    let result = scan_duplicates(rt.app(), DuplicateDetectionOptions::default())
                        .map_err(|e| e.to_string())?;
                    if library::get_browse_revision(rt.app().db(), "library")
                        .map_err(|e| e.to_string())?
                        != revision
                    {
                        return Err("音乐库已变化，请重新检查重复项".into());
                    }
                    Ok(result.result)
                })
                .await;
            let _ = weak.update(cx, |app, cx| {
                if app.local_domain.maintenance.file_tags.generation != generation {
                    return;
                }
                app.dialogs_host.update(cx, |h, cx| {
                    let Some(m) = &mut h.model.file_tags else {
                        return;
                    };
                    m.busy = false;
                    match result {
                        Ok(duplicates) => {
                            m.duplicates = Some(duplicates);
                            m.duplicate_group = 0;
                            m.duplicate_page = 0;
                        }
                        Err(error) => m.duplicate_error = error,
                    }
                    cx.notify();
                });
            });
        })
        .detach();
    }
}
