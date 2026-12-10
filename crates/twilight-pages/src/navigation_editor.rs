//! Native sidebar preference editor. The draft is separate from the accepted settings.
use crate::dialogs::{DialogKind, DialogsAction, DialogsActions};
use gpui::prelude::*;
use gpui::{
    AnyElement, App, Context, Div, FontWeight, MouseButton, Render, SharedString, Stateful, Window,
    div, px,
};
use serde::{Deserialize, Serialize};
use twilight_core::{
    AppLocale,
    navigation::{
        NavigationCatalog, NavigationPagePreferences,
        create_navigation_page_draft, move_navigation_page, order_navigation_pages,
        sidebar_group_id,
    },
};
use twilight_ui::{ActiveLocaleState, ActiveThemeState, BohrPalette, UiLocale, l, icons::prime_icon};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavigationEditorModel {
    pub draft: NavigationPagePreferences,
    #[serde(default)] pub catalog: NavigationCatalog,
    pub pending: bool,
    pub error: String,
}

impl Default for NavigationEditorModel {
    fn default() -> Self {
        Self::open(&NavigationPagePreferences::default())
    }
}

impl NavigationEditorModel {
    pub fn open(saved: &NavigationPagePreferences) -> Self {
        Self::with_catalog(saved,NavigationCatalog::default())
    }
    pub fn with_catalog(saved:&NavigationPagePreferences,catalog:NavigationCatalog)->Self {
        Self {
            draft: create_navigation_page_draft(&catalog.pages(AppLocale::ZhCn),saved),
            catalog,
            pending: false,
            error: String::new(),
        }
    }
    pub fn toggle(&mut self, id: &str) {
        if self.pending || !self.catalog.pages(AppLocale::ZhCn).iter().any(|page| page.id == id) {
            return;
        }
        if let Some(index) = self.draft.hidden.iter().position(|hidden| hidden == id) {
            self.draft.hidden.remove(index);
        } else {
            self.draft.hidden.push(id.into());
        }
    }
    pub fn move_to(&mut self, id: &str, target: &str) {
        if !self.pending {
            self.draft = move_navigation_page(&self.draft, id, target);
        }
    }
    pub fn step(&mut self, id: &str, offset: isize) {
        let pages = order_navigation_pages(&self.catalog.pages(AppLocale::ZhCn), &self.draft);
        if let Some(index) = pages.iter().position(|page| page.id == id)
            && let Some(next) = index
                .checked_add_signed(offset)
                .and_then(|index| pages.get(index))
        {
            self.move_to(id, &next.id);
        }
    }
    pub fn reset(&mut self) {
        if self.pending {
            return;
        }
        let pages = self.catalog.pages(AppLocale::ZhCn);
        self.draft = NavigationPagePreferences {
            version: 1,
            order: pages.iter().map(|page| page.id.clone()).collect(),
            hidden: pages
                .iter()
                .filter(|page| !page.default_visible)
                .map(|page| page.id.clone())
                .collect(),
        };
    }
}

#[path="navigation_reorder.rs"] mod reorder;

fn button(
    id: String,
    child: AnyElement,
    disabled: bool,
    action: DialogsAction,
    actions: &DialogsActions,
    palette: &BohrPalette,
) -> Stateful<Div> {
    let audit_id = id.clone();
    let click = actions.clone();
    let keyboard = actions.clone();
    let key_action = action.clone();
    let hover = palette.hover_bg;
    let accent = palette.primary;
    div()
        .on_children_prepainted(move |bounds, _, cx| {
            twilight_ui::audit::record(audit_id.clone(), bounds, cx)
        })
        .id(SharedString::from(id))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .p(px(8.))
        .rounded(px(8.))
        .when(!disabled, |d| {
            d.cursor_pointer()
                .focusable()
                .tab_stop(true)
                .focus_visible(move |s| {
                    s.shadow(vec![gpui::BoxShadow {
                        inset: false,
                        color: accent,
                        offset: gpui::point(px(0.), px(0.)),
                        blur_radius: px(0.),
                        spread_radius: px(2.),
                    }])
                })
                .hover(move |s| s.bg(hover))
                .on_click(move |_, _, cx| {
                    click.dispatch(&action);
                    cx.stop_propagation();
                })
                .on_key_down(move |event, _, cx| {
                    if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        keyboard.dispatch(&key_action);
                        cx.stop_propagation();
                    }
                })
        })
        .when(disabled, |d| d.opacity(0.45))
        .child(child)
}

pub fn render(
    model: &NavigationEditorModel,
    actions: &DialogsActions,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    render_with_motion(model,actions,window,cx,280)
}
pub fn render_with_motion(model:&NavigationEditorModel,actions:&DialogsActions,window:&mut Window,cx:&mut App,motion_tier:u32)->AnyElement {
    let locale = ActiveLocaleState::current(cx);
    let app_locale = match locale {
        UiLocale::ZhCn => AppLocale::ZhCn,
        UiLocale::EnUs => AppLocale::EnUs,
    };
    let theme=ActiveThemeState::for_window(window,cx);
    let palette = theme.as_ref().map(|t|t.palette.clone()).unwrap_or_else(||cx.global::<ActiveThemeState>().palette.clone());
    let secondary=theme.as_ref().and_then(|t| t.runtime.css_variables.get("--te-neutral-600")).and_then(|v|twilight_ui::parse_css_color(v)).unwrap_or(palette.fg);
    let focus = window
        .use_keyed_state("navigation-editor-focus", cx, |window, cx| {
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            focus
        })
        .read(cx)
        .clone();
    let compact = window.viewport_size().width <= px(540.);
    let stroke = px(window.scale_factor().floor() / window.scale_factor());
    let pages = order_navigation_pages(&model.catalog.pages(app_locale), &model.draft);
    let motion = reorder::List::get(window,cx,pages.iter().map(|p|p.id.clone()).collect(),motion_tier>120);
    let mut list = div()
        .on_children_prepainted(|bounds, _, cx| {
            twilight_ui::audit::record("navigation-page-list".into(), bounds, cx)
        })
        .id("navigation-page-list").track_scroll(&motion.1)
        .min_h(px(0.))
        .flex_1()
        .overflow_y_scroll();
    for (index, page) in pages.iter().enumerate() {
        let enabled = !model.draft.hidden.contains(&page.id);
        let primary = palette.primary;
        let mut row = div()
            .id(SharedString::from(format!("navigation-row-{}", page.id)))
            .min_h(px(if compact { 56. } else { 68. }))
            .px(px(4.))
            .rounded(px(10.))
            .flex()
            .items_center()
            .gap(px(8.));
        row = row.child(
            div()
                .on_children_prepainted({
                    let id = format!("navigation-drag-{}", page.id);
                    move |bounds, _, cx| twilight_ui::audit::record(id.clone(), bounds, cx)
                })
                .id(SharedString::from(format!("navigation-drag-{}", page.id)))
                .w(px(28.))
                .h(px(36.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .when(!model.pending, |d| {
                    let motion=motion.clone();let id=page.id.clone();
                    d.cursor_grab().on_mouse_down(MouseButton::Left,move|e,w,cx|{
                        motion.begin(&id,e.position,w);cx.stop_propagation();
                    })
                })
                .child(motion.handle(page.id.clone(),prime_icon("bars", px(14.), palette.fg))),
        );
        row = row.child(button(
            format!("nav-tog-{}", page.id),
            div()
                .size(px(14.7))
                .flex().items_center().justify_center()
                .rounded(px(3.))
                .border_1()
                .border_color(if enabled {
                    palette.primary
                } else {
                    palette.card_border
                })
                .bg(if enabled {
                    palette.primary
                } else {
                    palette.card_bg
                })
                .when(enabled, |d| {
                    d.child(prime_icon("check", px(10.), palette.card_bg))
                })
                .into_any_element(),
            model.pending,
            DialogsAction::ToggleNavigationPage(page.id.clone()),
            actions,
            &palette,
        ).p(px(0.)));
        let summary=page.unavailable_reason.as_deref().unwrap_or(&page.description);
        let description = match sidebar_group_id(&page.id) {
            Some(group) => format!("{} · {}", group.label(app_locale), summary),
            None => summary.to_string(),
        };
        use twilight_theme::ThemeIconSlot as Slot;
        let slot = match page.id.as_str() {
            "local-home" => Slot::NavigationHome,
            "search" => Slot::NavigationSearch,
            "streaming-home" => Slot::NavigationStreaming,
            "allSongs" => Slot::NavigationSongs,
            "albums" => Slot::NavigationAlbums,
            "artists" => Slot::NavigationArtists,
            "playlists" | "discover" => Slot::NavigationPlaylists,
            "folders" => Slot::NavigationFolders,
            "genres" => Slot::NavigationGenres,
            "recent" => Slot::NavigationRecent,
            "analytics" => Slot::NavigationAnalytics,
            "radio" => Slot::NavigationRadio,
            "network" => Slot::NavigationNetwork,
            "cloud" => Slot::NavigationCloud,
            "library" => Slot::NavigationFavorite,
            _ => Slot::NavigationPlugin,
        };
        row = row.child(
            div()
                .flex_1()
                .min_w(px(0.))
                .flex()
                .items_center()
                .gap(px(14.))
                .p(px(10.))
                .child(
                    div().w(px(20.)).flex_shrink_0().child(
                        model.catalog.custom_icons.get(&page.id).map(|class|twilight_ui::icons::contribution_icon(class,px(14.),palette.fg))
                            .unwrap_or_else(||twilight_ui::ThemeIcon::new(slot).size(px(14.)).color(palette.fg).into_any_element()),
                    ),
                )
                .child(
                    div()
                        .min_w(px(0.))
                        .flex()
                        .flex_col()
                        .gap(px(5.))
                        .child(
                            div()
                                .text_size(px(14.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(page.title.clone()),
                        )
                        .when(!compact, |d| {
                            d.child(
                                div()
                                    .text_size(px(11.9))
                                    .line_height(px(19.635))
                                    .text_color(secondary)
                                    .child(description),
                            )
                        }),
                ),
        );
        for (name, glyph, offset, edge) in [
            ("up", "arrow-up", -1, index == 0),
            ("down", "arrow-down", 1, index + 1 == pages.len()),
        ] {
            row = row.child(button(
                format!("nav-{name}-{}", page.id),
                prime_icon(glyph, px(14.), palette.fg),
                model.pending || edge,
                DialogsAction::StepNavigationPage {
                    id: page.id.clone(),
                    offset,
                },
                actions,
                &palette,
            ));
        }
        list = list.child(motion.row(page.id.clone(),row,primary));
    }
    let title = div()
        .flex_1()
        .min_w(px(0.))
        .child(
            div()
                .text_size(px(19.6))
                .line_height(px(23.128))
                .font_weight(FontWeight::BOLD)
                .child(l(locale, "编辑页面", "Edit Pages")),
        )
        .child(
            div()
                .mt(px(6.))
                .text_size(px(14.))
                .line_height(px(23.1))
                .text_color(secondary)
                .child(l(
                    locale,
                    "拖动排序，勾选显示；同一栏目内的页面依次排列",
                    "Drag to reorder, check to show; pages in the same section stay grouped in order",
                )),
        );
    let mut panel = div()
        .id("navigation-editor-panel")
        .occlude()
        .w(px(580.))
        .max_w_full()
        .max_h((window.viewport_size().height - px(48.)).min(px(760.)))
        .p(px(if compact { 16. } else { 24. }))
        .border(stroke)
        .border_color(palette.card_border)
        .rounded(palette.dialog_radius)
        .bg(palette.card_bg)
        .text_color(palette.fg)
        .text_size(px(14.))
        .line_height(px(23.1))
        .flex()
        .flex_col()
        .gap(px(16.))
        .on_click(|_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .flex_shrink_0()
                .child(title)
                .child(button(
                    "nav-editor-close".into(),
                    prime_icon("times", px(14.), palette.fg),
                    model.pending,
                    DialogsAction::DismissModal,
                    actions,
                    &palette,
                )),
        )
        .child(div().relative().flex_1().min_h(px(0.)).flex().flex_col().child(list).child(motion.overlay({
            let actions=actions.clone();move|id,target|actions.dispatch(&DialogsAction::MoveNavigationPage{id,target})
        })));
    if !model.error.is_empty() {
        panel = panel.child(div().text_color(palette.danger).child(model.error.clone()));
    }
    let label = |text: &str| {
        div()
            .px(px(6.))
            .py(px(2.))
            .child(text.to_owned())
            .into_any_element()
    };
    panel = panel.child(
        div()
            .flex()
            .items_center()
            .flex_shrink_0()
            .gap(px(8.))
            .pt(px(8.))
            .border_t(stroke)
            .border_color(palette.card_border)
            .child(button(
                "nav-editor-reset".into(),
                label(l(locale, "恢复默认", "Reset to Defaults")),
                model.pending,
                DialogsAction::ResetNavigationPages,
                actions,
                &palette,
            ))
            .child(div().flex_1())
            .child(button(
                "dlg-cancel".into(),
                label(l(locale, "取消", "Cancel")),
                model.pending,
                DialogsAction::DismissModal,
                actions,
                &palette,
            ))
            .child(
                button(
                    "dlg-confirm".into(),
                    label(if model.pending {
                        l(locale, "保存中…", "Saving…")
                    } else {
                        l(locale, "保存", "Save")
                    }),
                    model.pending,
                    DialogsAction::ConfirmModal(DialogKind::NavigationPages),
                    actions,
                    &palette,
                )
                .bg(palette.primary_soft)
                .text_color(palette.primary),
            ),
    );
    let dismiss = actions.clone();
    let key = actions.clone();
    div()
        .id("navigation-editor-overlay")
        .absolute()
        .inset_0()
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .p(px(16.))
        .bg(palette.dialog_backdrop)
        .track_focus(&focus)
        .on_click(move |_, _, _| dismiss.dispatch(&DialogsAction::DismissModal))
        .on_key_down(
            move |event, window, cx| match event.keystroke.key.as_str() {
                "escape" => {
                    motion.cancel(window);
                    key.dispatch(&DialogsAction::DismissModal);
                    cx.stop_propagation();
                }
                "tab" => {
                    if event.keystroke.modifiers.shift {
                        window.focus_prev(cx)
                    } else {
                        window.focus_next(cx)
                    };
                    cx.stop_propagation();
                }
                _ => {}
            },
        )
        .child(panel)
        .into_any_element()
}
