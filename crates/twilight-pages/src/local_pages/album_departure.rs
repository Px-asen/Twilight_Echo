//! Source Vue removes the album Teleport before cloning its outgoing SongList.
use super::*;
use gpui::{App, IntoElement, Window};
use std::rc::Rc;
use twilight_ui::{
    audit::NativeUiAudit, content_switch::DeparturePresentation, native_style_scope,
};

pub(super) struct AlbumDepartureData {
    model: LocalPagesViewModel,
    rows: Option<LibraryRowsSource>,
    selection: SelectionLeaseManager,
}
impl AlbumDepartureData {
    fn matches(&self, view: &LocalPagesView) -> bool {
        let a = &self.model;
        let b = &view.model;
        macro_rules! same { ($($field:ident),*) => { true $(&& a.$field == b.$field)* }; }
        same!(
            theme_mode,
            preset_id,
            viewport_width_px,
            content_revision,
            history_revision,
            selected_album,
            album_view,
            album_all_favorited,
            album_action_pending,
            album_action_message,
            album_action_error,
            album_detail_facts,
            album_rating,
            album_metadata,
            album_metadata_error,
            search_query,
            active_track_id,
            sort_label
        ) && self.selection == view.selection
            && a.curation.active_letter == b.curation.active_letter
            && match (&self.rows, &view.library_rows) {
                (Some(a), Some(b)) => a.total == b.total && Arc::ptr_eq(&a.read, &b.read),
                (None, None) => a.tracks.len() == b.tracks.len(),
                _ => false,
            }
    }
    fn retain(view: &LocalPagesView) -> Self {
        let v = &view.model;
        let mut model = LocalPagesViewModel {
            route: LocalPageRoute::SongList,
            song_display_mode: SongListDisplayMode::Table,
            detail_section: LibraryDetailSection::AlbumDetail,
            theme_mode: v.theme_mode,
            preset_id: v.preset_id,
            viewport_width_px: v.viewport_width_px,
            content_revision: v.content_revision,
            history_revision: v.history_revision,
            selected_album: v.selected_album.clone(),
            album_view: v.album_view.clone(),
            album_all_favorited: v.album_all_favorited,
            album_action_pending: v.album_action_pending,
            album_action_message: v.album_action_message.clone(),
            album_action_error: v.album_action_error,
            album_detail_facts: v.album_detail_facts.clone(),
            album_rating: v.album_rating.clone(),
            album_metadata: v.album_metadata.clone(),
            album_metadata_error: v.album_metadata_error.clone(),
            search_query: v.search_query.clone(),
            active_track_id: v.active_track_id.clone(),
            sort_label: v.sort_label.clone(),
            ..Default::default()
        };
        // The database source already owns a versioned virtual query. Never
        // copy the whole library or materialize a second page while it is live.
        if view.library_rows.is_none() {
            model.tracks = v.tracks.clone();
        }
        model.curation.active_letter = v.curation.active_letter;
        Self {
            model,
            rows: view.library_rows.clone(),
            selection: view.selection.clone(),
        }
    }
}

impl LocalPagesView {
    pub fn album_departure_presentation(
        &self,
        active: bool,
        window: &Window,
        cx: &App,
    ) -> Option<DeparturePresentation> {
        if !active
            || self.appearance_preview
            || self.album_unmounted
            || self.model.route != LocalPageRoute::SongList
            || self.model.detail_section != LibraryDetailSection::AlbumDetail
            || self.model.selected_album.is_none()
        {
            self.album_departure.borrow_mut().take();
            return None;
        }
        let mut cached = self.album_departure.borrow_mut();
        if cached.as_ref().is_none_or(|data| !data.matches(self)) {
            *cached = Some(Rc::new(AlbumDepartureData::retain(self)));
        }
        let data = cached.as_ref().unwrap().clone();
        let offset = self.table_scroll.0.borrow().base_handle.offset();
        let context = native_style_scope::current(window, cx);
        let people = self.people_search.clone();
        Some(DeparturePresentation {
            name: "album-unmounted",
            capture: Box::new(move |bounds, root_removed, w, cx| {
                let previous = cx
                    .try_global::<NativeUiAudit>()
                    .map(|_| ())
                    .map(|_| cx.remove_global::<NativeUiAudit>());
                if previous.is_some() {
                    cx.set_global(NativeUiAudit::default());
                }
                let detached_people = people.as_ref().map(|panel| {
                    let copy = panel.update(cx, |panel, cx| {
                        panel.detached(gpui::ScrollHandle::new(), cx)
                    });
                    cx.new(|_| copy)
                });
                let sample = data
                    .rows
                    .as_ref()
                    .and_then(|rows| rows.sample.as_ref())
                    .and_then(|sample| sample.lock().ok().map(|value| value.clone()));
                let detached = cx.new(|_| {
                    let mut page =
                        LocalPagesView::new(data.model.clone(), LocalPagesActions::default());
                    page.album_unmounted = true;
                    page.album_root_removed = root_removed;
                    page.library_rows = data.rows.clone();
                    page.selection = data.selection.clone();
                    page.table_scroll.0.borrow().base_handle.set_offset(offset);
                    page
                });
                if let Some(people) = detached_people {
                    let scroll = detached
                        .read(cx)
                        .table_scroll
                        .0
                        .borrow()
                        .base_handle
                        .clone();
                    people.update(cx, |panel, _| panel.host_scroll = scroll);
                    detached.update(cx, |page, _| page.people_search = Some(people));
                }
                let checked = previous.is_some();
                let image = native_style_scope::with_isolated_layout(context, w, cx, |w, cx| {
                    if checked {
                        w.snapshot_element_checked(bounds, cx, |_, _| {
                            detached.clone().into_any_element()
                        })
                    } else {
                        w.snapshot_element(bounds, cx, |_, _| detached.clone().into_any_element())
                    }
                });
                if let Some(value) = sample
                    && let Some(sample) = data.rows.as_ref().and_then(|rows| rows.sample.as_ref())
                    && let Ok(mut sample) = sample.lock()
                {
                    *sample = value;
                }
                let after = detached
                    .read(cx)
                    .table_scroll
                    .0
                    .borrow()
                    .base_handle
                    .offset();
                let projection = previous.map(|previous| {
                let audit = cx.remove_global::<NativeUiAudit>();
                let geometry = |name: &str| audit.elements.get(name).and_then(|v| v.first()).copied();
                let value = serde_json::json!({
                    "metadataUnmounted":true, "rootRemoved":root_removed, "inputIsolationVerified":checked,
                    "scrollBefore":-offset.y.as_f32(), "scrollAfter":-after.y.as_f32(),
                    "overviewBody":geometry("album-box-album-overview-body"),
                    "links":geometry("album-box-album-overview-links"),
                    "tracks":geometry("album-departure-tracks"),
                    "rows":audit.elements.iter().filter(|(id,_)|id.starts_with("library-row-")).collect::<std::collections::BTreeMap<_,_>>(),
                });
                cx.set_global(previous);
                value
            });
                (image, projection)
            }),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retained_album_keeps_its_query_and_does_not_copy_unrelated_pages() {
        let mut view =
            LocalPagesView::new(LocalPagesViewModel::default(), LocalPagesActions::default());
        view.model.search_query = "piano".into();
        view.model.content_revision = 9;
        view.model.album_view.sort_direction =
            twilight_core::twilight_db::library::SortDirection::Desc;
        let data = AlbumDepartureData::retain(&view);
        assert_eq!(data.model.search_query, "piano");
        assert_eq!(data.model.album_view, view.model.album_view);
        assert!(data.matches(&view));
        view.model.content_revision += 1;
        assert!(!data.matches(&view));
        assert!(data.model.home_shelves == Default::default());
    }

    #[test]
    fn retained_database_source_is_shared_and_old_selection_survives_navigation() {
        let mut view =
            LocalPagesView::new(LocalPagesViewModel::default(), LocalPagesActions::default());
        view.library_rows = Some(LibraryRowsSource {
            total: 100_000,
            sample: None,
            read_render: None,
            read: Arc::new(|_| Ok(Vec::new())),
        });
        view.selection = SelectionLeaseManager::new(100_000, 7, 2);
        view.selection.select_single(1234);
        let data = AlbumDepartureData::retain(&view);
        assert!(data.model.tracks.is_empty());
        assert!(Arc::ptr_eq(
            &data.rows.as_ref().unwrap().read,
            &view.library_rows.as_ref().unwrap().read
        ));
        view.selection.clear();
        view.library_rows = None;
        assert!(data.selection.is_selected(1234));
        assert_eq!(data.rows.as_ref().unwrap().total, 100_000);
        assert!(!data.matches(&view));
    }
}
