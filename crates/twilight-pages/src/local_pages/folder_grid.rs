use super::{LocalPagesAction, LocalPagesView, focus::CurationAction};
use gpui::{prelude::*, *};

use twilight_theme::ThemeIconSlot;
use twilight_ui::{ActiveLocaleState, CoverImg, ThemeIcon, l};

impl LocalPagesView {
    pub(super) fn folder_grid(
        &self,
        dark: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let theme = &cx.global::<twilight_ui::ActiveThemeState>().tokens;
        let muted = theme.color("color.neutral.500");
        let fg = theme.color("color.neutral.900");
        let card = theme.color("surface.card");
        let border = theme.color("surface.cardBorder");
        let primary = theme.color("color.primary.500");
        let focus = self.actions.clone();
        let folders = &self.model.curation.folders;
        let source = cx.entity().downgrade();
        if folders.is_empty() {
            let searching = !self.model.search_query.trim().is_empty();
            return div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .child(div().text_size(px(16.)).text_color(fg).child(if searching {
                    l(locale, "没有符合条件的分类", "No Matching Items")
                } else {
                    l(locale, "暂无内容", "No Content Yet")
                }))
                .child(
                    div()
                        .text_size(px(13.))
                        .text_color(muted)
                        .child(if searching {
                            l(locale, "请更改流派筛选或搜索条件", "Try changing your genre filter or search query")
                        } else {
                            l(
                                locale,
                                "打开左侧菜单，点击「导入歌曲」添加本地音乐。",
                                "Open the left sidebar and click \"Import Music\" to add local tracks.",
                            )
                        }),
                )
                .into_any_element();
        }
        let viewport = window.viewport_size().width.as_f32();
        let (minimum, gap, v_gap, pad) = if viewport <= 640. {
            (128., 10., 12., 8.)
        } else if viewport <= 900. {
            (160., 14., 16., 10.)
        } else {
            (192., 20., 22., 13.)
        };
        let width = self.folder_content_width.max(1.);
        let cols = (((width + gap) / (minimum + gap)).floor() as usize).max(1);
        let cover_size = ((width - gap * (cols - 1) as f32) / cols as f32 - 2. * pad - 2.).max(1.);
        let weak = cx.entity().downgrade();
        div()
            .relative()
            .size_full()
            .child(
                canvas(
                    move |b, _, cx| {
                        let _ = weak.update(cx, |v, cx| {
                            let w = b.size.width.as_f32();
                            if (v.folder_content_width - w).abs() > 0.5 {
                                v.folder_content_width = w;
                                cx.notify();
                            }
                        });
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .child(
                uniform_list(
                    "sl-folder-grid-scroll",
                    folders.len().div_ceil(cols),
                    move |range, _, cx| {
                        let Some(view) = source.upgrade() else {
                            return Vec::new();
                        };
                        let folders = &view.read(cx).model.curation.folders;
                        range
                            .map(|r| {
                                let mut row = div()
                                    .grid()
                                    .grid_cols(cols as u16)
                                    .w_full()
                                    .gap_x(px(gap))
                                    .pb(px(v_gap));
                                for idx in r * cols..((r + 1) * cols).min(folders.len()) {
                                    let f = &folders[idx];
                                    let path = f.path.clone();
                                    let key_path = path.clone();
                                    let key_action = focus.clone();
                                    let click_action = focus.clone();
                                    let audit = format!("sl-folder-card-{idx}");
                                    let by_name = format!("sl-open-folder:{}", f.name);
                                    let cover = if f.cover_url.is_some() {
                                        CoverImg::new(f.cover_url.clone(), px(cover_size), px(12.))
                                            .into_any_element()
                                    } else {
                                        div()
                                            .w_full()
                                            .h(px(cover_size))
                                            .rounded(px(10.))
                                            .border_1()
                                            .border_color(if dark {
                                                rgba(0xffffff38)
                                            } else {
                                                rgba(0xffffff66)
                                            })
                                            .when(dark, |d| d.bg(rgba(0x1e293b99)))
                                            .when(!dark, |d| {
                                                d.bg(linear_gradient(
                                                    135.,
                                                    linear_color_stop(rgb(0x7c4dff), 0.),
                                                    linear_color_stop(rgb(0xff7eb6), 1.),
                                                ))
                                            })
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(
                                                ThemeIcon::new(ThemeIconSlot::LibraryFolder)
                                                    .size(px(26.))
                                                    .color(if dark {
                                                        rgb(0x64748b)
                                                    } else {
                                                        rgb(0xffffff)
                                                    }),
                                            )
                                            .into_any_element()
                                    };
                                    row = row.child(
                                        div()
                                            .on_children_prepainted(move |b, _, cx| {
                                                twilight_ui::audit::record(
                                                    audit.clone(),
                                                    b.clone(),
                                                    cx,
                                                );
                                                twilight_ui::audit::record(by_name.clone(), b, cx);
                                            })
                                            .id(("folder-card", idx))
                                            .role(Role::Button)
                                            .aria_label(if locale.is_en() {
                                                format!("{}, {} tracks", f.name, f.track_count)
                                            } else {
                                                format!("{}，{} 首", f.name, f.track_count)
                                            })
                                            .tab_index(0)
                                            .on_key_down(move |ev, _, cx| {
                                                if matches!(
                                                    ev.keystroke.key.as_str(),
                                                    "enter" | "space"
                                                ) {
                                                    cx.stop_propagation();
                                                    key_action.dispatch(
                                                        &LocalPagesAction::Curation(
                                                            CurationAction::OpenFolder(Some(
                                                                key_path.clone(),
                                                            )),
                                                        ),
                                                    );
                                                }
                                            })
                                            .on_click(move |_, _, _| {
                                                click_action.dispatch(&LocalPagesAction::Curation(
                                                    CurationAction::OpenFolder(Some(path.clone())),
                                                ))
                                            })
                                            .cursor_pointer()
                                            .flex()
                                            .flex_col()
                                            .min_w_0()
                                            .p(px(pad))
                                            .pb(px(pad + 2.))
                                            .rounded(px(18.))
                                            .bg(card)
                                            .border_1()
                                            .border_color(border)
                                            .hover(move |s| s.border_color(primary.opacity(0.45)))
                                            .focus_visible(move |s| s.border_color(primary))
                                            .child(cover)
                                            .child(
                                                div()
                                                    .mt(px(13.))
                                                    .px(px(3.))
                                                    .text_size(px(14.))
                                                    .line_height(px(19.))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(fg)
                                                    .text_ellipsis()
                                                    .child(f.name.to_lowercase()),
                                            )
                                            .child(
                                                div()
                                                    .mt(px(3.))
                                                    .px(px(3.))
                                                    .text_size(px(11.5))
                                                    .line_height(px(16.))
                                                    .text_color(muted)
                                                    .child(if locale.is_en() {
                                                        format!("{} tracks", f.track_count)
                                                    } else {
                                                        format!("{} 首", f.track_count)
                                                    }),
                                            ),
                                    );
                                }
                                row
                            })
                            .collect()
                    },
                )
                .size_full(),
            )
            .into_any_element()
    }
}
impl LocalPagesView {
    pub(super) fn folder_toolbar(
        &self,
        search: AnyElement,
        dark: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use twilight_ui::icons::prime_icon;
        let locale = ActiveLocaleState::current(cx);
        let palette = &cx.global::<twilight_ui::ActiveThemeState>().palette;
        let (ink, muted, border, soft) = (
            palette.fg,
            cx.global::<twilight_ui::ActiveThemeState>()
                .tokens
                .color("color.neutral.500"),
            palette.card_border,
            palette.subtle_bg,
        );
        let count = self.library_rows.as_ref().map_or(0, |r| r.total);
        let nova = self.song_echo_on(w, cx);
        let ms = self.model.curation.folder_duration_ms;
        let mins = (ms as f64 / 60000.).round() as usize;
        let duration = if ms == 0 {
            String::new()
        } else if mins == 0 {
            l(locale, " · 不足 1 分钟", " · < 1 min").to_owned()
        } else if mins < 60 {
            if locale.is_en() {
                format!(" · {mins} min")
            } else {
                format!(" · {mins} 分钟")
            }
        } else if locale.is_en() {
            format!(" · {} hr {} min", mins / 60, mins % 60)
        } else {
            format!(" · {} 小时 {} 分钟", mins / 60, mins % 60)
        };
        let name = self
            .model
            .curation
            .active_folder
            .as_deref()
            .unwrap_or("")
            .trim_end_matches(['\\', '/'])
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or("")
            .to_owned();
        let btn = |id: &str,
                   icon: &'static str,
                   label: &'static str,
                   aria: &'static str,
                   action,
                   enabled: bool| {
            let primary = nova && icon == "play";
            let color = if primary { palette.on_accent } else { ink };
            let b = div()
                .h(px(34.))
                .flex()
                .items_center()
                .gap(px(6.))
                .px(px(12.))
                .rounded_full()
                .border_1()
                .border_color(border)
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .when(nova, |d| d.border_0().h(px(40.)).bg(if primary { palette.primary } else { soft }).text_color(color))
                .child(prime_icon(icon, px(13.), color))
                .when(!label.is_empty(), |d| d.child(label));
            if enabled {
                super::catalog_table::control(id.to_owned(), action, &self.actions)
                    .aria_label(aria)
                    .child(b.hover(move |s| if nova { s.opacity(0.84) } else { s.bg(soft) }))
                    .into_any_element()
            } else {
                b.opacity(0.4).into_any_element()
            }
        };
        let title = div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(16.))
            .px(px(if nova { 0. } else { 32. }))
            .pt(px(4.))
            .text_color(ink)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap(px(12.))
                            .child(
                                div()
                                    .text_size(px(36.))
                                    .font_weight(FontWeight::EXTRA_BOLD)
                                    .line_height(px(40.))
                                    .child(name),
                            )
                            .when(count > 0, |d| {
                                d.child(
                                    div()
                                        .text_size(px(13.))
                                        .text_color(muted)
                                        .child(if locale.is_en() {
                                            format!("{count} tracks{duration}")
                                        } else {
                                            format!("{count} 首{duration}")
                                        }),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .when(nova, |d| d.flex_wrap())
                            .gap(px(8.))
                            .child(btn(
                                "sl-play-all",
                                "play",
                                l(locale, "播放全部", "Play All"),
                                l(locale, "播放全部", "Play All"),
                                LocalPagesAction::PlayAllTracks,
                                count > 0,
                            ))
                            .child(btn(
                                "sl-shuffle-all",
                                "shuffle",
                                l(locale, "随机播放", "Shuffle"),
                                l(locale, "随机播放", "Shuffle"),
                                LocalPagesAction::ShuffleAllTracks,
                                count > 0,
                            )),
                    ),
            );
        let tools = div()
            .flex()
            .flex_wrap()
            .gap(px(8.))
            .items_center()
            .child(btn(
                "sl-folder-back",
                "arrow-left",
                "",
                l(locale, "返回文件夹", "Back to Folders"),
                LocalPagesAction::Curation(CurationAction::OpenFolder(None)),
                true,
            ))
            .child(btn(
                "sl-refresh",
                "refresh",
                "",
                l(locale, "刷新", "Refresh"),
                LocalPagesAction::RefreshLibrary,
                true,
            ))
            .child(super::album_detail::catalog_filters(self, dark, w, cx))
            .child(search);
        if nova {
            let band = self.folder_detail_band(title, w, cx);
            div().w_full().flex().flex_col().gap(px(20.)).child(band).child(tools).into_any_element()
        } else {
            title.child(tools).into_any_element()
        }
    }
}
