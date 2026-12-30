//! An import preview has its own lifetime. Only an explicit save creates a shelf entry.
use super::*;
use crate::external_import::Signal;
impl TwilightDesktopApp {
    pub(super) fn show_importer(&mut self, target: Option<String>, cx: &mut Context<Self>) {
        if !self.is_tour_mode {
            self.external_import.update(cx, |v, cx| v.enter(target, cx));
        }
        self.dialogs_host.update(cx, |host, cx| {
            host.model.active_dialog = Some(DialogKind::ExternalPlaylistImport);
            cx.notify()
        });
    }
    pub(super) fn close_importer(&mut self, cx: &mut Context<Self>) {
        self.external_import.update(cx, |v, cx| v.leave(cx));
        self.dialogs_host.update(cx, |h, cx| {
            if h.model.active_dialog == Some(DialogKind::ExternalPlaylistImport) {
                h.model.active_dialog = None;
                cx.notify();
            }
        });
    }
    pub(super) fn close_imported_detail(&mut self, cx: &mut Context<Self>) {
        if self
            .shared
            .lock()
            .is_ok_and(|mut state| state.imported_id.take().is_some())
        {
            self.external_detail.update(cx, |v, cx| v.leave(cx));
        }
    }
    pub(super) fn import_signal(
        &mut self,
        s: Signal,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match s {
            Signal::Close => self.close_importer(cx),
            Signal::Refresh(id) => self.show_importer(Some(id), cx),
            Signal::Back => {
                // This breadcrumb is “返回歌单”, not the title bar's global Back.
                let current = self.current_history_entry(cx);
                while matches!(
                    self.history_back.last(),
                    Some(HistoryEntry::SavedPlaylist(_))
                ) {
                    self.history_back.pop();
                }
                if matches!(self.history_back.last(),Some(HistoryEntry::Page(p)) if p=="playlists")
                {
                    self.history_back.pop();
                }
                self.history_forward.push(current);
                self.navigate_to_page("playlists", cx);
            }
            Signal::Saved(id) => {
                self.close_importer(cx);
                let from_detail = self.shared.lock().is_ok_and(|g| g.imported_id.is_some());
                if self.shell.read(cx).model.active_page_id != "playlists" {
                    self.navigate_to_page("playlists", cx)
                } else {
                    self.refresh_playlist_shelf(cx)
                }
                self.open_saved_playlist(id, !from_detail, cx);
            }
            Signal::Changed => self.refresh_playlist_shelf(cx),
            Signal::Pick(members, moving, count) => {
                if self.shared.lock().is_ok_and(|state| {
                    state.imported_id.as_ref() == Some(&members.playlist_id)
                }) {
                    self.open_playlist_picker(
                        crate::playlist_picker::Input::Imported(members, moving, count), cx,
                    );
                }
            }
            Signal::Playing => {
                if let Some(r) = self.runtime.clone() {
                    self.refresh_playback(&r, cx)
                }
            }
        }
    }
}
