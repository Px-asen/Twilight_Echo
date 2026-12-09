//! Personal album text and provider preference. Drafts keep the receipt they began with.
use super::*;
use twilight_core::twilight_db::personal_artwork::{ArtworkEdit, Bitmap};
fn read_selected_artwork(path: &std::path::Path) -> Result<Bitmap, String> {
    use std::io::Read;
    use twilight_core::twilight_db::personal_artwork::{FILE_TYPE_ERROR, MAX_BYTES};
    let mime = match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "png" => "image/png",
        "jpg" | "jpeg" | "jpe" | "jfif" => "image/jpeg",
        "webp" => "image/webp",
        _ => return Err(FILE_TYPE_ERROR.into()),
    };
    let file = std::fs::File::open(path).map_err(|_| "无法读取图片，请重新选择")?;
    let meta = file.metadata().map_err(|_| "无法读取图片，请重新选择")?;
    if !meta.is_file() || !(1..=MAX_BYTES as u64).contains(&meta.len()) {
        return Err(FILE_TYPE_ERROR.into());
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "无法读取图片，请重新选择")?;
    if bytes.len() as u64 != meta.len() {
        return Err("图片已变化，请重新选择".into());
    }
    Bitmap::decode(&bytes, mime).map_err(str::to_owned)
}
impl TwilightDesktopApp {
    pub(super) fn release_metadata(
        &mut self,
        i: twilight_pages::album_rating::MetadataIntent,
        cx: &mut Context<Self>,
    ) {
        use twilight_core::twilight_db::album_browse::metadata::Edit;
        use twilight_pages::album_rating::MetadataIntent as A;
        let m = &mut self.release.model;
        if m.editor.saving || m.source_editor.saving {
            return;
        }
        if matches!(i, A::Refresh) {
            let q = self.release_query(true);
            self.read_release(q, cx);
            return;
        }
        let provider = m.tab == Tab::Curation;
        let e = if provider {
            &mut m.source_editor
        } else {
            &mut m.editor
        };
        let ready = !m.blocked && !m.busy;
        match i {
            A::PickArtwork
                if provider
                    && ready
                    && !e.reading
                    && matches!(e.edit, None | Some(Edit::Artwork(ArtworkEdit::Value(_)))) =>
            {
                let Some(d) = &m.metadata else { return };
                if e.edit.is_none() {
                    e.entity = d.entity.clone();
                    e.revision = d.revision;
                    e.display_language = d.language.clone();
                    e.review = false;
                }
                let entity = e.entity.clone();
                e.reading = true;
                e.return_focus = false;
                self.release.artwork_read += 1;
                let request = self.release.artwork_read;
                let picker = cx.prompt_for_filtered_paths(
                    gpui::PathPromptOptions {
                        files: true,
                        directories: false,
                        multiple: false,
                        prompt: Some("打开".into()),
                    },
                    (
                        "静态图片 (PNG、JPEG、WebP)",
                        "*.png;*.jpg;*.jpeg;*.jfif;*.jpe;*.webp",
                    ),
                );
                let events = self.event_queue.clone();
                gpui_tokio::Tokio::spawn(cx, async move {
                    let result = async {
                        let paths = picker
                            .await
                            .map_err(|e| e.to_string())?
                            .map_err(|e| e.to_string())?;
                        let Some(path) = paths.and_then(|mut p| p.pop()) else {
                            return Ok(None);
                        };
                        tokio::task::spawn_blocking(move || read_selected_artwork(&path))
                            .await
                            .map_err(|e| e.to_string())?
                            .map(Some)
                    }
                    .await;
                    push_event(
                        &events,
                        AppEvent::Release(Box::new(Event::ArtworkPicked(request, entity, result))),
                    );
                })
                .detach();
            }
            A::Link(url) if ready => {
                let Some(d) = &m.metadata else { return };
                let credits = d
                    .facts
                    .iter()
                    .map(|f| &f.attribution)
                    .chain(d.introduction.iter().filter_map(|p| p.attribution.as_ref()));
                if credits
                    .into_iter()
                    .any(|c| url == c.url || url == c.license_url)
                    && let Ok(link) =
                        twilight_core::twilight_network::adapters::validate_http_url(&url, true)
                {
                    cx.open_url(link.as_str());
                }
                return;
            }
            A::Begin(edit) if ready => {
                if e.reading
                    || matches!(edit, Edit::Provider(_) | Edit::Artwork(_)) != provider
                    || matches!(edit, Edit::Artwork(ArtworkEdit::Value(_)))
                {
                    return;
                }
                let Some(d) = &m.metadata else { return };
                if let Edit::Provider(Some(p)) = &edit
                    && !d.providers.contains(p)
                    && Some(p) != d.preferred.as_ref()
                {
                    return;
                }
                if matches!(edit, Edit::Artwork(ArtworkEdit::Reset)) && m.artwork_mode.is_none() {
                    return;
                }
                if matches!(edit, Edit::Reset) && d.manual.is_none() {
                    return;
                }
                let language = d
                    .manual
                    .as_ref()
                    .map_or(&d.language, |m| &m.language)
                    .clone();
                let edit = match edit {
                    Edit::Value { .. } => Edit::Value {
                        value: d
                            .manual
                            .as_ref()
                            .filter(|m| m.mode == "value")
                            .map(|m| m.value.clone())
                            .unwrap_or_default(),
                        language,
                    },
                    Edit::Clear { .. } => Edit::Clear { language },
                    e => e,
                };
                e.focus_serial += 1;
                e.return_focus = false;
                e.edit = Some(edit);
                e.entity = d.entity.clone();
                e.revision = d.revision;
                e.display_language = d.language.clone();
                e.notice.clear();
                e.review = false;
                e.languages = false;
                e.providers = false;
                e.error.clear();
            }
            A::Text(v) => {
                if let Some(Edit::Value { value, .. }) = &mut e.edit
                    && !v.contains('\0')
                    && v.encode_utf16().count() <= 20000
                {
                    *value = v;
                    e.error.clear()
                } else {
                    return;
                }
            }
            A::Languages(on) => e.languages = on,
            A::Language(v) if ["zh-Hans", "zh-Hant", "en"].contains(&v.as_str()) => {
                if let Some(Edit::Value { language, .. }) = &mut e.edit {
                    *language = v;
                    e.languages = false;
                } else {
                    return;
                }
            }
            A::Providers(on) if ready => e.providers = on,
            A::Expand(on) => e.expanded = on,
            A::Cancel => {
                if provider {
                    self.release.artwork_read += 1;
                }
                let seq = e.focus_serial + 1;
                let artwork = matches!(e.edit, Some(Edit::Artwork(_)));
                *e = Default::default();
                e.return_to_artwork = artwork;
                e.focus_serial = seq;
                e.return_focus = true;
            }
            A::Review if ready && !e.reading => {
                let Some(d) = &m.metadata else { return };
                if d.entity != e.entity {
                    return;
                }
                e.revision = d.revision;
                e.review = false;
                e.error.clear();
            }
            A::Submit if ready && e.valid() && !e.review => {
                let (Some(d), Some(p), Some(edit), Some(rt)) = (
                    &m.metadata,
                    &m.subject_token,
                    e.edit.clone(),
                    self.runtime.clone(),
                ) else {
                    return;
                };
                if e.entity != d.entity || e.revision != d.revision {
                    return;
                }
                let (id, parent, token, revision) =
                    (d.entity.clone(), d.entity.clone(), p.clone(), e.revision);
                e.saving = true;
                e.error.clear();
                e.notice.clear();
                let job = self.release.advance();
                let events = self.event_queue.clone();
                gpui_tokio::Tokio::spawn(cx, async move {
                    let r: Result<(), String> = async {
                        rt.sync_album_provider_contexts()
                            .await
                            .map_err(|e| e.to_string())?;
                        tokio::task::spawn_blocking(move || {
                            rt.app()
                                .album_browser()
                                .change_metadata(&parent, &id, &token, revision, &edit)
                        })
                        .await
                        .map_err(|e| e.to_string())?
                        .map_err(|e| e.to_string())
                    }
                    .await;
                    push_event(
                        &events,
                        AppEvent::Release(Box::new(Event::MetadataWritten(job, provider, r))),
                    );
                })
                .detach();
            }
            _ => return,
        }
        self.publish_release(cx)
    }
}

impl TwilightDesktopApp {
    pub(in crate::app_controller) fn expire_displayed_metadata(&mut self, cx: &mut Context<Self>) {
        let now = now_epoch_ms();
        if self
            .album_preview
            .token
            .as_ref()
            .and_then(|t| t.expires_at)
            .is_some_and(|e| e <= now)
        {
            self.album_preview.token = None;
            self.local_pages.update(cx, |v, cx| {
                if v.model.album_metadata.take().is_some() {
                    cx.notify();
                }
            });
        }
        let m = &mut self.release.model;
        if m.metadata.is_some()
            && m.subject_token
                .as_ref()
                .and_then(|t| t.expires_at)
                .is_some_and(|t| t <= now)
        {
            m.metadata = None;
            self.publish_release(cx);
        }
    }
    pub(in crate::app_controller) fn retry_preview(&mut self, cx: &mut Context<Self>) {
        self.set_preview_subject(
            self.album_preview.requested.clone(),
            self.album_preview.offset,
            cx,
        );
    }
    pub(in crate::app_controller) fn set_preview_subject(
        &mut self,
        id: Option<String>,
        offset: usize,
        cx: &mut Context<Self>,
    ) {
        self.album_preview.job += 1;
        self.album_preview.pending = false;
        self.album_preview.token = None;
        self.album_preview.failed = false;
        self.album_preview.requested = id;
        self.album_preview.offset = offset;
        self.observe_album_preview(cx);
    }
    pub(in crate::app_controller) fn observe_album_preview(&mut self, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let v = &self.local_pages.read(cx).model;
        let key = v
            .album_rating
            .as_ref()
            .filter(|_| v.detail_section == LibraryDetailSection::AlbumDetail)
            .map(|r| (r.album_id.clone(), metadata_language(&rt)));
        if self.album_preview.key != key {
            self.album_preview.job += 1;
            self.album_preview.key = key.clone();
            self.album_preview.project = false;
            self.album_preview.base_release = None;
            self.album_preview.base_offset = 0;
            self.album_preview.failed = false;
            self.album_preview.requested = None;
            self.album_preview.offset = 0;
            self.album_preview.token = None;
            self.album_preview.pending = false;
            self.local_pages.update(cx, |v, cx| {
                let changed = v.model.album_metadata.take().is_some()
                    | v.model.album_metadata_error.take().is_some();
                if changed {
                    cx.notify()
                }
            });
        }
        let Some((album, lang)) = key else {
            return;
        };
        if self.album_preview.pending || self.album_preview.failed {
            return;
        }
        self.album_preview.pending = true;
        let job = self.album_preview.job;
        let prior = self.album_preview.token.clone();
        let requested = self.album_preview.requested.clone();
        let offset = self.album_preview.offset;
        let project = self.album_preview.project;
        let base = self.album_preview.base_release.clone();
        let base_offset = self.album_preview.base_offset;
        let bus = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let r = async {
                rt.sync_album_provider_contexts()
                    .await
                    .map_err(|e| e.to_string())?;
                tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
                    let b = rt.app().album_browser();
                    if prior.as_ref().is_some_and(|t| b.observe_display(t).is_ok()) {
                        return Ok(None);
                    }
                    let (rev, item) = rt.local_album_members(&album)?;
                    let (token, subjects) = b.subjects(&item.members, project, offset, None)?;
                    if rev != token.content_revision {
                        return Err(anyhow::anyhow!("曲库已变化"));
                    }
                    let selected = subjects.select(requested.as_deref());
                    let detail = selected
                        .map(|s| {
                            b.metadata_view(
                                &s.id,
                                &s.id,
                                &lang,
                                &token,
                                !project && subjects.projects == 1,
                            )
                        })
                        .transpose()?;
                    let entity = selected.map_or_else(String::new, |s| s.id.clone());
                    let release = if project {
                        if let Some(id) = base
                            && b.subjects(&item.members, false, base_offset, Some(&token))?
                                .1
                                .items
                                .iter()
                                .any(|s| s.id == id)
                        {
                            Some(id)
                        } else {
                            None
                        }
                    } else {
                        (!entity.is_empty()).then(|| entity.clone())
                    };
                    let has_release = release.is_some();
                    let rating_subject = if let Some(id) = release {
                        let p = b.browse(&id, 0, 1, Some(&token))?;
                        p.current_release.map(|r| (id, r.id, r.entity_id))
                    } else {
                        None
                    };
                    let date = b.collection_date(&subjects.date_ids, &token)?;
                    let expires = token.expires_at;
                    Ok(Some(Box::new((
                        token,
                        AlbumPreview {
                            project,
                            has_release,
                            rating_subject,
                            album,
                            entity,
                            detail,
                            date,
                            expires,
                            subjects,
                        },
                    ))))
                })
                .await
                .map_err(|e| e.to_string())?
                .map_err(|e| e.to_string())
            }
            .await;
            push_event(&bus, AppEvent::Release(Box::new(Event::Preview(job, r))));
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn delayed_album_preview_cannot_rebind_a_new_album_header() {
        let mut state = PreviewState {
            key: Some(("old".into(), "en".into())),
            requested: Some("old-entity".into()),
            pending: true,
            project: true,
            ..Default::default()
        };
        let submitted = state.job;
        state.leave_album();
        assert_ne!(state.job, submitted);
        assert!(
            state.key.is_none() && state.requested.is_none() && !state.project && !state.pending
        );
    }
}
