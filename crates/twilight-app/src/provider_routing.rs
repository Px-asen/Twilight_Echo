//! Production streaming pages share transport and navigation; touring keeps its canned scenes.
use super::*;
use crate::{cloud_library, discovery_pages, provider_accounts};

impl TwilightDesktopApp {
    pub(super) fn enter_provider_route(&mut self, id: &str, origin: Option<(String, serde_json::Value)>, cx: &mut Context<Self>) {
        self.provider_library.update(cx, |v, cx| {
            if let Some((provider, playlist)) = origin {
                v.return_to_playlist(provider, playlist, cx)
            } else if id == "library" {
                v.enter(cx)
            } else if id == "recent" {
                v.enter_recent(cx)
            } else {
                v.leave()
            }
        });
        self.discovery_pages.update(cx, |v, cx| {
            if matches!(id, "streaming-home" | "discover") {
                v.enter(id, cx)
            } else {
                v.leave(cx)
            }
        });
        self.cloud_library.update(cx, |v, cx| {
            if id == "cloud" {
                v.enter(cx)
            } else {
                v.leave(cx)
            }
        });
    }
    pub(super) fn accounts_open(&self) -> bool {
        self.shared.lock().is_ok_and(|s| s.accounts_open)
    }
    pub(super) fn show_accounts(
        &mut self,
        id: Option<String>,
        title: bool,
        cx: &mut Context<Self>,
    ) {
        if self.is_tour_mode {
            self.navigate_page_root("login", true, cx);
            return;
        }
        self.dismiss_track_context(cx);
        if let Ok(mut g) = self.shared.lock() {
            g.accounts_open = true;
        }
        self.provider_accounts.update(cx, |a, cx| {
            if title {
                a.enter_title(cx)
            } else {
                a.enter(id, false, cx)
            }
        });
        self.sync_shell_chrome(cx);
    }
    pub(super) fn close_accounts(&mut self, cx: &mut Context<Self>) {
        if !self.accounts_open() {
            return;
        }
        let changed = self.provider_accounts.read(cx).auth_changed();
        self.provider_accounts.update(cx, |a, cx| a.leave(cx));
        if let Ok(mut g) = self.shared.lock() {
            g.accounts_open = false
        }
        if changed {
            self.refresh_account_page(cx);
        }
        self.sync_shell_chrome(cx);
    }
    fn refresh_account_page(&mut self, cx: &mut Context<Self>) {
        let page = self.shell.read(cx).model.active_page_id.clone();
        match page.as_str() {
            "library" => self.provider_library.update(cx, |v, cx| {
                v.leave();
                v.enter(cx)
            }),
            "cloud" => self.cloud_library.update(cx, |v, cx| {
                v.leave(cx);
                v.enter(cx)
            }),
            "discover" | "streaming-home" => self.discovery_pages.update(cx, |v, cx| {
                v.leave(cx);
                v.enter(&page, cx)
            }),
            "search" => self.start_search_page(false, cx),
            _ => {}
        }
    }
    pub(super) fn sync_account_badge(&mut self, cx: &mut Context<Self>) {
        let a = self.provider_accounts.read(cx);
        let (label, avatar) = a
            .account_badge()
            .map(|(name, avatar)| (Some(name), avatar))
            .unwrap_or((None, None));
        let hint = a.account_button_hint();
        self.shell.update(cx, |s, cx| {
            if s.model.logged_in_label != label
                || s.model.logged_in_avatar != avatar
                || s.model.login_button_hint != hint
            {
                s.model.logged_in_label = label;
                s.model.logged_in_avatar = avatar;
                s.model.login_button_hint = hint;
                cx.notify();
            }
        });
    }
    pub(super) fn account_event(
        &mut self,
        event: provider_accounts::Signal,
        cx: &mut Context<Self>,
    ) {
        self.sync_account_badge(cx);
        self.sync_search_playlist_capability(cx);
        if !self.accounts_open() {
            cx.notify();
            return;
        }
        match event {
            provider_accounts::Signal::Chrome => self.sync_shell_chrome(cx),
            provider_accounts::Signal::Configure(_) => {
                self.close_accounts(cx);
                if let Ok(mut g) = self.shared.lock() {
                    g.settings_workspace.active_section = SettingsSectionKey::Connections;
                }
                self.set_active_tool(Some(TitleBarTool::Settings), cx);
            }
            provider_accounts::Signal::SignedIn(_) => {
                self.close_accounts(cx);
            }
        }
    }
    pub(super) fn discovery_event(
        &mut self,
        event: discovery_pages::Signal,
        cx: &mut Context<Self>,
    ) {
        match event {
            discovery_pages::Signal::Chrome => self.sync_shell_chrome(cx),
            discovery_pages::Signal::Login(id) => self.show_accounts(Some(id), false, cx),
            discovery_pages::Signal::Discovery => self.navigate_to_page("discover", cx),
            discovery_pages::Signal::Error(e) => self.report_error(e, cx),
            discovery_pages::Signal::Movie(id) => self.show_provider_movie(&id, cx),
            discovery_pages::Signal::TrackInfo(track) => self.open_provider_track_info(track, cx),
            discovery_pages::Signal::LocalLibraryLink(link) => push_event(&self.event_queue, AppEvent::ProviderLibrary(link)),
        }
    }
    pub(super) fn show_provider_movie(&mut self, id: &str, cx: &mut Context<Self>) {
        if self
            .runtime
            .as_ref()
            .and_then(|r| r.app().playback().snapshot().window)
            .and_then(|w| w.current)
            .is_some_and(|e| e.track_id == id)
        {
            self.movie.request_cinema(id);
            self.set_playing_page_open(true, cx);
        }
    }
    pub(super) fn cloud_event(&mut self, event: cloud_library::Signal, cx: &mut Context<Self>) {
        match event {
            cloud_library::Signal::Login => self.show_accounts(Some("ncm".into()), false, cx),
            cloud_library::Signal::PlayingChanged => {
                if let Some(rt) = self.runtime.clone() {
                    self.refresh_playback(&rt, cx)
                }
            }
        }
    }
}
