use super::super::WorkspacePalette;
use crate::native_style_scope::NativeStyleElement as _;
use super::SettingsPageView;
use super::bpm_cache_size_label;
use super::helpers::SectionColors;
use super::types::*;
use crate::controls::{
    BohrButton, BohrButtonSize, BohrButtonVariant, BohrSelect, BohrSwitch, BohrSwitchSize,
    SelectOption,
};
use crate::icons::prime_icon;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, ElementId, FontWeight, Hsla, InteractiveElement as _, IntoElement,
    ParentElement, SharedString, StatefulInteractiveElement as _, Styled, Window, div, px, rgb,
    rgba,
};
use twilight_theme::ThemeIconSlot;

pub fn download_naming_preview(naming: &str) -> &'static str {
    download_naming_preview_for(naming, crate::UiLocale::ZhCn)
}

pub fn download_naming_preview_for(naming: &str, locale: crate::UiLocale) -> &'static str {
    match naming.trim() {
        "artist-title" => crate::l(locale, "歌手 - 歌曲名", "Artist - Title"),
        "title-artist" => crate::l(locale, "歌曲名 - 歌手", "Title - Artist"),
        "title" => crate::l(locale, "歌曲名", "Title"),
        _ => crate::l(locale, "音源提供的文件名", "Provider filename"),
    }
}

impl SettingsPageView {
    pub(super) fn render_storage(
        &self,
        mut pane: gpui::Div,
        pal: &WorkspacePalette,
        sc: &SectionColors,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui::Div {
        let locale = crate::ActiveLocaleState::current(cx);
        let m = &self.model;
        let dark = sc.dark;
        let ink = if dark { rgb(0xf7f7f2) } else { rgb(0x1a1a1a) };
        let muted = if dark { rgb(0x9b9b9b) } else { rgb(0x64748b) };
        let card_bg = if dark { rgb(0x181818) } else { rgb(0xffffff) };
        let path_bg = if dark { rgb(0x121212) } else { rgb(0xf4f5f7) };
        let panel_bg = if dark {
            rgba(0xffffff05)
        } else {
            rgba(0x0f172a04)
        };
        let border_c =
            Hsla::from(if dark { rgb(0xffffff) } else { rgb(0x0f172a) }).opacity(0.1);
        let border_width = px(window.scale_factor().floor() / window.scale_factor());
        let control_shadow = vec![gpui::BoxShadow {
            color: Hsla::from(rgb(0)).opacity(if dark { 0.22 } else { 0.06 }),
            offset: gpui::point(px(0.), px(10.)),
            blur_radius: px(28.),
            spread_radius: px(0.),
            inset: false,
        }];

        let local_state = window.use_keyed_state("storage-local-ui", cx, |_, _| (false, false, false));
        let (local_details_open, local_naming_menu, local_audio_menu) = *local_state.read(cx);
        let has_cb = self.actions.on_storage.is_some();
        let details_open = if has_cb {
            m.cache_details_open
        } else {
            m.cache_details_open || local_details_open
        };
        let naming_menu_open = if has_cb {
            m.download_naming_menu_open
        } else {
            local_naming_menu
        };
        let audio_menu_open = if has_cb {
            m.cache_audio_menu_open
        } else {
            local_audio_menu
        };

        let section_heading = |title: &'static str| {
            div()
                .text_size(px(14.0))
                .line_height(px(21.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(ink)
                .mb(px(6.0))
                .child(title)
        };

        // SettingsLayout.css: only path rows stack at the 900px category breakpoint.
        let compact_paths = window.viewport_size().width <= px(900.);
        let row_item = |id: &'static str,
                        title: &str,
                        sub: &str,
                        right: AnyElement,
                        has_border: bool| {
            let stacked = compact_paths && matches!(id,"download-directory"|"cache-directory");
            self.target(
                id,
                div()
                    .w_full()
                    .child(
                        div()
                            .w_full()
                            .px(px(16.0))
                            .py(px(14.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(24.0))
                            .when(stacked,|d|d.flex_col().items_stretch().gap(px(12.)))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .flex_1()
                                    .when(stacked,|d|d.flex_none())
                                    .min_w_0()
                                    .child(
                                        div()
                                            .text_size(px(15.0))
                                            .line_height(px(21.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(ink)
                                            .child(title.to_owned()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .line_height(px(19.8))
                                            .text_color(muted)
                                            .child(sub.to_owned()),
                                    ),
                            )
                            .child(div().flex_shrink_0().when(stacked,|d|d.w_full()).child(right)),
                    )
                    .when(has_border, |this| {
                        this.child(div().h(px(1.0)).w_full().bg(border_c))
                    }),
            )
        };

        let path_box = |display: String| {
            div()
                .w(px(260.0))
                .when(compact_paths,|d|d.w_full())
                .h(px(34.0))
                .px(px(12.0))
                .rounded(px(9.0))
                .bg(path_bg)
                .border(border_width)
                .border_color(border_c)
                .flex()
                .items_center()
                .overflow_hidden()
                .child(
                    div()
                        .w_full()
                        .text_size(px(12.5))
                        .text_color(ink)
                        .text_ellipsis()
                        .child(display),
                )
        };

        let mut card = div()
            .w_full()
            .p(px(24.0))
            .rounded(px(20.0))
            .bg(card_bg)
            .border(border_width)
            .border_color(border_c)
            .shadow(control_shadow)
            .flex()
            .flex_col()
            .gap(px(18.0))
            .css_scope("section", &["glass-card","preview-section"]).css_id("storage");

        // Attention banner
        let attention_msg = if !m.storage_error.is_empty() {
            Some((m.storage_error.clone(), true))
        } else if m.cache_clear_pending || m.bpm_clear_pending || m.loudness_clear_pending {
            Some((crate::l(locale, "正在清理缓存…", "Clearing cache…").to_string(), false))
        } else {
            None
        };
        if let Some((msg, is_err)) = attention_msg {
            let color = if is_err { pal.danger } else { pal.warning };
            card = card.child(
                div()
                    .w_full()
                    .px(px(14.0))
                    .py(px(10.0))
                    .rounded(px(10.0))
                    .bg(color.opacity(0.12))
                    .border(border_width)
                    .border_color(color.opacity(0.32))
                    .text_size(px(13.0))
                    .line_height(px(19.5))
                    .text_color(color)
                    .child(msg),
            );
        }

        // Block 1: 下载到本地
        let on_dl_choose = self.actions.on_storage.clone();
        let on_dl_clear = self.actions.on_storage.clone();
        let on_naming_tog = self.actions.on_storage.clone();
        let on_naming_sel = self.actions.on_storage.clone();
        let on_meta_tog = self.actions.on_storage.clone();
        let on_lyr_tog = self.actions.on_storage.clone();
        let local_for_naming_tog = local_state.clone();
        let local_for_naming_sel = local_state.clone();

        let dl_display = if m.download_folder.trim().is_empty() {
            crate::l(locale, "跟随扫描文件夹", "Follow scan folders").to_string()
        } else {
            m.download_folder.clone()
        };
        let path_controls=|display:String,buttons:gpui::Div|div().flex().flex_row().items_center().gap(px(8.))
            .when(compact_paths,|d|d.w_full().flex_col().items_stretch())
            .child(path_box(display)).child(buttons.justify_end());
        let mut dl_buttons = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .child(
                BohrButton::new(
                    format!("{}-dl-choose", self.id),
                    crate::l(locale, "选择文件夹", "Choose Folder"),
                )
                    .variant(BohrButtonVariant::Secondary)
                    .size(BohrButtonSize::Sm)
                    .on_click(move |_, w, a| {
                        if let Some(cb) = &on_dl_choose {
                            cb(StorageSettingsCommand::ChooseDownloadFolder, w, a);
                        }
                    }),
            );
        if !m.download_folder.trim().is_empty() {
            dl_buttons = dl_buttons.child(
                BohrButton::new(
                    format!("{}-dl-clear", self.id),
                    crate::l(locale, "清除", "Clear"),
                )
                    .variant(BohrButtonVariant::Ghost)
                    .size(BohrButtonSize::Sm)
                    .on_click(move |_, w, a| {
                        if let Some(cb) = &on_dl_clear {
                            cb(StorageSettingsCommand::ClearDownloadFolder, w, a);
                        }
                    }),
            );
        }

        let dl_controls=path_controls(dl_display,dl_buttons);
        let naming_preview = if locale.is_en() {
            format!(
                "Example: {} (extension determined by source)",
                download_naming_preview_for(&m.download_naming, locale)
            )
        } else {
            format!(
                "名称示例：{}（文件后缀由音源决定）",
                download_naming_preview_for(&m.download_naming, locale)
            )
        };

        let download_block = div()
            .flex()
            .flex_col()
            .child(section_heading(crate::l(locale, "下载到本地", "Downloads")))
            .child(row_item(
                "download-directory",
                crate::l(locale, "下载目录", "Download Folder"),
                crate::l(
                    locale,
                    "流媒体「下载到本地」的保存位置；留空时沿用第一个扫描文件夹。选在扫描文件夹之外时，下载完成的文件不会自动进入媒体库。",
                    "Save location for streaming downloads; defaults to the first scan folder when empty. Downloads outside scan folders are not added to the library automatically.",
                ),
                dl_controls.into_any_element(),
                true,
            ))
            .child(row_item(
                "download-naming",
                crate::l(locale, "下载文件命名", "File Naming"),
                &naming_preview,
                BohrSelect::new(
                    format!("{}-dl-naming", self.id),
                    m.download_naming.clone(),
                    vec![
                        SelectOption::new("provider", crate::l(locale, "跟随音源", "Follow provider")),
                        SelectOption::new("artist-title", crate::l(locale, "歌手 - 歌曲名", "Artist - Title")),
                        SelectOption::new("title-artist", crate::l(locale, "歌曲名 - 歌手", "Title - Artist")),
                        SelectOption::new("title", crate::l(locale, "歌曲名", "Title")),
                    ],
                )
                .settings_style()
                .w(px(196.0))
                .open(naming_menu_open)
                .on_toggle(move |open, w, a| {
                    local_for_naming_tog.update(a, |s, _| s.1 = open);
                    if let Some(cb) = &on_naming_tog {
                        cb(StorageSettingsCommand::NamingMenu(open), w, a);
                    }
                    w.refresh();
                })
                .on_select(move |val, w, a| {
                    local_for_naming_sel.update(a, |s, _| s.1 = false);
                    if let Some(cb) = &on_naming_sel {
                        cb(
                            StorageSettingsCommand::SetDownloadNaming(val.to_string()),
                            w,
                            a,
                        );
                    }
                    w.refresh();
                })
                .into_any_element(),
                true,
            ))
            .child(row_item(
                "download-metadata",
                crate::l(locale, "内嵌歌曲信息与封面", "Embed Metadata & Cover Art"),
                crate::l(
                    locale,
                    "保留已有封面，补充标题、歌手、专辑和可用歌词",
                    "Keep existing cover art and embed title, artist, album, and available lyrics.",
                ),
                BohrSwitch::new(format!("{}-dl-meta", self.id), m.download_embed_metadata)
                    .settings_style()
                    .size(BohrSwitchSize::Md)
                    .on_toggle(move |v, w, a| {
                        if let Some(cb) = &on_meta_tog {
                            cb(StorageSettingsCommand::ToggleEmbedMetadata(v), w, a);
                        }
                    })
                    .into_any_element(),
                true,
            ))
            .child(row_item(
                "download-lyrics",
                crate::l(locale, "同时保存歌词文件", "Also Save Lyrics File"),
                crate::l(
                    locale,
                    "与歌曲同名；音源有逐字歌词时一并保留",
                    "Matches the audio filename; preserves word-synced lyrics when provided by the source.",
                ),
                BohrSwitch::new(format!("{}-dl-lyrics", self.id), m.download_save_lyrics)
                    .settings_style()
                    .size(BohrSwitchSize::Md)
                    .on_toggle(move |v, w, a| {
                        if let Some(cb) = &on_lyr_tog {
                            cb(StorageSettingsCommand::ToggleSaveLyrics(v), w, a);
                        }
                    })
                    .into_any_element(),
                false,
            ));

        // Block 2: 缓存与空间
        let on_cache_choose = self.actions.on_storage.clone();
        let on_cache_reset = self.actions.on_storage.clone();
        let on_cache_clear = self.actions.on_storage.clone();
        let on_cache_details = self.actions.on_storage.clone();
        let local_for_details = local_state.clone();
        let next_details_open = !details_open;

        let cache_dir_display = if m.cache_path.trim().is_empty() {
            crate::l(locale, "未设置", "Not set").to_string()
        } else {
            m.cache_path.clone()
        };
        let cache_buttons = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .child(
                BohrButton::new(
                    format!("{}-cache-choose", self.id),
                    crate::l(locale, "选择文件夹", "Choose Folder"),
                )
                    .variant(BohrButtonVariant::Secondary)
                    .size(BohrButtonSize::Sm)
                    .on_click(move |_, w, a| {
                        if let Some(cb) = &on_cache_choose {
                            cb(StorageSettingsCommand::ChooseCacheFolder, w, a);
                        }
                    }),
            )
            .child(
                BohrButton::new(
                    format!("{}-cache-reset", self.id),
                    crate::l(locale, "恢复默认", "Reset Default"),
                )
                    .variant(BohrButtonVariant::Ghost)
                    .size(BohrButtonSize::Sm)
                    .on_click(move |_, w, a| {
                        if let Some(cb) = &on_cache_reset {
                            cb(StorageSettingsCommand::ResetCacheFolder, w, a);
                        }
                    }),
            );

        let cache_dir_controls=path_controls(cache_dir_display,cache_buttons);
        let cache_usage_sub = if locale.is_en() {
            format!("Estimated usage: {}", bpm_cache_size_label(m.cache_bytes))
        } else {
            format!("当前估算：{}", bpm_cache_size_label(m.cache_bytes))
        };
        let clear_cache_btn = BohrButton::new(
            format!("{}-cache-clear-btn", self.id),
            if m.cache_clear_pending {
                crate::l(locale, "清理中…", "Clearing…")
            } else {
                crate::l(locale, "清理缓存", "Clear Cache")
            },
        )
        .variant(BohrButtonVariant::Danger)
        .size(BohrButtonSize::Sm)
        .icon(ThemeIconSlot::LibraryClear)
        .disabled(m.cache_clear_pending)
        .on_click(move |_, w, a| {
            if let Some(cb) = &on_cache_clear {
                cb(StorageSettingsCommand::RequestClearCache, w, a);
            }
        });

        let details_summary = if locale.is_en() {
            format!(
                "BPM {} · Loudness {}",
                bpm_cache_size_label(m.bpm_cache_bytes),
                bpm_cache_size_label(m.loudness_cache_bytes)
            )
        } else {
            format!(
                "BPM {} · 响度 {}",
                bpm_cache_size_label(m.bpm_cache_bytes),
                bpm_cache_size_label(m.loudness_cache_bytes)
            )
        };
        let analysis_attention = m.bpm_clear_pending || m.loudness_clear_pending;

        let mut cache_details = div()
            .w_full()
            .mt(px(8.0))
            .rounded(px(12.0))
            .border(border_width)
            .border_color(border_c)
            .bg(panel_bg)
            .flex()
            .flex_col()
            .child(
                div()
                    .id(ElementId::Name(SharedString::from(format!(
                        "{}-cache-details-trigger",
                        self.id
                    ))))
                    .w_full()
                    .px(px(16.0))
                    .py(px(14.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .cursor_pointer()
                    .hover(move |s| {
                        s.bg(if dark {
                            rgba(0xffffff08)
                        } else {
                            rgba(0x0f172a06)
                        })
                    })
                    .on_click(move |_, w, a| {
                        local_for_details.update(a, |s, _| s.0 = next_details_open);
                        if let Some(cb) = &on_cache_details {
                            cb(StorageSettingsCommand::ToggleDetails(next_details_open), w, a);
                        }
                        w.refresh();
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .text_size(px(14.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(ink)
                                            .child(crate::l(locale, "缓存策略与分析数据", "Cache Policy & Analysis Data")),
                                    )
                                    .when(analysis_attention, |d| {
                                        d.child(
                                            div()
                                                .px(px(8.0))
                                                .py(px(2.0))
                                                .rounded_full()
                                                .bg(pal.warning.opacity(0.14))
                                                .text_size(px(11.0))
                                                .text_color(pal.warning)
                                                .child(crate::l(locale, "正在清理分析缓存…", "Clearing analysis cache…")),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(muted)
                                    .child(details_summary),
                            ),
                    )
                    .child(prime_icon(
                        if details_open {
                            "chevron-up"
                        } else {
                            "chevron-down"
                        },
                        px(14.0),
                        muted,
                    )),
            );

        if details_open {
            let on_cover = self.actions.on_storage.clone();
            let on_lyrics = self.actions.on_storage.clone();
            let on_meta = self.actions.on_storage.clone();
            let on_audio_tog = self.actions.on_storage.clone();
            let on_audio_sel = self.actions.on_storage.clone();
            let on_bpm = self.actions.on_request_bpm_clear.clone();
            let on_loudness = self.actions.on_storage.clone();
            let local_for_audio_tog = local_state.clone();
            let local_for_audio_sel = local_state;

            let bpm_btn = BohrButton::new(
                "settings-clear-bpm",
                if m.bpm_clear_pending {
                    crate::l(locale, "清理中…", "Clearing…")
                } else {
                    crate::l(locale, "清理 BPM 缓存", "Clear BPM Cache")
                },
            )
            .size(BohrButtonSize::Sm)
            .variant(BohrButtonVariant::Danger)
            .disabled(m.bpm_clear_pending)
            .on_click(move |_, w, a| {
                if let Some(cb) = &on_bpm {
                    cb(w, a);
                }
            });

            let loudness_btn = BohrButton::new(
                format!("{}-clear-loudness", self.id),
                if m.loudness_clear_pending {
                    crate::l(locale, "清理中…", "Clearing…")
                } else {
                    crate::l(locale, "清理响度缓存", "Clear Loudness Cache")
                },
            )
            .size(BohrButtonSize::Sm)
            .variant(BohrButtonVariant::Danger)
            .disabled(m.loudness_clear_pending)
            .on_click(move |_, w, a| {
                if let Some(cb) = &on_loudness {
                    cb(StorageSettingsCommand::RequestClearLoudnessCache, w, a);
                }
            });

            cache_details = cache_details.child(
                div()
                    .w_full()
                    .pt(px(12.0))
                    .pb(px(6.0))
                    .border_t_1()
                    .border_color(border_c)
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .px(px(16.0))
                            .pb(px(6.0))
                            .text_size(px(12.0))
                            .line_height(px(19.0))
                            .text_color(muted)
                            .child(crate::l(
                                locale,
                                "需要节省空间或重新分析歌曲时展开；关闭缓存不会删除已下载的音乐文件。",
                                "Expand to free up disk space or re-analyze tracks; disabling caches does not delete downloaded music files.",
                            )),
                    )
                    .child(row_item(
                        "cache-cover",
                        crate::l(locale, "封面缓存", "Cover Art Cache"),
                        crate::l(
                            locale,
                            "允许本地库和 Provider 复用已获取的专辑封面。",
                            "Allow local library and providers to reuse fetched album artwork.",
                        ),
                        BohrSwitch::new(format!("{}-cache-cover", self.id), m.cache_policy_cover)
                            .settings_style()
                            .size(BohrSwitchSize::Md)
                            .on_toggle(move |v, w, a| {
                                if let Some(cb) = &on_cover {
                                    cb(StorageSettingsCommand::ToggleCacheArtifact("cover", v), w, a);
                                }
                            })
                            .into_any_element(),
                        true,
                    ))
                    .child(row_item(
                        "cache-lyrics",
                        crate::l(locale, "歌词缓存", "Lyrics Cache"),
                        crate::l(
                            locale,
                            "缓存 LRC、翻译歌词和 Provider 返回的歌词增强结果。",
                            "Cache LRC, translated lyrics, and enhanced lyrics returned by providers.",
                        ),
                        BohrSwitch::new(format!("{}-cache-lyrics", self.id), m.cache_policy_lyrics)
                            .settings_style()
                            .size(BohrSwitchSize::Md)
                            .on_toggle(move |v, w, a| {
                                if let Some(cb) = &on_lyrics {
                                    cb(
                                        StorageSettingsCommand::ToggleCacheArtifact("lyrics", v),
                                        w,
                                        a,
                                    );
                                }
                            })
                            .into_any_element(),
                        true,
                    ))
                    .child(row_item(
                        "cache-metadata",
                        crate::l(locale, "歌曲信息缓存", "Track Metadata Cache"),
                        crate::l(
                            locale,
                            "缓存在线匹配得到的艺人、专辑和曲目信息，不覆盖本地文件身份。",
                            "Cache matched online artist, album, and track details without overwriting local file identity.",
                        ),
                        BohrSwitch::new(
                            format!("{}-cache-metadata", self.id),
                            m.cache_policy_metadata,
                        )
                        .settings_style()
                        .size(BohrSwitchSize::Md)
                        .on_toggle(move |v, w, a| {
                            if let Some(cb) = &on_meta {
                                cb(
                                    StorageSettingsCommand::ToggleCacheArtifact("metadata", v),
                                    w,
                                    a,
                                );
                            }
                        })
                        .into_any_element(),
                        true,
                    ))
                    .child(row_item(
                        "cache-audio",
                        crate::l(locale, "流媒体音频缓存", "Streaming Audio Cache"),
                        crate::l(
                            locale,
                            "仅在插件和平台规则允许时缓存音频；关闭后 Provider 请求不会落盘音频。",
                            "Cache audio only when permitted by plugins and providers; when off, streamed audio is not written to disk.",
                        ),
                        BohrSelect::new(
                            format!("{}-cache-audio-policy", self.id),
                            m.cache_policy_streaming_audio.clone(),
                            vec![
                                SelectOption::new("provider", crate::l(locale, "由 Provider 规则控制", "Controlled by provider")),
                                SelectOption::new("off", crate::l(locale, "不缓存流媒体音频", "Do not cache audio")),
                            ],
                        )
                        .settings_style()
                        .w(px(208.0))
                        .open(audio_menu_open)
                        .on_toggle(move |open, w, a| {
                            local_for_audio_tog.update(a, |s, _| s.2 = open);
                            if let Some(cb) = &on_audio_tog {
                                cb(StorageSettingsCommand::AudioCacheMenu(open), w, a);
                            }
                            w.refresh();
                        })
                        .on_select(move |val, w, a| {
                            local_for_audio_sel.update(a, |s, _| s.2 = false);
                            if let Some(cb) = &on_audio_sel {
                                cb(
                                    StorageSettingsCommand::SetStreamingAudioCachePolicy(
                                        val.to_string(),
                                    ),
                                    w,
                                    a,
                                );
                            }
                            w.refresh();
                        })
                        .into_any_element(),
                        true,
                    ))
                    .child(row_item(
                        "cache-bpm",
                        crate::l(locale, "BPM 分析缓存", "BPM Analysis Cache"),
                        &if locale.is_en() {
                            format!("Estimated usage: {}", bpm_cache_size_label(m.bpm_cache_bytes))
                        } else {
                            format!("当前估算：{}", bpm_cache_size_label(m.bpm_cache_bytes))
                        },
                        div()
                            .w(px(130.0))
                            .flex_none()
                            .child(self.target("bpm-clear-button", div().child(bpm_btn)))
                            .into_any_element(),
                        true,
                    ))
                    .child(row_item(
                        "cache-loudness",
                        crate::l(locale, "Loudnorm / 响度分析缓存", "Loudnorm / Loudness Cache"),
                        &if locale.is_en() {
                            format!(
                                "Estimated usage: {} · Max 512 entries; reuses matched identity",
                                bpm_cache_size_label(m.loudness_cache_bytes)
                            )
                        } else {
                            format!(
                                "当前估算：{} · 上限 512 条，命中 identity 跳过重测",
                                bpm_cache_size_label(m.loudness_cache_bytes)
                            )
                        },
                        div()
                            .w(px(130.0))
                            .flex_none()
                            .child(loudness_btn)
                            .into_any_element(),
                        false,
                    )),
            );
        }

        let cache_block = self.target(
            "cache",
            div()
                .flex()
                .flex_col()
                .child(section_heading(crate::l(locale, "缓存与空间", "Cache & Storage")))
                .child(row_item(
                    "cache-directory",
                    crate::l(locale, "缓存目录", "Cache Folder"),
                    crate::l(
                        locale,
                        "保存图片、歌词、在线资源和可复用的流媒体缓存；用户固定的离线下载独立保留。",
                        "Stores images, lyrics, online assets, and reusable streaming caches; pinned offline downloads are kept separately.",
                    ),
                    cache_dir_controls.into_any_element(),
                    true,
                ))
                .child(row_item(
                    "cache-usage",
                    crate::l(locale, "缓存占用", "Cache Usage"),
                    &cache_usage_sub,
                    clear_cache_btn.into_any_element(),
                    false,
                ))
                .child(self.target("cache-details", cache_details)),
        );

        card = card
            .child(download_block)
            .child(div().h(px(1.0)).w_full().bg(border_c))
            .child(cache_block);

        pane = pane.child(card);
        pane
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn download_naming_preview_matches_electron_contract() {
        assert_eq!(download_naming_preview("provider"), "音源提供的文件名");
        assert_eq!(download_naming_preview("artist-title"), "歌手 - 歌曲名");
        assert_eq!(download_naming_preview("title-artist"), "歌曲名 - 歌手");
        assert_eq!(download_naming_preview("title"), "歌曲名");
        assert_eq!(download_naming_preview("unknown"), "音源提供的文件名");
    }
}
