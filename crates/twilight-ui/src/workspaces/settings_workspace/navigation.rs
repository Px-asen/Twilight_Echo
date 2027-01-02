//! SettingsLayout.css: a fixed category rail on desktop; sticky search and select at ≤900 px.
use super::*;
use crate::controls::{BohrSelect, SelectOption};

#[derive(Clone, Copy)]
pub(super) struct NavigationLayout {
    pub compact: bool,
    /// The default preset's rail: no card behind it and shorter rows.
    pub echo: bool,
    wide: bool,
    width: f32,
    height: f32,
}
impl NavigationLayout {
    pub(super) fn new(viewport: gpui::Size<Pixels>) -> Self {
        let width = viewport.width.as_f32();
        Self {
            compact: width <= 900.,
            echo: false,
            wide: width > 1360.,
            width,
            height: viewport.height.as_f32(),
        }
    }
    fn padding(self) -> f32 {
        if self.compact {
            8.
        } else if self.wide || self.echo {
            0.
        } else {
            12.
        }
    }
    fn strip_height(self) -> f32 {
        let (pitch, gap) = if self.echo { (super::echo::ROW + super::echo::ROW_GAP, super::echo::ROW_GAP) } else { (50., 6.) };
        (self.height - 176.).clamp(0., ALL_SETTINGS_SECTIONS.len() as f32 * pitch - gap)
    }
    pub(super) fn left(self) -> f32 {
        ((self.width - 1120.) / 4. + 16.).max(32.)
    }
    pub(super) fn top(self) -> f32 {
        (self.height - self.strip_height() - if self.wide { 56. } else { 74. }) / 2.
    }
}
impl SettingsPageView {
    pub(super) fn render_navigation(
        &self,
        layout: NavigationLayout,
        pal: &WorkspacePalette,
        scroll: &gpui::Entity<SettingsScrollState>,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui::Div {
        let locale = crate::ActiveLocaleState::current(cx);
        let dark = pal.is_dark;
        let viewport = window.viewport_size();
        let wallpaper_sample = crate::theme_cx::ActiveThemeState::nova_wallpaper(window, cx)
            .and_then(|wall| wall.navigation_ink([0., 80., 320., viewport.height.as_f32() - 80.], dark));
        let ink = pal.fg;
        let muted = wallpaper_sample.map(|sample| sample.ink).unwrap_or_else(|| {
            crate::theme_cx::ActiveThemeState::try_global(cx)
                .and_then(|t| t.tokens.color_opt("settings.navigation.text"))
                .unwrap_or(pal.fg_muted)
        });
        let on_search = self.actions.on_search_change.clone();
        let on_search_key = self.actions.on_search_key.clone();
        let on_search_enter = on_search_key.clone();
        let search_rows = search_settings_items(&self.model.search_query);

        let glass = crate::ActiveThemeState::for_window(window, cx)
            .is_some_and(|t| t.liquid_glass.settings_navigation_enabled);
        let radius = px(if layout.compact { 20. } else { 18. });
        let padding = layout.padding();
        let sidebar_bg = wallpaper_sample.map_or(pal.card_bg.opacity(0.42), |sample| sample.backing);
        let show_surface = glass || wallpaper_sample.is_some();
        let mut sidebar = div()
            .relative()
            .when(layout.compact, |e| e.w_full())
            .when(!layout.compact, |e| e.w(px(if locale.is_en() { 220. } else { 192. })))
            .p(px(padding))
            .when(show_surface, |e| e.rounded(radius).bg(sidebar_bg))
            .when(!show_surface && padding > 0., |e| {
                e.rounded(px(if layout.compact { 20. } else { 16. }))
                    .bg(pal.card_bg)
            })
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(if layout.compact { 8. } else { 6. }))
            .child(
                div()
                    .mb(px(if layout.compact {
                        0.
                    } else if layout.wide {
                        10.
                    } else {
                        4.
                    }))
                    .w_full()
                    .on_children_prepainted(|b,_,cx| crate::audit::record("settings-search-input".into(), b, cx))
                    .child(
                        SearchField::new(
                            format!("{}-search", self.id),
                            self.model.search_query.clone(),
                        )
                        .settings_style()
                        .placeholder(crate::l(locale, "搜索设置", "Search settings"))
                        .on_navigation_key(move |key, w, a| {
                            if let Some(callback) = &on_search_key {
                                callback(key.into(), w, a);
                            }
                        })
                        .on_submit(move |_, w, a| {
                            if let Some(callback) = &on_search_enter {
                                callback("enter".into(), w, a);
                            }
                        })
                        .on_change(move |q, w, a| {
                            if let Some(cb) = &on_search {
                                cb(q, w, a);
                            }
                        }),
                    ),
            );

        if !self.model.search_query.trim().is_empty() {
            let below_search = f32::from(window.viewport_size().width) <= 1360.;
            let selected_bg = pal.primary.opacity(if dark { 0.14 } else { 0.1 });
            let selected_fg = if dark {
                rgb(0x85a8f4).into()
            } else {
                pal.primary
            };
            let popup_fg = if dark {
                rgba(0xe2e8f0e0).into()
            } else {
                pal.fg
            };
            let popup_muted = if dark {
                rgba(0x94a3b8b8).into()
            } else {
                pal.fg_muted
            };
            let popup_height = (f32::from(window.viewport_size().height) * 0.56).min(520.);
            let needs_scrollbar = search_rows.len() as f32 * 38. + 12. > popup_height;
            let mut popup = div()
                .id("settings-search-results")
                .track_scroll(&scroll.read(cx).search_handle)
                .w(px(if layout.compact {
                    layout.width - 58.
                } else if below_search {
                    168.
                } else {
                    300.
                }))
                .max_h(px(popup_height))
                .overflow_y_scroll()
                .p(px(6.))
                .rounded(px(14.))
                .border(px(window.scale_factor().floor() / window.scale_factor()))
                .border_color(pal.card_border)
                .bg(pal.card_bg)
                .shadow(vec![gpui::BoxShadow {
                    color: gpui::Hsla::from(rgb(0)).opacity(0.42),
                    offset: gpui::point(px(0.), px(18.)),
                    blur_radius: px(40.),
                    spread_radius: px(0.),
                    inset: false,
                }])
                .flex()
                .flex_col()
                .gap(px(2.))
                // Chromium reserves ten CSS pixels for its scrollable result list.
                .pr(px(if needs_scrollbar { 16. } else { 6. }));
            if search_rows.is_empty() {
                // Empty search is the source's compact status label, not a result list.
                popup = div().id("settings-search-empty")
                    .when(below_search, |p| p.w(px(if layout.compact {layout.width-58.} else {168.})))
                    .px(px(14.)).py(px(10.))
                    .border(px(window.scale_factor().floor()/window.scale_factor()))
                    .border_color(rgba(0x9ca3af8c)).border_dashed().rounded(px(12.))
                    .bg(pal.card_bg).text_color(popup_muted).text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD).line_height(px(16.)).whitespace_nowrap()
                    .child(crate::l(locale,"没有找到匹配的设置","No matching settings found"));
            }
            for (index, item) in search_rows.iter().enumerate() {
                let callback = self.actions.on_select_section.clone();
                let hover = self.actions.on_search_hover.clone();
                let section = item.section;
                let anchor = Some(if item.id.is_empty() { search_target::SECTION } else { item.id }.to_owned());
                let id = format!("settings-search-result-{index}");
                let audit_id = id.clone();
                popup = popup.child(
                    div()
                        .on_children_prepainted(move |bounds, _, cx| {
                            crate::audit::record(audit_id.clone(), bounds, cx)
                        })
                        .id(id)
                        .min_h(px(36.))
                        .flex_shrink_0()
                        .px(px(10.))
                        .py(px(6.))
                        .rounded(px(9.))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .bg(if index == self.model.search_selected {
                            selected_bg
                        } else {
                            gpui::Hsla::transparent_black()
                        })
                        .text_color(if index == self.model.search_selected {
                            selected_fg
                        } else {
                            popup_fg
                        })
                        .when(index == self.model.search_selected, |item| {
                            item.shadow(vec![gpui::BoxShadow {
                                color: pal.primary,
                                offset: gpui::point(px(2.), px(0.)),
                                blur_radius: px(0.),
                                spread_radius: px(0.),
                                inset: true,
                            }])
                        })
                        .cursor_pointer()
                        .on_hover(move |entered, window, cx| {
                            if *entered && let Some(callback) = &hover {
                                callback(index, window, cx);
                            }
                        })
                        .hover(move |s| s.bg(selected_bg).text_color(selected_fg))
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &callback {
                                cb(section, anchor.clone(), w, a);
                            }
                        })
                        .child(
                            div()
                                .w(px(16.))
                                .flex_shrink_0()
                                .child(settings_section_icon(
                                    section,
                                    px(13.),
                                    pal.primary.opacity(0.9),
                                )),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_ellipsis()
                                .text_size(px(13.))
                                .font_weight(FontWeight(550.))
                                .line_height(px(21.45))
                                .child(localized_search_title(item, locale)),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(11.))
                                .font_weight(FontWeight::MEDIUM)
                                .line_height(px(18.15))
                                .text_color(popup_muted)
                                .child(if item.id.is_empty() {
                                    crate::l(locale, "分类", "Section")
                                } else {
                                    section.info().localized_label(locale)
                                }),
                        ),
                );
            }
            sidebar = sidebar.child(
                div()
                    .absolute()
                    .top(px(layout.padding()))
                    .left(px(layout.padding()))
                    .h_0()
                    .w_full()
                    .child(
                        gpui::deferred(
                            gpui::anchored()
                                .snap_to_window()
                                .anchor(gpui::Anchor::TopLeft)
                                .offset(if below_search {
                                    gpui::point(px(0.), px(48.))
                                } else {
                                    gpui::point(px(206.), px(0.))
                                })
                                .child(div().occlude()
                                    .on_children_prepainted(|bounds,_,cx|crate::audit::record("settings-search-popup".into(),bounds,cx))
                                    .child(popup.css_scope("div", if search_rows.is_empty(){&["settings-nav-empty"]}else{&["settings-nav-results"]}))),
                        )
                        .with_priority(20),
                    ),
            );
        }

        if layout.compact {
            let menu = window.use_keyed_state("settings-category-menu", cx, |_, _| false);
            let is_open = *menu.read(cx);
            let toggle = menu.clone();
            let dismiss = menu.clone();
            let on_select = self.actions.on_select_section.clone();
            let select = BohrSelect::new(
                "settings-category",
                self.model.active_section.info().id_str,
                ALL_SETTINGS_SECTIONS
                    .iter()
                    .map(|s| SelectOption::new(s.id_str, s.localized_label(locale)))
                    .collect(),
            )
            .settings_style()
            .w_full()
            .open(is_open)
            .on_toggle(move |open, _, cx| {
                toggle.update(cx, |s, cx| {
                    *s = open;
                    cx.notify();
                })
            })
            .on_menu_outside(move |_, _, cx| {
                dismiss.update(cx, |s, cx| {
                    *s = false;
                    cx.notify();
                })
            })
            .on_select(move |id, w, cx| {
                menu.update(cx, |s, cx| {
                    *s = false;
                    cx.notify();
                });
                if let Some(sec) = ALL_SETTINGS_SECTIONS
                    .iter()
                    .find(|s| s.id_str == id.as_ref())
                    && let Some(cb) = &on_select
                {
                    cb(sec.key, None, w, cx);
                }
            });
            return sidebar.child(select);
        }
        let focus = window.use_keyed_state("settings-category-focus", cx, |_, cx| {
            ALL_SETTINGS_SECTIONS
                .iter()
                .map(|_| cx.focus_handle())
                .collect::<Vec<_>>()
        });
        if let Some(f) = &self.echo {
            return sidebar.child(self.echo_strip(
                f, pal, layout.strip_height(), scroll, &focus, glass, wallpaper_sample, window, cx,
            ));
        }
        let mut categories = div()
            .id("settings-category-strip")
            .track_scroll(&scroll.read(cx).category_handle)
            .max_h(px(layout.strip_height()))
            .w_full()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(6.));
        for (index, sec) in ALL_SETTINGS_SECTIONS.iter().enumerate() {
            let active = self.model.active_section == sec.key;
            let key = sec.key;
            let audit_id = format!("settings-nav-{}", sec.id_str);
            let on_sel = self.actions.on_select_section.clone();
            let keyboard = on_sel.clone();
            let handles = focus.clone();
            let handle = focus.read(cx)[index].clone().tab_stop(active);
            categories = categories.child(
                div()
                    .on_children_prepainted(move |bounds, _, cx| {
                        crate::audit::record(audit_id.clone(), bounds, cx)
                    })
                    .id(ElementId::Name(SharedString::from(format!(
                        "{}-nav-{}",
                        self.id, sec.id_str
                    ))))
                    .w_full()
                    .h(px(44.0))
                    .flex_shrink_0()
                    .track_focus(&handle)
                    .tab_stop(active)
                    .role(gpui::Role::Button)
                    .aria_label(sec.localized_label(locale))
                    .focus_visible(|style| style.border_2().border_color(pal.primary))
                    .on_key_down(move |event, w, cx| {
                        let len = ALL_SETTINGS_SECTIONS.len();
                        let next = match event.keystroke.key.as_str() {
                            "home" => 0,
                            "end" => len - 1,
                            "down" | "right" => (index + 1) % len,
                            "up" | "left" => (index + len - 1) % len,
                            "enter" | "space" => index,
                            _ => return,
                        };
                        let target = handles.read(cx)[next].clone();
                        w.focus(&target, cx);
                        if let Some(cb) = &keyboard {
                            cb(ALL_SETTINGS_SECTIONS[next].key, None, w, cx);
                        }
                        w.prevent_default();
                        cx.stop_propagation();
                    })
                    .relative()
                    .px(px(if layout.wide { 16. } else { 12. }))
                    .rounded(px(14.0))
                    .when(active && glass, |d| d.child(crate::LiquidGlassBox::floating("settings-nav-lens", px(14.))
                        .absolute().inset_0().size_full().box_shadows(Vec::new())))
                    .bg(if active && !glass {
                        pal.card_bg
                    } else {
                        gpui::Hsla::transparent_black()
                    })
                    .when(active && !glass, |this| this.shadow(crate::theme_cx::settings_shadow(crate::ActiveThemeState::try_global(cx), dark, false)))
                    .border_1().border_color(gpui::Hsla::transparent_black())
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(if layout.wide { 12. } else { 8. }))
                    .cursor_pointer()
                    .hover(|s| if active { s } else { s.bg(rgba(0xffffff08)) })
                    .on_click(move |_, w, a| {
                        if let Some(cb) = &on_sel {
                            cb(key, None, w, a);
                        }
                    })
                    .when(active, |this| {
                        this.child(
                            div()
                                .absolute()
                                .left(px(5.0))
                                .top(px(11.0))
                                .w(px(3.0))
                                .h(px(22.0))
                                .rounded_full()
                                .bg(pal.primary),
                        )
                    })
                    .child(helpers::navigation_icon(
                        sec.key,
                        px(16.0),
                        if active {
                            pal.primary
                        } else {
                            muted.opacity(0.88)
                        },
                        window,
                        cx,
                    ))
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(if active {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::MEDIUM
                            })
                            .line_height(px(23.1))
                            .text_color(if active { ink } else { muted })
                            .child(sec.localized_label(locale)),
                    ),
            );
        }

        sidebar.child(categories)
    }
}

pub fn localized_search_title(item: &SettingsSearchItem, locale: crate::UiLocale) -> &'static str {
    if !locale.is_en() {
        return item.title;
    }
    if item.id.is_empty() {
        return item.section.info().localized_label(locale);
    }
    match item.id {
        "audio-restart" => "Restart Audio Engine",
        "windows-audio-restart" => "Restart Windows Audio Service",
        "appearance-workspace" => "Appearance Workspace",
        "audio-device" => "Output Device",
        "library-folders" => "Scan Folders",
        "genre-separators" => "Genre Separators",
        "metadata-new-imports" => "Auto-Enrich New Imports",
        "metadata-history" => "Backfill Existing Library Metadata",
        "metadata-language" => "Preferred Metadata Language",
        "metadata-ncm-fallback" => "NetEase Cloud Metadata Fallback",
        "metadata-acoustid" => "AcoustID Audio Fingerprints",
        "metadata-fanart" => "fanart.tv Artist Pictures",
        "metadata-sources" => "Metadata Sources",
        "watch-library" => "Watch Folders in Real Time",
        "lyrics-fallback" => "Online Lyrics Fallback (LRCLIB)",
        "watcher-status" => "Library Watcher Status",
        "library-rescan" => "Full Rescan",
        "check-login" => "Check NetEase Login at Startup",
        "ncm-listening-sync" => "Sync Listening History to NetEase",
        "system-media" => "System Media Controls (SMTC)",
        "taskbar-controls" => "Taskbar Thumbnail Controls",
        "discord" => "Discord Rich Presence",
        "remote-control" => "LAN Remote Control",
        "remote-pairing" => "Pairing PIN / Access URL",
        "track-activation" => "Track List Activation",
        "frontend-edition" => "Interface Style",
        "home-page-mode" => "Home Page Content Mode",
        "launch-at-login" => "Launch at Startup",
        "close-window" => "When Closing Main Window",
        "mini-taskbar" => "Show Mini Player in Taskbar",
        "onboarding" => "Welcome Tour",
        "settings-backup" => "Settings Backup",
        "reset-settings" => "Reset Defaults by Group",
        "plugin-settings" => "Plugin Settings",
        "developer-mode" => "Developer Mode",
        "telemetry-enabled" => "Anonymous Telemetry",
        "afterglow" => "Afterglow Mode",
        "unload-hidden-main-window" => "Release Hidden Window Memory",
        "diagnostics" => "Logs & Troubleshooting",
        "local-font" => "Local Font Name",
        "proxy-mode" => "Proxy Mode",
        "proxy-host" => "Proxy Host",
        "proxy-port" => "Proxy Port",
        "proxy-fallback" => "Allow Direct Connection on Proxy Failure",
        "audio-output" => "Output Mode",
        "dsd-output-mode" => "DSD Direct Routing",
        "exclusive-mode" => "Exclusive Mode",
        "exclusive-release" => "Auto-Release Exclusive Device",
        "software-volume" => "Software Volume",
        "autoMixMode" => "Twilight AutoMix",
        "autoMixStemMode" => "Stem Enhancement",
        "autoMixStemDevice" => "Stem Compute Device",
        "autoMixStemCacheMiB" => "Stem Cache Capacity",
        "gapless" => "Gapless Playback",
        "playback-resume" => "Resume Playback on Startup",
        "previous-action" => "Previous Button Behavior",
        "sleep-timer" => "Sleep Timer",
        "streaming-quality" => "NetEase Streaming Quality",
        "advanced-engine-parameters" => "Advanced Engine Parameters",
        "wasapi-push" => "WASAPI Exclusive Push Mode",
        "dsp-master" => "DSP Audio Effects",
        "clip-guard" => "Clip Guard",
        "volume-normalization" => "Volume Normalization (ReplayGain / Loudnorm)",
        "replaygain-preamp" => "Preamp",
        "replaygain-fallback" => "Fallback Gain",
        "replaygain-clip" => "ReplayGain Clip",
        "parametric-eq" => "Parametric EQ",
        "crossfeed" => "Headphone Crossfeed",
        "crossfeed-delay" => "Crossfeed Delay",
        "crossfeed-cutoff" => "Crossfeed Cutoff",
        "vst3-enabled" => "Enable VST3 Host",
        "vst3-paths" => "VST3 Search Folders",
        "vst3-catalog" => "Plugin Catalog Status",
        "cache-directory" => "Cache Directory",
        "cache-cover" => "Cover Cache",
        "cache-lyrics" => "Lyrics Cache",
        "cache-metadata" => "Track Info Cache",
        "cache-audio" => "Streaming Audio Cache",
        "bpm-analysis" => "Auto BPM Analysis",
        "cache-bpm" => "BPM Analysis Cache",
        "cache-loudness" => "Loudnorm / Loudness Cache",
        "cache-usage" => "Cache Usage",
        "hardware-acceleration" => "Hardware Acceleration",
        "window-transparency" => "System Window Transparency",
        "window-surface-opacity" => "Surface Opacity",
        "window-surface-blur" => "Surface Blur",
        "window-card-opacity" => "Card Opacity",
        "window-card-blur" => "Card Blur",
        "theme-studio" => "Custom Theme",
        "color-mode" => "Color Mode",
        "motion" => "UI Motion",
        "plugin-theme" => "Plugin Themes",
        "startup-experience" => "Full Interface",
        "accent-light" => "Light Accent Color",
        "accent-dark" => "Dark Accent Color",
        "background-editor" => "Background & Surface Material",
        "appearance-editor-73" => "Transparent Material",
        "appearance-editor-74" => "Text Contrast",
        "appearance-editor-75" => "Image Zoom",
        "appearance-editor-76" => "Unified Background",
        "appearance-editor-77" => "Per-Page Background Override",
        "cover-theme" => "Cover Theme Color",
        "global-font" => "UI Font",
        "font-rendering" => "Font Rendering",
        "ui-density" => "UI Density",
        "playing-lyrics" => "Player Page Lyrics",
        "lyrics-page-style" => "Now Playing Style",
        "lyrics-word-highlight" => "Word-by-Word Highlight",
        "appearance-editor-84" => "Card & Background Customization",
        "appearance-editor-85" => "Enable Custom Appearance",
        "appearance-editor-86" => "Card Blur Strength",
        "appearance-editor-87" => "Card Blur Saturation",
        "appearance-editor-88" => "Card Background Color",
        "appearance-editor-89" => "Card Border",
        "appearance-editor-90" => "Card Corner Radius",
        "appearance-editor-91" => "Card Shadow Strength",
        "appearance-editor-92" => "Card Hover Effect",
        "appearance-editor-93" => "Glass Specular Highlight",
        "appearance-editor-94" => "Background Blur & Darken",
        "appearance-editor-95" => "Background Blur",
        "appearance-editor-96" => "Background Brightness",
        "appearance-editor-97" => "Background Darken Overlay",
        "player-bar-mode" => "Player Bar Mode",
        "player-page-mode" => "Player Page Mode",
        "player-bar-layout" => "Player Bar Button Layout",
        "player-bar-visibility" => "Player Bar Visibility",
        "player-page-visibility" => "Player Page Visibility",
        "player-bar-threshold" => "Trigger Distance",
        "player-bar-delay" => "Hide Delay",
        "appearance-editor-105" => "Liquid Glass Material · Beta",
        "appearance-editor-106" => "Enable Liquid Glass · Beta",
        "appearance-editor-107" => "Highlight Follows Pointer",
        "desktop-enabled" => "Enable Desktop Lyrics",
        "desktop-font" => "Lyrics Font Family",
        "desktop-font-size" => "Font Size",
        "desktop-font-weight" => "Font Weight",
        "desktop-outline" => "Text Outline",
        "desktop-line-gap" => "Line Spacing",
        "desktop-lines" => "Display Lines",
        "desktop-writing" => "Writing Mode",
        "desktop-palette" => "Color Palette",
        "desktop-active-color" => "Played Color",
        "desktop-inactive-color" => "Unplayed Color",
        "desktop-background-opacity" => "Background Opacity",
        "desktop-shadow" => "Text Shadow",
        "desktop-align" => "Alignment",
        "desktop-width" => "Window Width",
        "desktop-height" => "Window Height",
        "desktop-on-top" => "Always on Top",
        "desktop-locked" => "Lock & Click Through",
        "desktop-translation" => "Show Translation",
        "desktop-romanization" => "Show Romanization",
        "local-shortcuts" => "In-App Shortcuts",
        "global-shortcuts" => "Global Shortcuts",
        "shortcut-status" => "Shortcut Status",
        "shortcut-bindings" => "Custom Keybindings",
        "media-keys" => "System Media Keys",
        "app-version" => "Version Info",
        "app-update" => "Check for Updates",
        "app-update-install" => "Download / Install Update",
        "project-support" => "Support Development",
        "project-links" => "Open Source Credits & Community",
        "language" => "Interface Language",
        "download-directory" => "Download Folder",
        "download-naming" => "Download File Naming",
        "download-metadata" => "Embed Metadata & Cover",
        "download-lyrics" => "Save Lyrics File",
        "personal-backup" => "Personal Data Backup & Migration",
        "mini-player" => "Mini Player",
        "compact-visualizer" => "Now Playing Bottom Spectrum (Compact Bar Only)",
        "dsd-compatible-route" => "DSD Compatibility Routing",
        "dsd-route-backend" => "Routing Backend",
        "dsd-route-device" => "Routing Device",
        "dsd-route-upsampling" => "Use Route for PCM→DSD Upsampling",
        "dsd-route-strict" => "Strict Direct Mode",
        "playback-policy" => "Continuous Playback Policy",
        "buffer-size" => "Buffer Size",
        "channel-routing" => "Channel Routing",
        "pcm-to-dsd" => "PCM to DSD",
        "dsd-rate-policy" => "DSD Sample Rate Policy",
        "sacd-program" => "SACD Channel Program",
        "fft-capture" => "Spectrum Capture",
        "lyrics-font" => "Player Lyrics Font",
        "lyrics-align" => "Player Lyrics Alignment",
        "lyrics-size" => "Player Lyrics Font Size",
        "lyrics-weight" => "Player Lyrics Font Weight",
        "lyrics-line-gap" => "Player Lyrics Line Spacing",
        "lyrics-dim" => "Unplayed Lyrics Dimming",
        "lyrics-focus" => "Lyrics Focus Lines",
        "lyrics-color" => "Player Lyrics Colors",
        "lyrics-customizer" => "Lyric Style",
        _ => item.title,
    }
}
