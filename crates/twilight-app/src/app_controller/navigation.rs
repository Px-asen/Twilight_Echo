use super::*;

impl TwilightDesktopApp {
    pub(crate) fn handle_browser_history(
        &mut self,
        forward: bool,
        at: std::time::Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let model = &self.shell.read(cx).model;
        if self.dialogs_host.read(cx).model.active_dialog.is_some()
            || !(if forward {
                model.can_go_forward
            } else {
                model.can_go_back
            })
        {
            return false;
        }
        // A single side button can deliver both XBUTTONUP and WM_APPCOMMAND.
        let last = &mut self.last_browser_history[usize::from(forward)];
        if last.is_some_and(|prev| {
            at.max(prev).duration_since(at.min(prev)) < Duration::from_millis(80)
        }) {
            return false;
        }
        *last = Some(at);
        self.handle_shell_action(
            if forward {
                ShellAction::NavigateForward
            } else {
                ShellAction::NavigateBack
            },
            window,
            cx,
        );
        true
    }

    pub(crate) fn navigate_to_page(&mut self, page_id: &str, cx: &mut Context<Self>) {
        if !self.is_tour_mode && page_id == "login" {
            self.show_accounts(None, false, cx);
            return;
        }
        self.navigate_page_root(page_id, true, cx);
    }

    pub(crate) fn navigate_page_root(
        &mut self,
        page_id: &str,
        load_root: bool,
        cx: &mut Context<Self>,
    ) {
        self.navigate_with_origin(page_id, load_root, None, cx);
    }

    pub(super) fn navigate_with_origin(
        &mut self,
        page_id: &str,
        load_root: bool,
        origin: Option<(String, serde_json::Value)>,
        cx: &mut Context<Self>,
    ) {
        if !self.request_appearance_transition(
            appearance_controller::AppearanceContinuation::Page {
                id: page_id.into(),
                load_root,
            },
            cx,
        ) {
            return;
        }
        self.remember_collection_place(cx);
        self.mount_command_page(page_id, cx);
        self.plugins_domain.startup = None;
        self.plugins_domain.navigation_generation =
            self.plugins_domain.navigation_generation.wrapping_add(1);
        if !self.is_tour_mode && page_id == "rhine-archive" {
            self.open_native_rhine(cx);
            return;
        }
        self.close_native_rhine(cx);
        if self.shell.read(cx).model.active_page_id != page_id {
            self.cancel_library_command();
            self.local_pages.update(cx, |lp, _| {
                lp.model.catalog_notice.clear();
                lp.people_search = None;
                lp.unmount_online_dashboard();
            });
        }
        if page_id != "allSongs" {
            self.clear_online_catalog(cx);
        }
        self.artist_profile.update(cx, |p, cx| p.leave(cx));
        self.close_accounts(cx);
        self.close_imported_detail(cx);
        if self.dialogs_host.read(cx).model.active_dialog
            == Some(DialogKind::ExternalPlaylistImport)
        {
            self.close_importer(cx);
        }
        self.cancel_saved_playlist(cx);
        self.leave_album_rating(cx);
        self.invalidate_album_actions(cx);
        self.search_library_target = None;

        if page_id != "search" {
            self.cancel_search_work();
            if let Some(editor) = self
                .shared
                .lock()
                .ok()
                .and_then(|mut s| s.search_playlist_editor.take())
            {
                editor.update(cx, |v, _| v.leave());
            }
        }
        let dialog = &self.dialogs_host.read(cx).model;
        if page_id != "playlists"
            && dialog.active_dialog == Some(DialogKind::PlaylistAction)
            && dialog.playlist_dialog_mode == PlaylistDialogMode::CreateLibrary
        {
            self.handle_dialog_action(DialogsAction::DismissModal, cx);
        }
        self.dismiss_track_context(cx);
        self.playlist_view = None;
        if let Ok(mut guard) = self.shared.lock() {
            if guard.active_page_id == "radio" && page_id != "radio" {
                guard.radio_podcast.directory_generation += 1;
                guard.radio_podcast.directory_busy = false;
            }
            if page_id != "search" {
                guard.streaming.search_status.source_open = false;
            }
            guard.active_page_id = page_id.into();
            guard.active_tool = None;
            guard.playing_page_open = false;
            match page_id {
                "streaming-home" => guard.streaming.active_tab = StreamingTab::Home,
                "discover" => guard.streaming.active_tab = StreamingTab::Discover,
                "library" => guard.streaming.active_tab = StreamingTab::Library,
                "cloud" => guard.streaming.active_tab = StreamingTab::Cloud,
                "search" => guard.streaming.active_tab = StreamingTab::Search,
                _ => {}
            }
        }
        if !self.is_tour_mode
            && (page_id == "recent" || crate::desktop_session::provider_registry_ready(cx))
        {
            self.enter_provider_route(page_id, origin, cx);
        } else if !self.is_tour_mode && self.shell.read(cx).model.active_page_id == "recent" {
            self.provider_library.update(cx, |v, _| v.leave());
        }
        if !self.is_tour_mode && page_id == "radio" {
            self.handle_radio_action(RadioPodcastAction::RefreshStations, cx);
        }
        if !self.is_tour_mode && page_id == "network" {
            self.handle_network_action(NetworkSourcesAction::RefreshProfiles, cx);
        }
        if !self.is_tour_mode && page_id == "zones" {
            self.handle_zones_action(ZonesAction::RefreshRemoteStatus, cx);
        }
        if load_root
            && page_id == "search"
            && !self.is_tour_mode
            && crate::desktop_session::provider_registry_ready(cx)
        {
            self.start_search_page(false, cx);
        }
        self.local_pages.update(cx, |lp, _| {
            lp.model.album_detail_facts = None;
            match page_id {
                "local-home" | "home" => {
                    lp.model.route = LocalPageRoute::Home;
                    lp.model.detail_section = LibraryDetailSection::Tracks;
                }
                "allSongs" => {
                    lp.model.route = LocalPageRoute::SongList;
                    lp.model.song_display_mode = SongListDisplayMode::Table;
                    lp.model.detail_section = LibraryDetailSection::Tracks;
                    lp.model.curation.active_folder = None;
                    lp.model.curation.active_letter = None;
                }
                "albums" => {
                    lp.model.route = LocalPageRoute::SongList;
                    lp.model.song_display_mode = SongListDisplayMode::AlbumGrid;
                    lp.model.detail_section = LibraryDetailSection::Tracks;
                    lp.model.curation.active_folder = None;
                    lp.model.curation.active_letter = None;
                }
                "artists" => {
                    lp.model.route = LocalPageRoute::SongList;
                    lp.model.song_display_mode = SongListDisplayMode::ArtistGrid;
                    lp.model.detail_section = LibraryDetailSection::Tracks;
                    lp.model.curation.active_folder = None;
                    lp.model.curation.active_letter = None;
                }
                "folders" => {
                    lp.model.route = LocalPageRoute::SongList;
                    lp.model.song_display_mode = SongListDisplayMode::FolderGrid;
                    lp.model.detail_section = LibraryDetailSection::Tracks;
                    lp.model.curation.active_folder = None;
                    lp.model.curation.active_letter = None;
                }
                "genres" => {
                    lp.model.route = LocalPageRoute::SongList;
                    lp.model.detail_section = LibraryDetailSection::GenreBrowse;
                    lp.model.active_genre = None;
                    lp.model.search_query.clear();
                }
                "personal-ratings" => {
                    lp.model.route = LocalPageRoute::SongList;
                    lp.model.song_display_mode = SongListDisplayMode::Table;
                    lp.model.detail_section = LibraryDetailSection::PersonalRatings;
                    lp.model.curation.active_folder = None;
                    lp.model.curation.active_letter = None;
                }
                "personal-preferences" => {
                    lp.model.route = LocalPageRoute::SongList;
                    lp.model.song_display_mode = SongListDisplayMode::Table;
                    lp.model.detail_section = LibraryDetailSection::PersonalPreferences;
                    lp.model.curation.active_folder = None;
                    lp.model.curation.active_letter = None;
                }
                "music-versions" => {
                    lp.model.route = LocalPageRoute::SongList;
                    lp.model.song_display_mode = SongListDisplayMode::Table;
                    lp.model.detail_section = LibraryDetailSection::MusicVersions;
                    lp.model.curation.active_folder = None;
                    lp.model.curation.active_letter = None;
                }
                "playlists" => {
                    lp.model.route = LocalPageRoute::Playlists;
                    lp.model.detail_section = LibraryDetailSection::Tracks;
                }
                "recent" => {
                    lp.model.route = LocalPageRoute::RecentPlayback;
                    lp.model.detail_section = LibraryDetailSection::Tracks;
                }
                "analytics" => lp.model.route = LocalPageRoute::ListeningAnalytics,
                _ => {}
            }
        });
        self.shell.update(cx, |sh, _| {
            sh.model.active_page_id = page_id.into();
            sh.model.active_tool = None;
            sh.model.active_route_title = page_title_for_id(page_id, &sh.model).into();
            sh.model.window.immersive = false;
            if let Some((group, _)) = crate::navigation_projection::group(page_id)
                && !sh.model.expanded_groups.iter().any(|id| id == group)
            {
                sh.model.expanded_groups.push(group.into());
            }
        });
        self.sync_shell_chrome(cx);
        if load_root {
            let grid = match page_id {
                "allSongs" => Some(local_actions_controller::CollectionPlace::Tracks),
                "albums" => Some(local_actions_controller::CollectionPlace::Albums),
                "artists" => Some(local_actions_controller::CollectionPlace::Artists),
                "folders" => Some(local_actions_controller::CollectionPlace::Folders),
                _ => None,
            };
            if let Some(grid) = grid {
                self.prepare_collection_place(grid, cx);
            }
        }
        if load_root && page_id == "playlists" {
            self.refresh_playlist_shelf(cx);
        }
        if !self.is_tour_mode && page_id == "analytics" {
            self.local_domain.analytics_active = true;
            if let Some(rt) = self.runtime.clone() {
                self.local_pages.update(cx, |lp, cx| {
                    let _ = crate::library_projection::populate_analytics(&rt, &mut lp.model);
                    cx.notify();
                });
            }
            self.refresh_analytics_async(cx);
        }
        if !self.is_tour_mode
            && matches!(
                page_id,
                "personal-ratings" | "personal-preferences" | "music-versions"
            )
        {
            self.refresh_curation_section_data(cx);
        }
        if load_root
            && matches!(
                page_id,
                "allSongs"
                    | "albums"
                    | "artists"
                    | "genres"
                    | "local-home"
                    | "home"
                    | "folders"
                    | "playlists"
                    | "recent"
                    | "personal-ratings"
                    | "personal-preferences"
                    | "music-versions"
            )
        {
            self.refresh_library_view(cx);
            if matches!(page_id, "folders" | "allSongs") {
                self.settle_collection_place(cx);
            }
        }
    }

    pub(crate) fn set_active_tool(&mut self, tool: Option<TitleBarTool>, cx: &mut Context<Self>) {
        if !self.request_appearance_leave(tool, cx) {
            return;
        }
        if self.lyric_editor.is_some() {
            self.close_lyric_editor(cx);
            if self.lyric_editor.is_some() {
                return;
            }
        }
        self.dismiss_track_context(cx);
        if tool.is_some() {
            self.close_accounts(cx);
        }
        if tool == Some(TitleBarTool::Dsp)
            && !self.is_tour_mode
            && self.dsp_draft.as_ref().is_none_or(|d| !d.dirty())
        {
            self.reload_rack_on_entry(cx);
        }
        if tool == Some(TitleBarTool::Appearance) {
            self.begin_appearance_session(cx);
        }
        let entering_studio = self.shared.lock().ok().and_then(|mut g| {
            let entering = tool == Some(TitleBarTool::Appearance) && g.active_tool != tool;
            if g.active_tool != tool {
                g.appearance_classic = false;
            }
            entering.then(|| g.nova_studio.clone()).flatten()
        });
        if let Some(studio) = entering_studio {
            studio.update(cx, |s, cx| s.begin(cx));
        }
        if tool == Some(TitleBarTool::Settings) && !self.is_tour_mode {
            self.refresh_settings_projection();
        }
        if let Ok(mut guard) = self.shared.lock() {
            guard.active_tool = tool;
            guard.playing_page_open = false;
        }
        self.shell.update(cx, |sh, _| {
            sh.model.active_tool = tool;
            sh.model.window.immersive = false;
        });
        if !self.is_tour_mode && tool == Some(TitleBarTool::Zones) {
            self.handle_zones_action(ZonesAction::RefreshRemoteStatus, cx);
        }
        self.sync_shell_chrome(cx);
    }

    pub(crate) fn set_playing_page_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if !self.request_appearance_transition(
            appearance_controller::AppearanceContinuation::Playing(open),
            cx,
        ) {
            return;
        }
        if open {
            self.close_accounts(cx);
        }
        if !open && self.lyric_editor.is_some() {
            self.close_lyric_editor(cx);
            if self.lyric_editor.is_some() {
                return;
            }
        }
        if !open {
            self.playing_music
                .update(cx, |p, _| p.stage.lyric_editor_resume = None);
        }
        if let Ok(mut guard) = self.shared.lock() {
            guard.playing_page_open = open;
            if open {
                guard.active_tool = None;
            }
        }
        self.shell.update(cx, |sh, _| {
            sh.model.window.immersive = open;
            if open {
                sh.model.active_tool = None;
            }
        });
        if !open {
            self.movie.close();
            self.playing_music.update(cx, |p, _| {
                p.mv_surface = None;
                p.model.mv_enabled = false;
                p.leave_playing_page()
            });
        }
        self.sync_shell_chrome(cx);
    }
}

pub(super) fn page_title_for_id<'a>(page_id: &str, model: &'a ShellViewModel) -> &'a str {
    if model.locale == twilight_core::AppLocale::EnUs {
        if let Some(page) = model.pages.iter().find(|p| p.id == page_id) {
            return &page.title;
        }
        return match page_id {
            "local-home" | "home" => "Home",
            "personal-ratings" => "My Ratings",
            "personal-preferences" => "My Preferences",
            "music-versions" => "Track and Album Versions",
            "zones" => "Audio Zones",
            "plugins" => "Extensions",
            "login" => "Accounts",
            "rhine-archive" => "Rhine Lab Archives",
            _ => "Twilight Echo",
        };
    }
    match page_id {
        "local-home" | "home" => "主页",
        "allSongs" => "所有歌曲",
        "albums" => "专辑",
        "artists" => "艺人",
        "playlists" => "歌单",
        "folders" => "文件夹",
        "genres" => "流派",
        "recent" => "最近播放",
        "analytics" => "听歌报告",
        "personal-ratings" => "个人评分",
        "personal-preferences" => "个人偏好",
        "music-versions" => "歌曲与专辑版本",
        "streaming-home" => "发现首页",
        "discover" => "发现音乐",
        "library" => "在线曲库",
        "cloud" => "音乐云盘",
        "search" => "统一搜索",
        "radio" => "电台与播客",
        "network" => "网络源",
        "zones" => "音频区域",
        "plugins" => "扩展中心",
        "login" => "账号中心",
        "rhine-archive" => "Rhine Lab 档案室",
        _ => "Twilight Echo",
    }
}
