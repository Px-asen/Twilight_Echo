use super::LocalPagesView;
use super::playlist_css::{self as css, PlaylistElement};
use super::types::*;
use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, SharedString, Window, canvas, div, point, px, rgb};
use twilight_ui::{ActiveLocaleState, hsla_from_rgb_u8, l};

impl LocalPagesView {
    pub(super) fn render_playlists(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let theme = twilight_ui::ActiveThemeState::for_window(window, cx)
            .cloned()
            .unwrap_or_default();
        let fg = theme.tokens.color("color.neutral.900");
        let muted = theme.tokens.color("color.neutral.500");
        let border = theme.tokens.color("surface.cardBorder");
        let card = theme.tokens.color("surface.card");
        let subtle = theme.tokens.color("--te-subtle-bg");
        let primary = theme.tokens.color("color.primary.500");
        let stroke = px(window.scale_factor().floor() / window.scale_factor());
        let viewport = window.viewport_size().width.as_f32();
        let padding = if viewport <= 760. {
            20.
        } else {
            (viewport * 0.044).min(48.)
        };
        let min_card = if viewport <= 760. { 190. } else { 220. };
        let columns = ((self.playlist_content_width - 2. * padding + 12.) / (min_card + 12.))
            .floor()
            .max(1.) as u16;
        let query = self.model.playlist_search_query.trim().to_lowercase();
        let mut grid = div().grid().grid_cols(columns).gap(px(12.)).w_full();
        let mut count = 0;
        for p in &self.model.playlists {
            let kind = if p.external_source_label.is_some() {
                l(locale, "外部歌单", "External")
            } else {
                l(locale, "自建", "Mine")
            };
            if !query.is_empty()
                && !format!(
                    "{} {kind} {}",
                    p.title,
                    p.external_source_label.as_deref().unwrap_or("")
                )
                .to_lowercase()
                .contains(&query)
            {
                continue;
            }
            count += 1;
            let open = self.actions.clone();
            let reorder=self.actions.clone();
            let to=p.id.clone();
            let id = p.id.clone();
            let audit_id = format!("pl-card-{}", p.id);
            let cover = crate::playlist_shelf::cover(p, self.playlist_artwork.as_ref());
            grid = grid.child(css::interactive(
                div()
                    .id(SharedString::from(format!("pl-surface-{}", p.id)))
                    .on_drag(crate::playlist_shelf::CardDrag(p.id.clone(),p.title.clone()),|d,_,_,cx|cx.new(|_|d.clone()))
                    .on_drop(move|d:&crate::playlist_shelf::CardDrag,_,_|reorder.dispatch(&LocalPagesAction::ShelfMove{from:d.0.clone(),to:to.clone()}))
                    .relative()
                    .min_w_0()
                    .rounded(px(8.))
                    .border(stroke)
                    .border_color(if theme.palette.is_dark {
                        hsla_from_rgb_u8(148, 163, 184, 0.16)
                    } else {
                        border
                    })
                    .bg(card)
                    .hover(move |s| s.border_color(primary))
                    .when(!theme.palette.is_dark, |card| {
                        if theme.resolved_card_theme().is_some() {
                            card.shadow(theme.tokens.shadows("--te-card-shadow"))
                        } else {
                            // base.css: pureWhite gives collection cards a low, cool shadow.
                            card.shadow(vec![gpui::BoxShadow {
                                color: hsla_from_rgb_u8(15, 23, 42, 0.06),
                                offset: point(px(0.), px(12.)),
                                blur_radius: px(32.),
                                spread_radius: px(0.),
                                inset: false,
                            }])
                        }
                    })
                    .when(theme.palette.is_dark, |card| {
                        card.shadow(vec![gpui::BoxShadow {
                            color: hsla_from_rgb_u8(0, 0, 0, 0.26),
                            offset: point(px(0.), px(22.)),
                            blur_radius: px(64.),
                            spread_radius: px(0.),
                            inset: false,
                        }])
                    })
                    .overflow_hidden()
                    .child(css::interactive(
                        div()
                            .on_children_prepainted(move |bounds, _, cx| {
                                twilight_ui::audit::record(audit_id.clone(), bounds, cx)
                            })
                            .id(SharedString::from(format!("pl-card-{}", p.id)))
                            .role(gpui::Role::Button)
                            .aria_label(if locale.is_en() {
                                format!("Open {}", p.title)
                            } else {
                                format!("打开{}", p.title)
                            })
                            .tab_index(0)
                            .focus_visible(move |d| d.border_1().border_color(primary))
                            .w_full()
                            .min_w_0()
                            .p(px(12.))
                            .pr(px(42.))
                            .flex()
                            .items_center()
                            .gap(px(14.))
                            .cursor_pointer()
                            .on_click(move |_, _, _| {
                                open.dispatch(&LocalPagesAction::OpenPlaylist(id.clone()))
                            })
                            .child(cover)
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .items_start()
                                    .gap(px(5.))
                                    .min_w_0()
                                    .child(
                                        div()
                                            .text_size(px(10.))
                                            .line_height(px(16.5))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(muted)
                                            .child(css::label(
                                                format!("pl-kind-text-{}", p.id),
                                                kind,
                                            ))
                                            .shelf(
                                                "span",
                                                &["card-kind"],
                                                format!("pl-kind-{}", p.id),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(14.))
                                            .line_height(px(23.1))
                                            .font_weight(FontWeight::NORMAL)
                                            .text_ellipsis()
                                            .child(css::label(
                                                format!("pl-title-text-{}", p.id),
                                                p.title.clone(),
                                            ))
                                            .shelf("strong", &[], format!("pl-title-{}", p.id)),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .line_height(px(19.8))
                                            .text_color(muted)
                                            .text_ellipsis()
                                            .child(css::label(
                                                format!("pl-summary-text-{}", p.id),
                                                {
                                                    let extra = p
                                                        .external_source_label
                                                        .as_deref()
                                                        .filter(|s| !s.is_empty());
                                                    if locale.is_en() {
                                                        format!(
                                                            "{} tracks{}",
                                                            p.track_count,
                                                            extra
                                                                .map(|s| format!(" · {s}"))
                                                                .unwrap_or_default()
                                                        )
                                                    } else {
                                                        format!(
                                                            "{} 首{}",
                                                            p.track_count,
                                                            extra
                                                                .map(|s| format!(" · {s}"))
                                                                .unwrap_or_default()
                                                        )
                                                    }
                                                },
                                            ))
                                            .shelf("small", &[], format!("pl-summary-{}", p.id)),
                                    )
                                    .shelf("div", &["card-copy"], format!("pl-copy-{}", p.id)),
                            ),
                        css::shelf_node("button", &["card-open"]),
                        format!("pl-card-{}", p.id),
                    ))
                    .child(crate::playlist_shelf::card_actions(
                        p,
                        &theme.palette,
                        &self.actions,
                    )),
                css::shelf_node("article", &["playlist-card"]),
                format!("pl-surface-{}", p.id),
            ));
        }
        let button = |id: &'static str,
                      label: &'static str,
                      icon: &'static str,
                      action: LocalPagesAction| {
            let actions = self.actions.clone();
            css::interactive(
                div()
                    .on_children_prepainted(move |bounds, _, cx| {
                        twilight_ui::audit::record(id.to_string(), bounds, cx)
                    })
                    .id(id)
                    .role(gpui::Role::Button)
                    .aria_label(label)
                    .tab_index(0)
                    .focus_visible(move |d| d.border_1().border_color(primary))
                    .min_h(px(36.))
                    .px(px(12.))
                    .rounded(px(7.))
                    .border(stroke)
                    .border_color(border)
                    .bg(subtle)
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(8.))
                    .cursor_pointer()
                    .on_click(move |_, _, _| actions.dispatch(&action))
                    .text_color(if icon == "download" {
                        gpui::white()
                    } else {
                        fg
                    })
                    .child(css::icon(icon, 13., format!("{id}-icon")))
                    .child(css::label(format!("{id}-text"), label)),
                css::shelf_node(
                    "button",
                    if icon == "download" {
                        &["primary"]
                    } else {
                        &[]
                    },
                ),
                id,
            )
        };
        let weak = cx.entity().downgrade();
        let page = div()
            .relative()
            .id("lp-playlists-scroll")
            .when(
                !theme.palette.is_dark
                    && matches!(
                        theme.selection,
                        twilight_theme::ThemeSelection::Builtin {
                            id: twilight_theme::BuiltInThemePresetId::TwilightEchoDefault
                        }
                    )
                    && theme.surface_material != twilight_theme::SurfaceMaterial::Transparent
                    && !theme
                        .resolved_page_background(Some(twilight_theme::AppBackgroundPage::Local))
                        .custom_background,
                |page| page.bg(gpui::white()),
            )
            .size_full()
            .overflow_y_scroll()
            .px(px(padding))
            .pt(px(28.))
            .pb(px(90.))
            .text_color(fg)
            .child(
                canvas(
                    move |bounds, _, cx| {
                        let _ = weak.update(cx, |view, cx| {
                            let width = bounds.size.width.as_f32();
                            if (view.playlist_content_width - width).abs() > 0.5 {
                                view.playlist_content_width = width;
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
                div()
                    .flex()
                    .items_end()
                    .justify_between()
                    .gap(px(22.))
                    .pb(px(24.))
                    .border_b_1()
                    .border_color(border)
                    .when(viewport <= 760., |d| d.flex_col().items_start())
                    .child(
                        div()
                            .text_size(px(25.))
                            .line_height(px(29.5))
                            .font_weight(FontWeight::BOLD)
                            .child(css::label("playlist-heading-text",l(locale, "歌单", "Playlists")))
                            .shelf("h1", &[], "playlist-heading"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(8.))
                            .child(button("pl-history",l(locale,"操作记录","History"),"history",LocalPagesAction::ContextCommand("playlist:history".into())))
                            .child(button(
                                "pl-new-btn",
                                l(locale, "新建歌单", "New Playlist"),
                                "plus",
                                LocalPagesAction::CreatePlaylist { aggregate: false },
                            ))
                            .child(
                                button(
                                    "pl-import-ext-btn",
                                    l(locale, "导入外部歌单", "Import External Playlist"),
                                    "download",
                                    LocalPagesAction::ImportExternalPlaylist,
                                )
                                .bg(primary)
                                .text_color(rgb(0xffffff)),
                            ).shelf("div", &["library-actions"], "playlist-actions"),
                    ).shelf("header", &["library-header"], "playlist-header"),
            )
            .child(
                div().flex().justify_end().py(px(18.))
                    .child(css::Search { value:self.model.playlist_search_query.clone(), actions:self.actions.clone() })
                    .shelf("div", &["library-toolbar"], "playlist-toolbar"),
            )
            .when(
                self.model.playlist_migration_conflicts > 0
                    || self.model.playlist_migration_replacements > 0
                    || self.model.playlist_migration_error.is_some(),
                |root| {
                    let actions = self.actions.clone();
                    root.child(
                        div()
                            .mb(px(16.))
                            .p(px(12.))
                            .rounded(px(8.))
                            .bg(theme.palette.warning.opacity(0.1))
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .child(
                                div().flex_1().text_size(px(13.)).child(
                                    self.model.playlist_migration_error.clone().unwrap_or_else(
                                        || {
                                            if self.model.playlist_migration_conflicts == 0 {
                                                l(
                                                    locale,
                                                    "可查看或恢复之前替换的歌单",
                                                    "Review or restore previously replaced playlists",
                                                )
                                                .into()
                                            } else if locale.is_en() {
                                                format!(
                                                    "{} playlists have migration conflicts; GPUI edits were kept",
                                                    self.model.playlist_migration_conflicts
                                                )
                                            } else {
                                                format!(
                                                    "{} 个歌单存在迁移冲突，已保留 GPUI 中的修改",
                                                    self.model.playlist_migration_conflicts
                                                )
                                            }
                                        },
                                    ),
                                ),
                            )
                            .child(
                                twilight_ui::BohrButton::new(
                                    "playlist-migration-review",
                                    l(locale, "查看迁移", "Review Migration"),
                                )
                                .on_click(move |_, _, _| {
                                    actions.dispatch(&LocalPagesAction::OpenPlaylistMigration)
                                }),
                            ),
                    )
                },
            )
            .when(self.model.maintenance.playlist_repair_open, |root| {
                root.child(
                    div()
                        .mb(px(16.))
                        .child(
                            self.render_playlist_repair_inline_panel(
                                theme.palette.is_dark,
                                locale,
                            ),
                        ),
                )
            })
            .when(
                !self.model.maintenance.playlist_repair_open
                    && self
                        .model
                        .maintenance
                        .playlist_action_notice
                        .as_deref()
                        .is_some_and(|s| !s.trim().is_empty()),
                |root| {
                    let msg = self
                        .model
                        .maintenance
                        .playlist_action_notice
                        .clone()
                        .unwrap_or_default();
                    root.child(
                        div()
                            .mb(px(16.))
                            .px(px(12.))
                            .py(px(9.))
                            .rounded(px(8.))
                            .bg(theme.palette.primary_soft)
                            .text_size(px(12.5))
                            .text_color(primary)
                            .child(msg),
                    )
                },
            )
            .child(if count > 0 {
                css::grid(grid,(self.playlist_content_width-padding*2.).max(1.)).into_any_element()
            } else {
                div()
                    .min_h(px(240.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(14.))
                    .text_color(muted)
                    .child(css::icon("list",26.,"playlist-empty-icon"))
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_weight(FontWeight::BOLD)
                            .child(css::label("playlist-empty-text",if query.is_empty() {
                                l(locale, "还没有歌单", "No Playlists Yet")
                            } else {
                                l(locale, "没有匹配的歌单", "No Matching Playlists")
                            })).shelf("strong", &[], "playlist-empty-heading"),
                    )
                    .when(query.is_empty(), |d| {
                        d.child(
                            button(
                                "pl-empty-import",
                                l(locale, "导入外部歌单", "Import External Playlist"),
                                "download",
                                LocalPagesAction::ImportExternalPlaylist,
                            )
                            .bg(primary)
                            .text_color(rgb(0xffffff)),
                        )
                    })
                    .shelf("div", &["empty-state"], "playlist-empty").into_any_element()
            })
            ;
        css::application(css::shelf_root(page)).into_any_element()
    }
}
