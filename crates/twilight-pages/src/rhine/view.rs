use super::*;
use gpui::{prelude::*, *};
use twilight_gpu_fx::rhine::{ArchiveSurface, ArchiveTone};

#[derive(Clone)]
pub(super) enum UiAction {
    Open,
    Back,
    Lyrics,
    Overview,
    OverviewColumn(i32, bool),
    OverviewArtist(String),
    MetadataQuery(&'static str),
    MetadataUseReconciled,
    SongTransition(String),
    Navigate(i32, i32),
    Select(String),
    Tab(bool),
    AlbumCredits(String),
    AlbumQuery(&'static str),
    AlbumAi,
    Workspace(WorkspacePage),
    Theme(ArchiveTone),
    Emit(RhineAction),
    RefreshLyrics,
    Seek(f64),
    ReturnToLine,
    LocateLyricTrack,
    Host(String, Value),
    HostField(super::host_controls::HostField),
    Pref(&'static str),
    Sort(SortMode),
    Skip,
    Retry,
    Submit(&'static str),
    SaveQueue,
    Draft(&'static str, String),
    Translation,
    ThemeEdit(String),
    DspConfirm(bool),
    Copy(String),
    Quality(&'static str, f64),
    QualityPreset(&'static str),
    Antialias(bool),
    Developer(super::developer::Action),
    Settings(super::settings::Action),
}
#[derive(Clone, Copy)]
pub(super) struct Palette {
    pub ink: Hsla,
    pub muted: Hsla,
    pub line: Hsla,
    pub accent: Hsla,
    pub page: Hsla,
    pub panel: Hsla,
}
impl Palette {
    pub fn from_tone(tone: ArchiveTone) -> Self {
        let (ink, muted, accent, page, panel) = if tone == ArchiveTone::Night {
            (0xe9eef2, 0x9caabd, 0xd9ad7d, 0x08121f, 0x111b2a)
        } else {
            (0x232722, 0x74786f, 0xb56834, 0xe8e5e1, 0xf5f4ef)
        };
        Self {
            ink: rgb(ink).into(),
            muted: rgb(muted).into(),
            line: rgb(ink).opacity(0.2).into(),
            accent: rgb(accent).into(),
            page: rgb(page).into(),
            panel: rgb(panel).into(),
        }
    }
}
impl RhineView {
    pub(super) fn act(&mut self, action: UiAction, cx: &mut Context<Self>) {
        let action = match action {
            UiAction::Tab(about) if about == self.tab_about => return,
            UiAction::Navigate(0, step) => {
                let step = self.row_navigation_step(step);
                if step == 0 {
                    return;
                }
                UiAction::Navigate(0, step)
            }
            action => action,
        };
        let cue = match &action {
            UiAction::Navigate(lane, _) => Some(if *lane == 0 {
                RhineSoundCue::Tick
            } else {
                RhineSoundCue::Column
            }),
            UiAction::Open | UiAction::Lyrics => Some(RhineSoundCue::Open),
            UiAction::Back => Some(RhineSoundCue::Back),
            UiAction::Workspace(_) => Some(RhineSoundCue::PageOpen),
            UiAction::Tab(_) | UiAction::Theme(_) | UiAction::Pref(_) | UiAction::Translation => {
                Some(RhineSoundCue::UiTick)
            }
            _ => None,
        };
        if let Some(cue) = cue {
            cx.emit(RhineAction::UiSound {
                cue,
                pan: 0.,
                gain: 1.,
            });
        }
        match action {
            UiAction::Settings(action) => self.settings_action(action, cx),
            UiAction::AlbumCredits(key) => self.album_credit_toggle(key, cx),
            UiAction::AlbumQuery(operation) => self.album_query(operation, cx),
            UiAction::AlbumAi => self.settings_open_album_ai(cx),
            UiAction::Developer(action) => self.developer_action(action, cx),
            UiAction::Open => self.open_album(cx),
            UiAction::Back => self.back(cx),
            UiAction::Lyrics => self.open_lyrics(cx),
            UiAction::OverviewColumn(lane, enter) => self.select_overview_column(lane, enter, cx),
            UiAction::OverviewArtist(key) => self.select_overview_artist(&key, cx),
            UiAction::MetadataQuery(operation) => self.metadata_query(operation, cx),
            UiAction::MetadataUseReconciled => self.metadata_use_reconciled(cx),
            UiAction::SongTransition(mode) => {
                self.preferences.song_transition = mode.clone();
                self.save_preferences(cx);
                cx.emit(RhineAction::SetTransition(mode));
            }
            UiAction::Overview => {
                if self.albums.is_empty() {
                    return;
                }
                self.expanded_lane = None;
                self.scene.overview = !self.scene.overview;
                self.scene.detail = false;
                self.mode = ReadingMode::Shelf;
                cx.notify();
            }
            UiAction::Navigate(lane, row) => {
                self.rolling.navigate(lane, row);
                self.expanded_lane = None;
                if self.mode == ReadingMode::Lyrics {
                    return;
                }
                if self.mode == ReadingMode::Album {
                    self.request_detail_step(lane, row, cx);
                    return;
                }
                self.wheel_remainder = 0.;
                self.scene.navigate(lane, row);
                if lane != 0
                    && self.preferences.remember_column_position
                    && !self.scene.columns.is_empty()
                {
                    let key = &self.scene.columns[self
                        .scene
                        .selected
                        .lane
                        .rem_euclid(self.scene.columns.len() as i32)
                        as usize]
                        .id;
                    if let Some(id) = self.preferences.column_positions.get(key).cloned() {
                        self.scene.select_album(&id);
                    }
                }
                self.tab_about = false;
                self.remember_selection(cx);
                cx.notify();
            }
            UiAction::Select(id) => self.select_album(&id, cx),
            UiAction::Tab(about) => {
                self.redaction.finish();
                if self.tab_about != about {
                    self.album_content.expanded.clear();
                }
                self.tab_about = about;
                cx.notify();
            }
            UiAction::Workspace(page) => self.show_workspace(page, cx),
            UiAction::Theme(theme) => {
                self.preferences.theme = theme;
                self.save_preferences(cx);
            }
            UiAction::Emit(action) => {
                if self.demo.active
                    && (matches!(action, RhineAction::PlayAlbum { .. })
                        || matches!(action, RhineAction::TogglePlayback)
                            && self.playback.current.is_none())
                {
                    return;
                }
                cx.emit(action)
            }
            UiAction::RefreshLyrics => self.request_lyrics(true, cx),
            UiAction::Seek(seconds) => {
                self.lyric_browse_until = None;
                self.lyric_follow.resume();
                if let Some(occurrence) = self.playback.occurrence.clone() {
                    self.lyric_clock.seek(seconds, Instant::now());
                    cx.emit(RhineAction::Seek {
                        occurrence,
                        seconds,
                    });
                    cx.notify();
                }
            }
            UiAction::LocateLyricTrack => self.locate_lyric_track(cx),
            UiAction::ReturnToLine => {
                self.lyric_browse_until = None;
                self.lyric_follow.resume();
                cx.notify();
            }
            UiAction::Host(method, params) => self.host(&method, params, cx),
            UiAction::Pref(key) => self.toggle_preference(key, cx),
            UiAction::Sort(sort) => {
                self.preferences.sort_mode = sort;
                self.save_preferences(cx);
            }
            UiAction::Skip => self.skip_opening(cx),
            UiAction::Retry => {
                self.error = None;
                self.ready = false;
                self.opening.retry();
                cx.emit(RhineAction::RefreshCatalog);
                cx.notify();
            }
            UiAction::HostField(field) => self.commit_host_field(field, cx),
            UiAction::SaveQueue => self.save_queue(cx),
            UiAction::Submit(kind) => self.submit_form(kind, cx),
            UiAction::Draft(key, value) => {
                if key == "online-provider" {
                    self.choose_online_provider(value, cx);
                    return;
                }
                self.drafts.insert(key.into(), value);
                if key == "metadata-replace" {
                    self.host_results.remove("music.metadata.preview");
                }
                if key == "theme-tone" {
                    if let Some(project) = self.host_results.get("themes.read").cloned() {
                        self.prepare_host_result("themes.read", &project);
                    }
                }
                cx.notify();
            }
            UiAction::Translation => {
                self.translated = !self.translated;
                cx.notify();
            }
            UiAction::ThemeEdit(control) => {
                if let Some(project) = self.host_results.get("themes.read") {
                    let tone = self
                        .drafts
                        .get("theme-tone")
                        .map_or("pureWhite", String::as_str);
                    let value = self
                        .drafts
                        .get(&format!("theme-value-{control}"))
                        .cloned()
                        .unwrap_or_default();
                    self.host("themes.edit",serde_json::json!({"id":project["id"],"revision":project["revision"],"tone":tone,"control":control,"value":value}),cx);
                }
            }
            UiAction::DspConfirm(confirm) => {
                if let Some((id, previous)) = self.dsp_confirmation.take() {
                    self.host(
                        "dsp.apply",
                        if confirm {
                            serde_json::json!({"id":id,"confirmDsdPcmFallback":true})
                        } else {
                            serde_json::json!({"id":previous})
                        },
                        cx,
                    );
                }
            }
            UiAction::Copy(text) => cx.write_to_clipboard(ClipboardItem::new_string(text)),
            UiAction::Quality(key, value) => {
                let mut json = serde_json::to_value(&self.preferences.render_quality).unwrap();
                json[key] = if matches!(key, "shadows" | "aoSamples" | "anisotropy") {
                    serde_json::json!(value as u32)
                } else {
                    serde_json::json!(value)
                };
                if let Ok(quality) = serde_json::from_value(json) {
                    self.preferences.render_quality = quality;
                    self.preferences.quality = "custom".into();
                    self.save_preferences(cx);
                }
            }
            UiAction::QualityPreset(preset) => {
                self.preferences.render_quality =
                    RhinePreferences::from_experience(&serde_json::json!({"quality":preset}))
                        .render_quality;
                self.preferences.quality = preset.into();
                self.save_preferences(cx);
            }
            UiAction::Antialias(enabled) => {
                self.preferences.render_quality.antialias =
                    if enabled { "smaa" } else { "off" }.into();
                self.preferences.quality = "custom".into();
                self.save_preferences(cx);
            }
        }
    }
    pub(super) fn button(
        &self,
        id: impl Into<String>,
        label: impl Into<String>,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = Palette::from_tone(self.preferences.theme);
        let disabled = matches!(&action, UiAction::Navigate(0, step) if *step != 0 && self.row_navigation_step(*step) == 0);
        let keyboard = action.clone();
        let id = id.into();
        let label = label.into();
        let audit = id.clone();
        div()
            .on_children_prepainted(move |bounds, _, cx| {
                twilight_ui::audit::record(audit.clone(), bounds, cx)
            })
            .id(SharedString::from(id))
            .when(!disabled, |d| d.focusable().tab_stop(true).cursor_pointer())
            .aria_disabled(disabled)
            .when(disabled, |d| d.opacity(0.38))
            .role(Role::Button)
            .px(px(7.))
            .py(px(5.))
            .text_size(px(12.))
            .text_color(p.ink)
            .rounded(px(2.))
            .focus_visible(move |s| s.border_2().border_color(p.accent))
            .hover(move |s| s.text_color(if disabled { p.ink } else { p.accent }))
            .on_click(cx.listener(move |v, _, window, cx| {
                if disabled {
                    cx.stop_propagation();
                    return;
                }
                cx.emit(RhineAction::AudioUnlock);
                let mode = v.mode;
                v.act(action.clone(), cx);
                // The clicked control can disappear when entering/leaving the
                // reader. Keep subsequent Escape/arrows in the visible page.
                if v.mode != mode && v.workspace.is_none() {
                    window.focus(&v.focus, cx);
                }
                cx.stop_propagation();
            }))
            .on_key_down(cx.listener(move |v, e: &KeyDownEvent, window, cx| {
                if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                    if disabled {
                        cx.stop_propagation();
                        return;
                    }
                    cx.emit(RhineAction::AudioUnlock);
                    let mode = v.mode;
                    v.act(keyboard.clone(), cx);
                    if v.mode != mode && v.workspace.is_none() {
                        window.focus(&v.focus, cx);
                    }
                    cx.stop_propagation();
                }
            }))
            .when(!label.is_empty(), |d| d.child(label))
    }
    fn shelf(
        &mut self,
        w: f32,
        h: f32,
        s: f32,
        portrait: bool,
        dt: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = Palette::from_tone(self.preferences.theme);
        let Some(album) = self.selected_album().cloned() else {
            return div()
                .absolute()
                .left(px(if w <= 700. { 25. } else { w * 0.2 }))
                .right(px(if w <= 700. { 25. } else { w * 0.2 }))
                .top(relative(0.34))
                .text_center()
                .child(
                    div()
                        .text_size(px(10.))
                        .text_color(p.muted)
                        .child("YOUR PRIVATE COLLECTION"),
                )
                .child(
                    div()
                        .mt(px(21.))
                        .text_size(px(if w <= 700. { 23. } else { 32. }))
                        .child("让音乐进入这座档案馆。"),
                )
                .child(
                    div()
                        .mt(px(15.))
                        .text_size(px(if w <= 700. { 11. } else { 13. }))
                        .text_color(p.muted)
                        .child("选择本地音乐文件夹，专辑封面会出现在每一张卡片上。"),
                )
                .child(
                    div().flex().justify_center().child(
                        self.button(
                            "rhine-empty-library",
                            "",
                            UiAction::Settings(super::settings::Action::Open(Some(
                                super::settings::Tab::Library,
                            ))),
                            cx,
                        )
                        .mt(px(26.))
                        .px(px(25.))
                        .py(px(13.))
                        .bg(p.ink)
                        .child(div().text_color(p.page).child("设置音乐文件夹 ↗")),
                    ),
                )
                .child(
                    div().flex().justify_center().child(
                        self.button(
                            "rhine-empty-demo",
                            "先查看演示封面",
                            UiAction::Settings(super::settings::Action::Demo),
                            cx,
                        )
                        .mt(px(8.))
                        .text_size(px(10.))
                        .text_color(p.muted),
                    ),
                )
                .into_any_element();
        };
        let column = self.scene.columns.get(
            self.scene
                .selected
                .lane
                .rem_euclid(self.scene.columns.len() as i32) as usize,
        );
        let index = self
            .albums
            .iter()
            .position(|a| a.id == album.id)
            .unwrap_or(0);
        let metrics = super::shelf_layout::Callout::new(w, h, portrait);
        let artist_height = super::title_layout::text_height(
            &album.artist,
            metrics.content_width,
            metrics.artist_size,
            metrics.artist_line,
            window,
        );
        let title_layout = self.title_cache.get(
            &album.title,
            metrics.content_width,
            metrics.title_height(artist_height, portrait),
            metrics.base,
            metrics.minimum,
            window,
        );
        let now = Instant::now();
        let title_dt =
            now.duration_since(self.title_tick).as_secs_f32() * self.preferences.motion_speed;
        self.title_tick = now;
        let title_frame = self.title_state.update(
            &album.title,
            &title_layout,
            self.ready && !self.preferences.reduced && !self.opening.active(),
            title_dt,
        );
        let motion_enabled = self.ready && !self.preferences.reduced && !self.opening.active();
        let speed = self.preferences.motion_speed;
        let style = |size, line, tracking, weight, ink| super::rolling::Style {
            size,
            line,
            tracking,
            weight,
            ink,
            tabular: false,
        };
        let genre = self.rolling.label(
            "rhine-selection-genre",
            column.map_or("", |c| &c.name).to_owned(),
            style(metrics.eyebrow, metrics.eyebrow_height, 1.5, 400., p.ink),
            None,
            false,
            1,
            motion_enabled,
            speed,
            window,
        );
        let code = self.rolling.label(
            "rhine-selection-code",
            format!("{:03}", index + 1),
            style(
                metrics.rule_font,
                (metrics.rule_font * 1.044).round() + (metrics.rule_font * 0.282).round(),
                1.,
                400.,
                p.ink,
            ),
            None,
            true,
            self.rolling.code_direction,
            motion_enabled,
            speed,
            window,
        );
        let format = self.rolling.label(
            "rhine-selection-format",
            if self.demo.active {
                "DEMO".into()
            } else {
                formats(&album)
            },
            style(9., metrics.rule_line, 1., 400., p.muted),
            None,
            false,
            1,
            motion_enabled,
            speed,
            window,
        );
        let artist = self.rolling.label(
            "rhine-selection-artist",
            album.artist.clone(),
            style(metrics.artist_size, metrics.artist_line, 0., 600., p.ink),
            Some(metrics.content_width),
            false,
            1,
            motion_enabled,
            speed,
            window,
        );
        let meta = self.rolling.label(
            "rhine-selection-meta",
            if self.demo.active {
                "2026  /  演示封面".into()
            } else {
                format!(
                    "{}  /  {} 首曲目  /  {}",
                    album
                        .year
                        .map(|y| y.to_string())
                        .unwrap_or("年份未提供".into()),
                    album.track_count,
                    time(album.total_duration)
                )
            },
            style(metrics.meta_size, metrics.meta_line, 0.5, 500., p.muted),
            Some(metrics.content_width),
            false,
            1,
            motion_enabled,
            speed,
            window,
        );
        let callout =
            div()
                .id("rhine-shelf-callout")
                .absolute()
                .left(px(metrics.left))
                .top(px(metrics.top))
                .w(px(metrics.width))
                .flex()
                .flex_col()
                .when(portrait, |d| {
                    let tint = super::vignette::shelf_tint(self.preferences.theme);
                    d.h(px(metrics.height))
                        .px(px(12.))
                        .py(px(10.))
                        .bg(linear_gradient(
                            90.,
                            linear_color_stop(tint, 0.),
                            linear_color_stop(tint.opacity(0.), 1.),
                        ))
                        .overflow_y_scroll()
                })
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .text_size(px(metrics.eyebrow))
                        .line_height(px(metrics.eyebrow_height))
                        .font_family("Twilight Rhine Regular")
                        .child(
                            style(metrics.eyebrow, metrics.eyebrow_height, 1.5, 400., p.ink)
                                .inline(
                                    "rhine-shelf-eyebrow-inline",
                                    &[
                                        ("rhine-shelf-eyebrow-prefix", "MUSIC ARCHIVE ", 0., 0.),
                                        ("rhine-shelf-eyebrow-separator", "／", 4., 4.),
                                        ("rhine-shelf-eyebrow-space", " ", 0., 0.),
                                    ],
                                    window,
                                ),
                        )
                        .child(div().mx(px(4.)).child(genre)),
                )
                .child(
                    div()
                        .flex()
                        .flex_shrink_0()
                        .justify_between()
                        .pt(px(metrics.rule_top))
                        .pb(px(metrics.rule_bottom))
                        .border_b_1()
                        .border_color(p.ink)
                        .text_size(px(metrics.rule_font))
                        .line_height(px(metrics.rule_line))
                        .child(
                            div()
                                .flex()
                                .h(px(metrics.rule_line))
                                .items_start()
                                .font_family("Twilight Rhine Regular")
                                .child(
                                    style(
                                        metrics.rule_font,
                                        (metrics.rule_font * 1.044).round()
                                            + (metrics.rule_font * 0.282).round(),
                                        1.,
                                        400.,
                                        p.ink,
                                    )
                                    .label(
                                        "rhine-shelf-code-prefix",
                                        "ALBUM ",
                                        window,
                                    ),
                                )
                                .child(code),
                        )
                        .child(format),
                )
                .child(div().flex_shrink_0().mt(px(metrics.title_margin)).child(
                    super::title::shelf(
                        album.title.clone(),
                        title_layout,
                        title_frame,
                        p.ink,
                        p.muted,
                    ),
                ))
                .child(
                    div()
                        .flex_shrink_0()
                        .mt(px(metrics.title_after))
                        .text_size(px(metrics.artist_size))
                        .font_family(super::title_layout::DEMIBOLD)
                        .line_height(px(metrics.artist_line))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(artist),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .mt(px(metrics.artist_after))
                        .text_size(px(metrics.meta_size))
                        .line_height(px(metrics.meta_line))
                        .text_color(p.muted)
                        .child(meta),
                )
                .child(
                    self.button("rhine-open-album", "", UiAction::Open, cx)
                        .flex_shrink_0()
                        .mt(px(metrics.open_margin))
                        .px_0()
                        .pt(px(metrics.open_top))
                        .pb(px(metrics.open_bottom))
                        .border_b_1()
                        .border_color(p.line)
                        .flex()
                        .justify_between()
                        .items_center()
                        .child(
                            div()
                                .text_size(px(16.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("打开专辑"),
                        )
                        .child(
                            div()
                                .text_size(px(if portrait { 24. } else { 26. }))
                                .line_height(px(24.))
                                .child("↗"),
                        ),
                );
        let footer = self.shelf_navigation(w, h, s, portrait, dt, window, cx);
        div()
            .absolute()
            .inset_0()
            .size_full()
            .children([callout.into_any_element(), footer.into_any_element()])
            .into_any_element()
    }
    fn lyrics_view(
        &mut self,
        w: f32,
        h: f32,
        s: f32,
        portrait: bool,
        dt: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = Palette::from_tone(self.preferences.theme);
        let position = self.position();
        let preview = self.lyric_seek.map_or(position, |drag| drag.value);
        let track = self.playback.current.as_ref();
        let left = if portrait { 22. } else { w * 0.44 };
        let top = if portrait { h * 0.36 } else { 125. * s };
        let width = if portrait { w - 44. } else { w * 0.515 };
        let height = h - top - if portrait { 35. } else { 54. * s };
        let header = div()
            .relative()
            .child(
                div()
                    .flex()
                    .justify_between()
                    .pb(px(if portrait { 9. } else { 14. * s }))
                    .border_b_1()
                    .border_color(p.line)
                    .text_size(px(if portrait { 8. } else { 10. * s }))
                    .text_color(p.muted)
                    .child("RHINE LAB / AUDIO RECORD")
                    .child(
                        div().text_color(p.accent).child(
                            self.lyrics
                                .as_ref()
                                .filter(|l| matches!(l.status, LyricsStatus::Ready))
                                .map_or("LYRICS", |_| self.lyric_timeline.format())
                                .to_owned(),
                        ),
                    ),
            )
            .child(
                self.button("rhine-lyric-locate", "", UiAction::LocateLyricTrack, cx)
                    .px_0()
                    .py_0()
                    .mt(px(if portrait { 9. } else { 21. * s }))
                    .text_size(px(if portrait { 23. } else { 36. * s }))
                    .line_height(px(if portrait { 32. } else { 47. * s }))
                    .when(portrait, |d| {
                        d.max_w(px(width - 112.)).overflow_hidden().text_ellipsis()
                    })
                    .child(div().child(track.map_or("尚未播放", |t| &t.title).to_owned())),
            )
            .child(
                div()
                    .when(portrait, |d| {
                        d.absolute()
                            .right_0()
                            .top(px(34.))
                            .w(px(100.))
                            .overflow_hidden()
                            .text_ellipsis()
                    })
                    .when(!portrait, |d| d.mt(px(8. * s)))
                    .text_size(px(if portrait { 11. } else { 13. * s }))
                    .text_color(p.muted)
                    .child(track.map_or("", |t| &t.artist).to_owned()),
            );
        let body_top = if portrait { 77. } else { 155. * s };
        let body_height = (height - body_top - 92. * s).max(80.);
        let mut body = div()
            .absolute()
            .top(px(body_top))
            .w_full()
            .h(px(body_height))
            .overflow_hidden();
        if let Some(lyrics) = &self.lyrics {
            match &lyrics.status {
                LyricsStatus::Ready => {
                    let current = self.lyric_timeline.anchor(position);
                    let font_size = if portrait {
                        (w * 0.058).clamp(21., 30.)
                    } else {
                        (w * 0.0215).clamp(23., 38.)
                    };
                    let translation_size = if portrait {
                        13.
                    } else {
                        (w * 0.0105).clamp(14., 19.)
                    };
                    // The original thin scrollbar reserves a stable 10 px gutter.
                    let measure_width = width - 10. - if portrait { 78. } else { 110. };
                    let measure_key = (width, portrait, lyrics.generation, self.translated);
                    if self.lyric_measure_key != Some(measure_key) {
                        self.lyric_offsets.clear();
                        self.lyric_offsets.push(0.);
                        let mut total = 0.;
                        for line in lyrics.lines.iter() {
                            total += super::lyrics_rows::measure_line(
                                line,
                                font_size,
                                translation_size,
                                measure_width,
                                self.translated,
                                window,
                            ) + if portrait { 23. } else { 28. };
                            self.lyric_offsets.push(total);
                        }
                        self.lyric_measure_key = Some(measure_key);
                        self.lyric_follow.resume();
                    }
                    let offsets = &self.lyric_offsets;
                    let total = offsets.last().copied().unwrap_or_default();
                    let target = current.and_then(|i| offsets.get(i)).copied().unwrap_or(0.);
                    let padding = body_height * 0.38;
                    let scroll = self
                        .lyric_follow
                        .frame(
                            current,
                            target,
                            dt * self.preferences.motion_speed,
                            self.preferences.reduced,
                            self.lyric_browse_until.is_some(),
                        )
                        .clamp(0., total);
                    self.lyric_follow.offset = scroll;
                    let base = padding - scroll;
                    let first = offsets.partition_point(|y| *y <= -base).saturating_sub(1);
                    for (i, line) in lyrics.lines.iter().enumerate().skip(first) {
                        let y = base + offsets[i];
                        if y >= body_height {
                            break;
                        }
                        let hot = self.lyric_timeline.hot(i, position, &line.text);
                        let distance = current.map_or(0, |anchor| i.abs_diff(anchor));
                        let opacity = if hot || distance < 2 {
                            1.
                        } else if distance == 2 {
                            0.8
                        } else {
                            0.65
                        };
                        let row = self.lyric_row(
                            line,
                            i,
                            y,
                            offsets[i + 1] - offsets[i],
                            body_height,
                            hot,
                            opacity,
                            font_size,
                            translation_size,
                            portrait,
                            s,
                            position,
                            cx,
                        );
                        body = body.child(row);
                    }
                    let scroll_height =
                        (body_height * body_height / (total + body_height)).clamp(24., body_height);
                    let scroll_ratio = (scroll / total.max(1.)).clamp(0., 1.);
                    body = body.child(
                        div()
                            .absolute()
                            .right(px(2.))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |v, e: &MouseDownEvent, _, cx| {
                                    v.lyric_thumb = Some((
                                        f32::from(e.position.y),
                                        v.lyric_follow.offset,
                                        total / (body_height - scroll_height).max(1.),
                                    ));
                                    v.browse_lyrics(v.lyric_follow.offset);
                                    cx.stop_propagation();
                                    cx.notify();
                                }),
                            )
                            .top(px((body_height - scroll_height) * scroll_ratio))
                            .w(px(6.))
                            .h(px(scroll_height))
                            .rounded_full()
                            .bg(p.line),
                    );
                }
                LyricsStatus::Loading => {
                    body = body.child(
                        div()
                            .pt(px(70. * s))
                            .text_size(px(14. * s))
                            .text_color(p.muted)
                            .child("正在读取歌词"),
                    )
                }
                LyricsStatus::Empty => {
                    body = body.child(
                        div()
                            .pt(px(70. * s))
                            .text_size(px(14. * s))
                            .text_color(p.muted)
                            .child("当前歌曲暂无歌词")
                            .child(div().child("可以稍后重新读取。"))
                            .child(self.button(
                                "rhine-lyric-retry",
                                "重新读取 ↻",
                                UiAction::RefreshLyrics,
                                cx,
                            )),
                    )
                }
                LyricsStatus::Error(error) => {
                    body = body.child(
                        div()
                            .pt(px(70. * s))
                            .text_size(px(14. * s))
                            .child(error.clone())
                            .child(self.button(
                                "rhine-lyric-retry",
                                "重新读取 ↻",
                                UiAction::RefreshLyrics,
                                cx,
                            )),
                    )
                }
            }
        }
        if self.lyric_timeline.timed() {
            body = body.child(
                div()
                    .absolute()
                    .top(px(body_height * 0.38))
                    .left_0()
                    .w(px(10.))
                    .h(px(1.))
                    .bg(p.accent),
            );
        }
        if self.lyric_browse_until.is_some() {
            body = body.child(
                self.button(
                    "rhine-lyric-follow",
                    "回到当前 ↗",
                    UiAction::ReturnToLine,
                    cx,
                )
                .absolute()
                .right(px(22.))
                .bottom(px(8.))
                .px(px(16.))
                .py(px(10.))
                .border_1()
                .border_color(p.line)
                .bg(p.panel),
            );
        }
        let body = body
            .id("rhine-lyric-viewport")
            .focusable()
            .tab_stop(true)
            .on_key_down(cx.listener(move |v, e: &KeyDownEvent, _, cx| {
                let max = v.lyric_offsets.last().copied().unwrap_or_default();
                let offset = v.lyric_follow.offset;
                let target = match e.keystroke.key.as_str() {
                    "up" => offset - 40.,
                    "down" => offset + 40.,
                    "pageup" => offset - body_height,
                    "pagedown" => offset + body_height,
                    "space" if e.keystroke.modifiers.shift => offset - body_height,
                    "space" => offset + body_height,
                    "home" => 0.,
                    "end" => max,
                    _ => return,
                };
                v.browse_lyrics(target);
                cx.stop_propagation();
                cx.notify();
            }))
            .on_scroll(cx.listener(|v, e: &ScrollEvent, _, cx| {
                v.browse_lyrics(v.lyric_follow.offset - f32::from(e.delta.pixel_delta(px(16.)).y));
                cx.stop_propagation();
                cx.notify();
            }));
        let transport_state = self
            .playback
            .clock
            .as_ref()
            .map_or(PlaybackTransportState::Idle, |c| c.state);
        let status = self
            .lyrics
            .as_ref()
            .map_or("等待音频", |lyrics| match &lyrics.status {
                LyricsStatus::Ready => {
                    self.lyric_timeline
                        .status(&lyrics.lines, position, transport_state)
                }
                LyricsStatus::Loading => "正在读取",
                _ => "LYRIC ARCHIVE",
            });
        let duration = self.playback.clock.as_ref().map_or(0., |c| c.duration);
        let range_value = super::lyrics_transport::range_value(preview, duration);
        let ratio = (range_value / duration.max(1.)).clamp(0., 1.) as f32;
        let playing = self
            .playback
            .clock
            .as_ref()
            .is_some_and(|c| c.state == PlaybackTransportState::Playing);
        let disabled = duration <= 0. || self.playback.occurrence.is_none();
        let night = self.preferences.theme == ArchiveTone::Night;
        let rail_color = rgb(if disabled {
            0xcbcbcb
        } else if night {
            0x3b3b3b
        } else {
            0xf5f5f5
        });
        let rail_border = rgb(if disabled {
            0xb2b2b2
        } else if night {
            0x6e6e6e
        } else {
            0xc1c1c1
        });
        let range_accent: Hsla = if disabled {
            rgb(0xcbcbcb).into()
        } else {
            p.accent
        };
        let seek_bounds = self.lyric_seek_bounds.clone();
        let mut progress = div()
            .id("rhine-progress")
            .relative()
            .w_full()
            .h(px(18.))
            .role(Role::Slider)
            .aria_label("播放进度")
            .aria_numeric_value(range_value)
            .aria_numeric_value_step(0.01)
            .aria_min_numeric_value(0.)
            .aria_max_numeric_value(duration.max(1.))
            .aria_value(format!("{} / {}", time(preview), time(duration)))
            .aria_disabled(disabled)
            .child(
                div()
                    .absolute()
                    .top(px(5.))
                    .h(px(8.))
                    .w_full()
                    .rounded_full()
                    .bg(rail_color)
                    .border_1()
                    .border_color(rail_border),
            )
            .child(
                div()
                    .absolute()
                    .top(px(5.))
                    .h(px(8.))
                    .w(relative(ratio))
                    .rounded_full()
                    .bg(range_accent),
            )
            .child(
                div()
                    .absolute()
                    .left(relative(ratio))
                    .ml(px(-super::lyrics_transport::THUMB * ratio))
                    .top(px(1.))
                    .size(px(super::lyrics_transport::THUMB))
                    .rounded_full()
                    .bg(range_accent),
            );
        if !disabled {
            progress = progress
                .track_focus(&self.lyric_seek_focus)
                .tab_stop(true)
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |v, e: &MouseDownEvent, window, cx| {
                        window.focus(&v.lyric_seek_focus, cx);
                        let current = super::lyrics_transport::range_value(v.position(), duration);
                        v.lyric_seek = Some(super::lyrics_transport::Drag::begin(
                            f32::from(e.position.x),
                            v.lyric_seek_bounds.get(),
                            current,
                            duration,
                        ));
                        cx.emit(RhineAction::AudioUnlock);
                        window.prevent_default();
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .on_key_down(cx.listener(move |v, e: &KeyDownEvent, window, cx| {
                    let current = super::lyrics_transport::range_value(v.position(), duration);
                    let Some(next) =
                        super::lyrics_transport::key_value(&e.keystroke.key, current, duration)
                    else {
                        return;
                    };
                    if next != current {
                        cx.emit(RhineAction::AudioUnlock);
                        v.act(UiAction::Seek(next), cx);
                    }
                    window.prevent_default();
                    cx.stop_propagation();
                }));
            if self.lyric_seek_focus.is_focused(window) && window.last_input_was_keyboard() {
                progress = progress.child(
                    div()
                        .absolute()
                        .inset(px(-6.))
                        .border_2()
                        .border_color(p.accent),
                );
            }
        }
        let progress = div()
            .flex_1()
            .min_w_0()
            .on_children_prepainted(move |bounds, _, cx| {
                if let Some(b) = bounds.first() {
                    seek_bounds.set([f32::from(b.origin.x), f32::from(b.size.width)]);
                }
                twilight_ui::audit::record("rhine-progress".into(), bounds, cx);
            })
            .child(progress);
        if cx
            .try_global::<twilight_ui::audit::NativeUiAudit>()
            .is_some()
        {
            let hot = self
                .lyrics
                .as_ref()
                .map(|lyrics| {
                    lyrics
                        .lines
                        .iter()
                        .enumerate()
                        .filter_map(|(i, line)| {
                            self.lyric_timeline
                                .hot(i, position, &line.text)
                                .then_some(i)
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert("rhine-transport".into(), serde_json::json!({
                "value":range_value,"position":position,"time":time(preview),"hot":hot,
                "following":self.lyric_browse_until.is_none(),"disabled":disabled,
                "focused":self.lyric_seek_focus.is_focused(window),"dragging":self.lyric_seek.is_some()
            }).to_string());
        }
        let transport=div().absolute().bottom_0().w_full().h(px(if portrait{73.}else{91.})).border_t_1().border_color(p.line).pt(px(if portrait{9.}else{14.}))
            .child(div().flex().items_center().gap(px(15.)).h(px(18.)).text_size(px(10.)).text_color(p.muted)
                .child(div().flex_shrink_0().child(time(preview)))
                .child(progress)
                .child(div().flex_shrink_0().text_right().child(time(duration))))
            .child(div().flex().items_center().justify_between().h(px(if portrait{45.}else{58.})).gap(px(8.))
                .child(div().flex_1().text_size(px(if portrait{8.}else{10.})).text_color(p.muted).child(status))
                .child(div().flex().items_center().gap(px(if portrait{4.}else{14.})).children([
                    ("rhine-lyric-prev",br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5"><path d="M5 5v14m14-14L8 12l11 7Z"/></svg>"#.as_slice(),RhineAction::Previous),
                    ("rhine-lyric-play",if playing{br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3"><path d="M8 5v14M16 5v14"/></svg>"#.as_slice()}else{br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="m9 5 11 7-11 7Z" fill="currentColor"/></svg>"#.as_slice()},RhineAction::TogglePlayback),
                    ("rhine-lyric-next",br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5"><path d="M19 5v14M5 5l11 7L5 19Z"/></svg>"#.as_slice(),RhineAction::Next)
                ].into_iter().map(|(id,glyph,action)|self.button(id,"",UiAction::Emit(action),cx).p(px(if portrait{8.}else{10.})).child(twilight_ui::ui_svg_icon(glyph,px(20.),if id=="rhine-lyric-play"{p.accent}else{p.ink})))))
                .child(div().flex_1().flex().justify_end().child(div().when(self.lyric_timeline.translations, |d|d.child(self.button("rhine-lyric-translation",if self.translated{"译文 ON"}else{"译文 OFF"},UiAction::Translation,cx).px_0().text_size(px(if portrait{10.}else{12.})))))));

        div()
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(width))
            .h(px(height))
            .child(header)
            .child(body)
            .child(transport)
            .into_any_element()
    }
}
impl Render for RhineView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.settings_tick(window, cx);
        self.settings_focus_restore(window, cx);
        let viewport = window.viewport_size();
        let w = f32::from(viewport.width);
        let h = f32::from(viewport.height);
        self.locate_viewport = [w, h];
        let located_album = self.selected_album().map(|a| a.id.clone());
        self.locate.tick(
            located_album.as_deref(),
            self.mode == ReadingMode::Album && !self.tab_about && self.workspace.is_none(),
            [w, h],
            self.preferences.motion_speed,
            &self.detail_scroll,
            window,
            cx,
        );
        let portrait = w / h < 1.05;
        let s = 1.;
        let p = Palette::from_tone(self.preferences.theme);
        let now = Instant::now();
        // GPUI's blur callbacks describe active platform focus. Logical Tab
        // focus can also leave this handle while a window is hidden/inactive.
        if self.developer.comparing && !self.developer_compare_focused(window) {
            self.developer_release(cx);
        }
        let dt = now
            .duration_since(self.previous_frame)
            .as_secs_f32()
            .min(0.05);
        self.previous_frame = now;
        self.tick_detail_switch(dt, cx);
        self.frame_sample.1 += 1;
        let sample_seconds = now.duration_since(self.frame_sample.0).as_secs_f64();
        if sample_seconds >= 1.5 {
            self.sample_fps =
                Some((f64::from(self.frame_sample.1) / sample_seconds).round() as u32);
            self.frame_sample = (now, 0);
        }
        if (self.workspace == Some(WorkspacePage::Metadata)
            || self.settings_active()
            || self.mode == ReadingMode::Album)
            && self.metadata_running()
            && self.metadata_poll.elapsed().as_secs_f32() >= 1.
            && !self.pending_requests.contains_key("music.metadata.operate")
        {
            self.metadata_poll = now;
            self.host(
                "music.metadata.operate",
                serde_json::json!({"operation":"status","body":{}}),
                cx,
            );
        }
        if self.lyric_thumb.is_none() && self.lyric_browse_until.is_some_and(|until| now >= until) {
            self.lyric_browse_until = None;
            self.lyric_follow.resume();
        }
        self.opening.advance(
            dt,
            self.ready && self.asset.is_some(),
            self.error.is_some(),
            self.preferences.reduced,
        );
        self.scene.intro = self
            .opening
            .entering()
            .then(|| (self.opening.entry - 1.8).max(0.));
        if let Some(album) = self.selected_album().cloned() {
            if !self.scene.selected_covers.contains_key(&album.id)
                && self
                    .scene
                    .covers
                    .get(&album.id)
                    .is_none_or(|cover| cover.revision & 0x1000_0000_0000_0000 != 0)
            {
                let cover = twilight_gpu_fx::rhine::generated_album_cover(
                    &album.id,
                    &album.title,
                    &album.artist,
                    window,
                );
                Arc::make_mut(&mut self.scene.covers)
                    .insert(album.id.clone(), cover.thumbnail(256));
                self.set_selected_cover(album.id, cover, cx);
            }
        }
        let mut frame = self.scene.frame(w, h, dt);
        if !self.preferences.use_default_covers {
            let missing = frame
                .visible_albums()
                .filter(|id| !self.scene.covers.contains_key(*id))
                .take(2)
                .map(str::to_owned)
                .collect::<Vec<_>>();
            for id in missing {
                if let Some(album) = self.albums.iter().find(|a| a.id == id) {
                    let cover = twilight_gpu_fx::rhine::generated_album_cover(
                        &album.id,
                        &album.title,
                        &album.artist,
                        window,
                    )
                    .thumbnail(256);
                    Arc::make_mut(&mut self.scene.covers).insert(id, cover);
                }
            }
            frame.covers = self.scene.covers.clone();
        }
        let entering = self.opening.active();
        if self.mode != ReadingMode::Shelf || self.scene.overview || self.workspace.is_some() {
            self.title_state.suspend();
            self.rolling.clear();
        }
        let mut root = div()
            .id("rhine-experience")
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(p.page)
            .text_color(p.ink)
            .font_family("MiSans")
            .track_focus(&self.focus)
            .tab_stop(true)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |v, e: &MouseDownEvent, window, cx| {
                    cx.emit(RhineAction::AudioUnlock);
                    v.wheel_remainder = 0.;
                    // Child controls take their own focus before this handler.
                    // Their clicks must not also begin a shelf ray-pick/drag.
                    if window.default_prevented() || v.workspace.is_some() || v.opening.active() {
                        v.pointer_down = None;
                        v.pointer_last = None;
                        return;
                    }
                    let position = e.position;
                    let stage = if portrait {
                        f32::from(position.y) < h * 0.45
                    } else {
                        f32::from(position.x) < w * 0.56
                    };
                    if v.mode == ReadingMode::Shelf || stage {
                        v.pointer_down = Some((position, v.scene.inspection_rotation));
                        v.pointer_last = Some(position);
                    }
                }),
            )
            .on_mouse_move(cx.listener(|v, e: &MouseMoveEvent, _, cx| {
                if let Some((from, offset, ratio)) = v.settings.bar_drag {
                    v.settings_scroll_drag(offset + (f32::from(e.position.y) - from) * ratio, cx);
                    return;
                }
                if v.settings.drag.is_some() {
                    v.settings_drag(e.position, cx);
                    return;
                }
                if v.developer_move(e.position, cx) {
                    return;
                }
                if let Some((from, offset, ratio)) = v.lyric_thumb {
                    v.browse_lyrics(offset + (f32::from(e.position.y) - from) * ratio);
                    cx.notify();
                    return;
                }
                if let Some(drag) = &mut v.lyric_seek {
                    let duration = v.playback.clock.as_ref().map_or(0., |c| c.duration);
                    drag.move_to(f32::from(e.position.x), v.lyric_seek_bounds.get(), duration);
                    cx.notify();
                    return;
                }
                if v.pointer_down.is_some()
                    && e.dragging()
                    && v.mode != ReadingMode::Shelf
                    && v.workspace.is_none()
                {
                    if let Some(previous) = v.pointer_last {
                        v.scene.inspection_rotation = (v.scene.inspection_rotation
                            + f32::from(e.position.x - previous.x) * 0.004)
                            .clamp(-0.8, 0.8);
                        cx.notify();
                    }
                    v.pointer_last = Some(e.position);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |v, e: &MouseUpEvent, _, cx| {
                    if v.settings.bar_drag.take().is_some() {
                        cx.notify();
                        cx.stop_propagation();
                        return;
                    }
                    if v.settings.drag.take().is_some() {
                        cx.notify();
                        cx.stop_propagation();
                        return;
                    }
                    if v.developer_release(cx) {
                        cx.stop_propagation();
                        return;
                    }
                    if v.lyric_thumb.take().is_some() {
                        cx.stop_propagation();
                        return;
                    }
                    if let Some(drag) = v.lyric_seek.take() {
                        if let Some(seconds) = drag.committed() {
                            v.act(UiAction::Seek(seconds), cx);
                        }
                        cx.notify();
                        cx.stop_propagation();
                        return;
                    }
                    let Some((start, _)) = v.pointer_down.take() else {
                        return;
                    };
                    v.pointer_last = None;
                    if v.workspace.is_some() || v.mode != ReadingMode::Shelf || v.opening.active() {
                        return;
                    }
                    let dx = f32::from(e.position.x - start.x);
                    let dy = f32::from(e.position.y - start.y);
                    if dx * dx + dy * dy > 36. {
                        return;
                    }
                    let frame = v.scene.frame(w, h, 0.);
                    if let Some(cell) =
                        frame.pick(f32::from(e.position.x), f32::from(e.position.y), w, h)
                    {
                        v.scene.selected = cell;
                        v.scene.overview = false;
                        v.remember_selection(cx);
                        cx.emit(RhineAction::UiSound {
                            cue: RhineSoundCue::Tick,
                            pan: 0.,
                            gain: 1.,
                        });
                        cx.notify();
                    }
                }),
            )
            .on_scroll(cx.listener(|v, e: &ScrollEvent, _, cx| {
                if v.workspace.is_some()
                    || v.mode != ReadingMode::Shelf
                    || v.opening.active()
                    || e.modifiers.control
                    || e.modifiers.shift
                {
                    v.wheel_remainder = 0.;
                    return;
                }
                let delta = e.delta.pixel_delta(px(16.));
                let x = f32::from(delta.x);
                let y = -f32::from(delta.y);
                if !y.is_finite() || !x.is_finite() || x.abs() >= y.abs() {
                    v.wheel_remainder = 0.;
                    return;
                }
                let now = Instant::now();
                let lane = v.scene.selected.lane;
                if v.wheel_last.is_none_or(|(last, context)| {
                    now.duration_since(last).as_millis() > 200 || context != lane
                }) || v.wheel_remainder.signum() != y.signum()
                {
                    v.wheel_remainder = 0.;
                }
                v.wheel_last = Some((now, lane));
                v.wheel_remainder += y.clamp(-144., 144.);
                let steps = (v.wheel_remainder / 48.).trunc() as i32;
                v.wheel_remainder -= steps as f32 * 48.;
                let steps = v.row_navigation_step(steps);
                if steps != 0 {
                    v.scene.navigate(0, steps);
                    v.remember_selection(cx);
                    cx.emit(RhineAction::UiSound {
                        cue: RhineSoundCue::Tick,
                        pan: 0.,
                        gain: 1.,
                    });
                    cx.notify();
                }
                cx.stop_propagation();
            }))
            .on_key_down(cx.listener(|v, e: &KeyDownEvent, window, cx| {
                cx.emit(RhineAction::AudioUnlock);
                // The standalone experience follows the same traversal as the
                // desktop host. Consume Tab so the host cannot traverse twice.
                if e.keystroke.key == "tab"
                    && !e.keystroke.modifiers.control
                    && !e.keystroke.modifiers.platform
                    && !e.keystroke.modifiers.alt
                {
                    if e.keystroke.modifiers.shift {
                        window.focus_prev(cx);
                    } else {
                        window.focus_next(cx);
                    }
                    window.prevent_default();
                    cx.stop_propagation();
                    return;
                }
                if twilight_ui::settings_text_input::is_editing(window, cx) {
                    return;
                }
                if v.workspace.is_some() {
                    if e.keystroke.key == "escape" {
                        v.back(cx);
                    }
                    cx.stop_propagation();
                    return;
                }
                if v.opening.active() {
                    if matches!(e.keystroke.key.as_str(), "enter" | "escape") {
                        v.skip_opening(cx);
                    }
                    cx.stop_propagation();
                    return;
                }
                let action = match e.keystroke.key.as_str() {
                    "escape" => Some(UiAction::Back),
                    "enter" => Some(UiAction::Open),
                    "space" => Some(UiAction::Emit(RhineAction::TogglePlayback)),
                    "up" => Some(UiAction::Navigate(0, -1)),
                    "down" => Some(UiAction::Navigate(0, 1)),
                    "left" => Some(UiAction::Navigate(-1, 0)),
                    "right" => Some(UiAction::Navigate(1, 0)),
                    "v" => Some(UiAction::Overview),
                    "l" => Some(UiAction::Lyrics),
                    _ => None,
                };
                if let Some(action) = action {
                    let mode = v.mode;
                    v.act(action, cx);
                    if v.mode != mode && v.workspace.is_none() {
                        window.focus(&v.focus, cx);
                    }
                    cx.stop_propagation();
                }
            }));
        if let Some(asset) = &self.asset {
            let surface: Arc<dyn CustomGpuSurface> = Arc::new(ArchiveSurface {
                asset: asset.clone(),
                frame: frame.clone(),
                cache: self.gpu_cache.clone(),
            });
            root = root.child(gpui::surface(surface).size_full().absolute().inset_0());
        }
        if frame.overview > 0.001 {
            root = root.child(super::vignette::archive_veil(
                w,
                h,
                portrait,
                self.preferences.theme,
                frame.overview,
                false,
            ));
        }
        if self.scene.overview && (portrait || self.preferences.artist_grid_all_ratios) {
            root = root.child(
                twilight_ui::BackdropBlur::new("rhine-overview-frost", px(4. * frame.overview))
                    .rounded_filter(px(0.), 0.95),
            );
        }
        // The album menu, its caption and the reading curtain leave together.
        // Through the uncovered archive the two physical discs remain visible.
        let menu_alpha = if self.mode == ReadingMode::Album {
            self.detail_switch.opacity
        } else {
            1.
        };
        self.redaction.begin_frame(
            dt * self.preferences.motion_speed,
            self.mode == ReadingMode::Album
                && frame.detail > 0.95
                && self.scene.handoff_settled()
                && self.detail_switch.pending.is_none(),
            self.preferences.reduced,
        );
        if menu_alpha < 1. {
            root = root.child(super::vignette::archive_veil(
                w,
                h,
                portrait,
                self.preferences.theme,
                1. - menu_alpha,
                true,
            ));
        }
        if self.mode == ReadingMode::Album {
            root = root.child(super::vignette::album_veil(
                w,
                h,
                portrait,
                self.preferences.theme,
                menu_alpha,
            ));
        }
        // Original reading veil belongs to the UI; the scene remains continuous.
        if self.mode == ReadingMode::Album {
            // Album's curtain is distinct from the Lyrics reader. The night
            // desktop scene has no opaque curtain, as in the source pseudo-element.
            let veil = if portrait {
                let start = if self.preferences.theme == ArchiveTone::Day {
                    h * 0.5 - 34.
                } else {
                    h * 0.46
                };
                div().absolute().inset_0().bg(linear_gradient(
                    180.,
                    linear_color_stop(p.page.opacity(0.), start / h),
                    linear_color_stop(p.page, (start + 34.) / h),
                ))
            } else {
                div().absolute().inset_0().bg(linear_gradient(
                    90.,
                    linear_color_stop(p.page.opacity(0.), 0.5),
                    linear_color_stop(
                        p.page
                            .opacity(if self.preferences.theme == ArchiveTone::Day {
                                1.
                            } else {
                                0.
                            }),
                        0.7,
                    ),
                ))
            };
            root = root.child(veil.opacity(menu_alpha));
        } else if self.mode == ReadingMode::Lyrics {
            root = root.child(
                div()
                    .absolute()
                    .opacity(menu_alpha)
                    .left(relative(if portrait {
                        0.
                    } else if self.mode == ReadingMode::Lyrics {
                        0.35
                    } else {
                        0.40
                    }))
                    .top(px(if portrait { h * 0.36 - 25. } else { 0. }))
                    .right_0()
                    .bottom_0()
                    .bg(linear_gradient(
                        if portrait { 180. } else { 90. },
                        linear_color_stop(p.page.opacity(0.), 0.),
                        linear_color_stop(p.page, if portrait { 0.08 } else { 0.30 }),
                    )),
            );
        } else if !self.scene.overview {
            root = root.child(super::vignette::shelf_veil(
                w,
                h,
                portrait,
                self.preferences.theme,
            ));
        }
        if self.opening.show_ui() {
            let mut controls = div()
                .absolute()
                .inset_0()
                .opacity(self.opening.ui_opacity());
            controls = controls.child(self.header(w, s, portrait, window, cx));
            if self.mode == ReadingMode::Shelf {
                if !self.scene.overview {
                    controls = controls
                        .child(
                            div()
                                .absolute()
                                .left(px(super::chrome::page_edge(w, portrait)))
                                .top(px(super::chrome::view_top(w, portrait) + 40.))
                                .text_size(px(10. * s))
                                .text_color(p.muted)
                                .child(self.status.clone()),
                        )
                        .child(self.overview_toggle(w, portrait, window, cx));
                }
                controls = if self.scene.overview {
                    controls.child(self.overview(w, h, s, &frame, dt, cx))
                } else {
                    controls.child(self.shelf(w, h, s, portrait, dt, window, cx))
                };
            } else {
                controls = controls.child(
                    self.button("rhine-back", "", UiAction::Back, cx)
                        .absolute()
                        .opacity(menu_alpha)
                        .left(px(super::chrome::page_edge(w, portrait)))
                        .top(px(if portrait {
                            118.
                        } else if w <= 700. {
                            87.
                        } else if w <= 1100. {
                            91.
                        } else if w >= 1700. {
                            144.
                        } else {
                            112.
                        }))
                        .px_0()
                        .py_0()
                        .flex()
                        .items_center()
                        .gap(px(if w <= 700. { 16. } else { 25. }))
                        .text_size(px(if self.mode == ReadingMode::Lyrics {
                            11.
                        } else {
                            16.
                        }))
                        .line_height(px(if self.mode == ReadingMode::Lyrics {
                            16.
                        } else {
                            22.
                        }))
                        .child(
                            crate::home_text::TrackedText::new(
                                "rhine-reader-back-label",
                                if self.mode == ReadingMode::Lyrics {
                                    "← 返回原位置"
                                } else {
                                    "← 返回专辑架"
                                },
                            )
                            .tracking(px(
                                if self.mode == ReadingMode::Lyrics {
                                    0.
                                } else {
                                    0.4
                                },
                            )),
                        )
                        .child(
                            div()
                                .text_size(px(9.))
                                .text_color(p.muted)
                                .border_1()
                                .border_color(p.line)
                                .px(px(3.))
                                .py(px(1.))
                                .child("ESC"),
                        ),
                );
                controls = if self.mode == ReadingMode::Lyrics {
                    controls.child(self.lyrics_view(w, h, s, portrait, dt, window, cx))
                } else {
                    controls.child(
                        div()
                            .absolute()
                            .inset_0()
                            .opacity(self.detail_switch.opacity)
                            .child(self.album_detail(
                                w,
                                h,
                                s,
                                portrait,
                                frame.detail > 0.95
                                    && self.scene.handoff_settled()
                                    && !self.detail_switch.active,
                                cx,
                            )),
                    )
                };
                if self.mode == ReadingMode::Album {
                    controls = controls.child(self.album_caption(w, h, portrait, menu_alpha));
                } else {
                    controls = controls.child(
                        div()
                            .absolute()
                            .opacity(menu_alpha)
                            .left(px(if portrait {
                                w * 0.25
                            } else if self.mode == ReadingMode::Lyrics {
                                w * 0.08
                            } else {
                                33.
                            }))
                            .top(px(if portrait {
                                h * 0.30
                            } else if self.mode == ReadingMode::Lyrics {
                                h * 0.78
                            } else {
                                h - 118.
                            }))
                            .w(px(if portrait {
                                w * 0.5
                            } else if self.mode == ReadingMode::Lyrics {
                                w * 0.26
                            } else {
                                220.
                            }))
                            .when(portrait || self.mode == ReadingMode::Lyrics, |d| {
                                d.text_center()
                            })
                            .text_size(px(if portrait { 8. } else { 11. }))
                            .text_color(p.muted)
                            .child(if self.mode == ReadingMode::Lyrics {
                                "AUDIO ARCHIVE / LIVE".to_owned()
                            } else {
                                format!(
                                    "ALBUM / {:03}",
                                    self.albums
                                        .iter()
                                        .position(|a| Some(a.id.as_str())
                                            == self.scene.album_at(self.scene.selected))
                                        .unwrap_or(0)
                                        + 1
                                )
                            })
                            .child(
                                div()
                                    .mt(px(if portrait { 3. } else { 9. }))
                                    .text_size(px(if portrait { 9. } else { 10. }))
                                    .child("拖动 CD，查看完整封面"),
                            ),
                    );
                }
            }
            if !portrait || self.mode != ReadingMode::Lyrics {
                controls = controls.child(
                    div()
                        .absolute()
                        .bottom(px(13.))
                        .left(px(super::chrome::page_edge(w, portrait)))
                        .right(px(super::chrome::page_edge(w, portrait)))
                        .flex()
                        .justify_between()
                        .text_size(px(if w <= 700. {
                            6.
                        } else if w <= 1100. {
                            7.
                        } else {
                            8.
                        }))
                        .text_color(p.muted)
                        .child(if self.demo.active {
                            "LOCAL COLLECTION  ·  DEMONSTRATION".into()
                        } else {
                            format!(
                                "LOCAL COLLECTION  ·  {} ALBUMS / {} TRACKS",
                                self.albums.len(),
                                self.catalog_track_count
                            )
                        })
                        .child({
                            let version = self
                                .archive_version
                                .as_deref()
                                .map(|v| format!(" / V{v}"))
                                .unwrap_or_default();
                            if self.scene.overview || self.mode == ReadingMode::Lyrics {
                                String::new()
                            } else {
                                match self.sample_fps {
                                    Some(fps) => format!(
                                        "{fps} FPS / {}{version}",
                                        if self.preferences.theme == ArchiveTone::Night {
                                            "月影"
                                        } else {
                                            "晨雾"
                                        }
                                    ),
                                    None => format!("GPUI / LOCAL{version}"),
                                }
                            }
                        }),
                );
            }
            if !self.scene.overview
                && (self.preferences.developer_mode || self.preferences.motion_debug)
            {
                controls = controls.child(self.developer_view(w, h, portrait, window, cx));
            }
            if let Some(page) = self.workspace {
                controls = if page == WorkspacePage::Appearance {
                    controls.child(self.settings_view(w, h, window, cx))
                } else {
                    controls.child(self.workspace_view(page, w, h, s, window, cx))
                };
            }
            root = root.child(controls);
        } else {
            root = root.child(self.opening_view(w, h, cx));
        }
        if self.mode == ReadingMode::Lyrics
            && self.reader_notice_until.is_some_and(|until| now < until)
        {
            root = root.child(
                div()
                    .absolute()
                    .bottom(px(24.))
                    .w_full()
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .bg(p.ink)
                            .text_color(p.panel)
                            .text_size(px(if portrait { 10. } else { 11. }))
                            .px(px(18.))
                            .py(px(12.))
                            .child("这张专辑或歌曲已不在当前音乐库中，请刷新音乐库后重试。"),
                    ),
            );
        }
        if self.album_notice_active() {
            root = root.child(self.album_notice(w, portrait));
            window.request_animation_frame();
        }
        if self.detail_switch.active
            || self.locate.active()
            || !self.preferences.reduced
            || entering
            || self.mode == ReadingMode::Lyrics
            || (self.mode == ReadingMode::Album && self.metadata_running())
        {
            window.request_animation_frame();
        }
        root
    }
}
pub(super) fn time(seconds: f64) -> String {
    let value = seconds.max(0.) as u64;
    format!("{}:{:02}", value / 60, value % 60)
}
pub(super) fn formats(album: &Album) -> String {
    let mut formats = album
        .tracks
        .iter()
        .map(|t| t.format.as_str())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>();
    formats.sort();
    formats.dedup();
    formats.join(" / ")
}
