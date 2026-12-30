//! Original playlist component boundaries over the existing native controls.
use super::{LocalPagesView, catalog_table, home_shelves_css as paint, library_css};
use gpui::{prelude::*, *};
use std::{cell::Cell, rc::Rc};
use twilight_theme::native_style::{ComputedStyle, Element as CssElement};
use twilight_ui::native_style_scope::{NativeStyleScope, current, scope};

pub(crate) const APPLICATION: &str = "data-v-te-application-playlists";
pub(crate) const SHELF: &str = "data-v-te-playlist-library";
pub(crate) const LIFECYCLE: &str = "data-v-te-playlist-lifecycle";
pub(crate) fn semantic(component: &str, tag: &str, classes: &[&str]) -> CssElement {
    CssElement::new(tag, classes).attribute(component, "")
}
pub(crate) fn shelf_node(tag: &str, classes: &[&str]) -> CssElement {
    semantic(SHELF, tag, classes)
}
pub(crate) fn lifecycle_node(tag: &str, classes: &[&str]) -> CssElement {
    semantic(LIFECYCLE, tag, classes)
}
pub(crate) trait PlaylistElement: Element + Styled + Sized {
    fn shelf(self, tag: &str, classes: &[&str], key: impl Into<String>) -> NativeStyleScope<Self> {
        node(self, shelf_node(tag, classes), key)
    }
    fn manual(self, tag: &str, classes: &[&str], key: impl Into<String>) -> NativeStyleScope<Self> {
        computed_node(self, library_css::semantic(tag, classes), key)
    }
    fn lifecycle(
        self,
        tag: &str,
        classes: &[&str],
        key: impl Into<String>,
    ) -> NativeStyleScope<Self> {
        computed_node(self, lifecycle_node(tag, classes), key)
    }
}
impl<E: Element + Styled> PlaylistElement for E {}

fn computed_node<E: Element + Styled>(
    element: E,
    semantic: CssElement,
    key: impl Into<String>,
) -> NativeStyleScope<E> {
    let key = key.into();
    let style_key = key.clone();
    scope(element, semantic)
        .generated_paint()
        .resolve_style(move |element, css, window, cx| {
            observe(&style_key, css, window, cx);
            paint::computed_extra(element, css, window)
        })
        .observe_bounds(move |bounds, _, cx| {
            twilight_ui::audit::record(key.clone(), vec![bounds], cx)
        })
}

pub(crate) fn node<E: Element + Styled>(
    element: E,
    semantic: CssElement,
    key: impl Into<String>,
) -> NativeStyleScope<E> {
    let key = key.into();
    let style_key = key.clone();
    scope(element, semantic)
        .resolve_style(move |element, css, window, cx| {
            observe(&style_key, css, window, cx);
            paint::extra(element, css, window)
        })
        .observe_bounds(move |bounds, _, cx| {
            twilight_ui::audit::record(key.clone(), vec![bounds], cx)
        })
}
fn observe(key: &str, css: Option<&ComputedStyle>, window: &Window, cx: &mut App) {
    if let Some(css) = css.filter(|_| {
        cx.try_global::<twilight_ui::audit::NativeUiAudit>()
            .is_some()
    }) {
        cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert(
            format!("playlist-css-node-{:?}-{key}", window.window_handle().window_id()),
            serde_json::json!({"properties":css.properties,"font":css.font_px,"unsupported":css.patch.unsupported_values}).to_string(),
        );
    }
}
pub(crate) fn label(
    key: impl Into<SharedString>,
    value: impl Into<SharedString>,
) -> crate::home_text::TrackedText {
    crate::home_text::TrackedText::new(key, value)
        .css_tracking()
        .fractional_line_height()
}

pub(crate) fn interactive(
    element: Stateful<Div>,
    semantic: CssElement,
    key: impl Into<String>,
) -> NativeStyleScope<Stateful<Div>> {
    interactive_box(element, semantic, key.into(), false, None)
}

pub(crate) fn computed_interactive(
    element: Stateful<Div>,
    semantic: CssElement,
    key: impl Into<String>,
) -> NativeStyleScope<Stateful<Div>> {
    interactive_box(element, semantic, key.into(), true, None)
}

pub(crate) fn computed_interactive_focus(
    element: Stateful<Div>, semantic: CssElement, key: impl Into<String>, focus: FocusHandle,
) -> NativeStyleScope<Stateful<Div>> {
    interactive_box(element, semantic, key.into(), true, Some(focus))
}

fn interactive_box(
    element: Stateful<Div>,
    semantic: CssElement,
    key: String,
    computed: bool,
    supplied_focus: Option<FocusHandle>,
) -> NativeStyleScope<Stateful<Div>> {
    let prepare_key = key.clone();
    let scoped = if computed {
        computed_node(element, semantic, key)
    } else {
        node(element, semantic, key)
    };
    scoped.prepare(move |element, node, window, cx| {
        let enabled = !node.state.disabled;
        // The article is a hover surface. Its open/action buttons, not the
        // article itself, are the source's keyboard stops.
        let tab_stop = enabled && matches!(node.tag.as_str(), "button" | "select");
        let focus = supplied_focus.unwrap_or_else(|| window
            .use_keyed_state(format!("{prepare_key}-css-focus"), cx, |_, cx| {
                cx.focus_handle()
            })
            .read(cx)
            .clone()).tab_stop(tab_stop);
        let state = window.use_keyed_state(format!("{prepare_key}-css-state"), cx, |_, _| {
            (false, false)
        });
        let (hover, active) = *state.read(cx);
        node.state.hover = hover;
        node.state.active = active && !node.state.disabled;
        node.state.focus = focus.is_focused(window);
        node.state.focus_visible = node.state.focus && window.last_input_was_keyboard();
        let hover_state = state.clone();
        let down_state = state.clone();
        if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some() {
            cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert(
                format!("window:{:?}:playlist-state-{prepare_key}", window.window_handle().window_id()),
                serde_json::json!({"hover":hover,"active":node.state.active,"focusVisible":node.state.focus_visible,"disabled":!enabled}).to_string(),
            );
        }
        let outline = (node.state.focus_visible && enabled).then_some((
            2.,
            3.,
            0.,
            window.text_style().color,
        ));
        element
            .track_focus(&focus)
            .tab_stop(tab_stop)
            .aria_disabled(!enabled)
            .on_hover(move |hover, window, cx| {
                hover_state.update(cx, |state, cx| {
                    state.0 = *hover;
                    if !hover {
                        state.1 = false;
                    }
                    cx.notify();
                });
                window.refresh();
            })
            .when(enabled, |element| {
                element
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        down_state.update(cx, |state, cx| {
                            state.1 = true;
                            cx.notify();
                        });
                        window.refresh();
                    })
                    .on_mouse_up(MouseButton::Left, move |_, window, cx| {
                        state.update(cx, |state, cx| {
                            state.1 = false;
                            cx.notify();
                        });
                        window.refresh();
                    })
            })
            .child(paint::outline_mode(outline, computed))
    })
}

#[derive(IntoElement)]
pub(crate) struct Icon {
    pub glyph: &'static str,
    pub size: f32,
}
impl RenderOnce for Icon {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let style = current(window, cx).map(|context| context.current_style());
        let size = style.as_ref().map_or(self.size, |style| style.font_px);
        twilight_ui::icons::prime_icon(self.glyph, px(size), window.text_style().color)
    }
}
pub(crate) fn icon(
    glyph: &'static str,
    size: f32,
    key: impl Into<String>,
) -> NativeStyleScope<Div> {
    div()
        .text_size(px(size))
        .flex()
        .items_center()
        .justify_center()
        .child(Icon { glyph, size })
        .shelf("i", &["pi"], key)
}

#[derive(IntoElement)]
pub(crate) struct Search {
    pub value: String,
    pub actions: super::LocalPagesActions,
}
impl RenderOnce for Search {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = twilight_ui::ActiveThemeState::for_window(window, cx)
            .cloned()
            .unwrap_or_default();
        let locale = twilight_ui::ActiveLocaleState::current(cx);
        let focus = window
            .use_keyed_state("playlist-search-focus", cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let child_focus = focus.clone();
        let input = twilight_ui::BohrInput::new("playlist-library-search", self.value)
            .track_focus(focus)
            .css_semantic(shelf_node("input", &[]).attribute("aria-label", "搜索歌单"))
            .css_full_style()
            .font_size(13.)
            .w_full()
            .h(px(38.))
            .px(px(0.))
            .border_0()
            .rounded_none()
            .bg(transparent_black())
            .placeholder(twilight_ui::l(
                locale,
                "搜索歌单名称或类型",
                "Search playlists by name or type",
            ))
            .on_change(move |value, _, _| {
                self.actions
                    .dispatch(&super::LocalPagesAction::SetPlaylistSearch(value))
            });
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .w(px(340.))
            .max_w_full()
            .px(px(12.))
            .border_1()
            .border_color(theme.palette.card_border)
            .rounded(px(7.))
            .bg(theme.palette.subtle_bg)
            .text_color(theme.palette.fg_muted)
            .child(icon("search", 14., "playlist-search-icon"))
            .child(input)
            .shelf("label", &[], "playlist-search-label")
            .prepare(move |element, node, window, cx| {
                node.state.focus_within = child_focus.contains_focused(window, cx);
                element
            })
    }
}

#[derive(IntoElement)]
pub(crate) struct ManualSearch {
    pub value: String,
    pub actions: super::LocalPagesActions,
}
impl RenderOnce for ManualSearch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = twilight_ui::ActiveThemeState::for_window(window, cx).cloned().unwrap_or_default();
        let locale = twilight_ui::ActiveLocaleState::current(cx);
        let focus = window.use_keyed_state("manual-search-focus", cx, |_, cx| cx.focus_handle()).read(cx).clone();
        let active = focus.clone();
        let changes = self.actions.clone();
        let clear = self.actions.clone();
        let has_value = !self.value.is_empty();
        let input = twilight_ui::BohrInput::new("sl-search", self.value)
            .track_focus(focus)
            .css_semantic(library_css::semantic("input", &["search-input"]))
            .css_full_style()
            .font_size(13.)
            .flex_1().min_w_0().h_full().px(px(0.)).border_0().rounded_none()
            .bg(transparent_black())
            .placeholder(twilight_ui::l(locale, "搜索歌曲、歌手、专辑或文件夹", "Search songs, artists, albums, or folders"))
            .on_change(move |value, _, _| changes.dispatch(&super::LocalPagesAction::SetSearchQuery(value)));
        div().flex().items_center().h(px(36.)).px(px(14.)).rounded_full()
            .w(px((window.viewport_size().width.as_f32() * 0.32).clamp(260., 420.)))
            .min_w_0().max_w_full().border_1().border_color(theme.palette.card_border)
            .bg(theme.palette.card_bg)
            .child(div().text_size(px(14.)).mr(px(8.)).flex_shrink_0()
                .child(Icon { glyph: "search", size: 14. })
                .manual("i", &["pi", "search-icon"], "manual-search-icon"))
            .child(input)
            .when(has_value, |root| root.child(computed_interactive(
                catalog_table::control("sl-search-clear".into(), super::LocalPagesAction::SetSearchQuery(String::new()), &clear)
                    .role(Role::Button).aria_label(twilight_ui::l(locale, "清除搜索", "Clear search"))
                    .size(px(20.)).ml(px(6.)).rounded_full().flex_shrink_0().flex().items_center().justify_center()
                    .child(div().text_size(px(10.)).child(Icon { glyph: "times", size: 10. })
                        .manual("i", &["pi"], "manual-search-clear-icon")),
                library_css::semantic("button", &["search-clear"]), "manual-search-clear")))
            .manual("div", &["search-box"], "manual-search")
            .prepare(move |element, node, window, cx| {
                node.state.focus_within = active.contains_focused(window, cx);
                if node.state.focus_within { node.classes.push("focused".into()); }
                element
            })
    }
}

pub(crate) fn application(child: impl IntoElement) -> NativeStyleScope<Div> {
    use twilight_theme::native_style::{Color, StylePatch};
    use twilight_ui::native_style_paint::{StyleMetrics, apply};

    node(
        div().size_full().min_h_0().child(node(
            div().size_full().min_h_0().child(child),
            semantic(APPLICATION, "div", &["playlist-content"]),
            "playlist-content",
        )),
        semantic(APPLICATION, "section", &["application-playlists-page"]),
        "application-playlists-page",
    )
    .resolve_style(|element, css, window, cx| {
        observe("application-playlists-page", css, window, cx);
        let element = paint::extra(element, css, window);
        let Some(css) = css.filter(|css| css.patch.background.is_none()) else {
            return element;
        };
        // The shell owns this page's height. Only restore the component's
        // baseline fill; adopting its browser 100vh would cover the transport.
        let patch = StylePatch {
            background: css.properties.get("background-color").and_then(|value| Color::parse(value)),
            ..Default::default()
        };
        apply(element, &patch, StyleMetrics {
            viewport: [window.viewport_size().width.as_f32(), window.viewport_size().height.as_f32()],
            font_px: css.font_px,
            root_font_px: css.root_font_px,
            current_color: window.text_style().color,
        })
    })
}
pub(crate) fn shelf_root(element: Stateful<Div>) -> NativeStyleScope<Stateful<Div>> {
    node(
        element,
        shelf_node("main", &["playlist-library"]).attribute(APPLICATION, ""),
        "playlist-library",
    )
}
pub(crate) fn manual_root(element: Stateful<Div>) -> NativeStyleScope<Stateful<Div>> {
    computed_node(
        element,
        library_css::semantic("div", &["song-list"]).attribute(APPLICATION, ""),
        "manual-song-list",
    )
}

pub(crate) fn grid(element: Div, initial_width: f32) -> NativeStyleScope<Div> {
    let width = Rc::new(Cell::new(initial_width));
    let prepared = width.clone();
    let measured = width.clone();
    node(
        element,
        shelf_node("section", &["playlist-grid"]),
        "playlist-grid",
    )
    .prepare(move |element, _, window, cx| {
        let width = window.use_keyed_state("playlist-grid-width", cx, |_, _| initial_width);
        prepared.set(*width.read(cx));
        element
    })
    .resolve_style(move |mut element, css, window, cx| {
        observe("playlist-grid", css, window, cx);
        element = paint::extra(element, css, window);
        let columns = css.and_then(|style| {
            style
                .properties
                .get("grid-template-columns")
                .map(|value| (style, value))
        });
        if let Some((style, value)) = columns {
            let value = value.replace(' ', "");
            if let Some((repeat, tracks)) = value
                .strip_prefix("repeat(")
                .and_then(|value| value.strip_suffix(')'))
                .and_then(|value| value.split_once(','))
            {
                let count = if repeat == "auto-fill" || repeat == "auto-fit" {
                    tracks
                        .strip_prefix("minmax(")
                        .and_then(|value| value.split_once(','))
                        .and_then(|(minimum, _)| paint::pixels(minimum, style.font_px, window))
                        .map(|minimum| {
                            let gap = style
                                .properties
                                .get("column-gap")
                                .and_then(|value| paint::pixels(value, style.font_px, window))
                                .unwrap_or(12.);
                            ((width.get() + gap) / (minimum + gap)).floor().max(1.) as u16
                        })
                } else {
                    repeat.parse::<u16>().ok().filter(|count| *count > 0)
                };
                if let Some(count) = count {
                    element = element.grid_cols(count);
                }
            }
        }
        element
    })
    .observe_layout(move |bounds, window, cx| {
        if (bounds.width - measured.get()).abs() > 0.5 {
            let width = window.use_keyed_state("playlist-grid-width", cx, |_, _| initial_width);
            width.update(cx, |width, _| *width = bounds.width);
            window.refresh();
        }
    })
}

pub(crate) fn rows(
    p: &LocalPagesView,
    total: usize,
    dark: bool,
    cx: &gpui::Context<LocalPagesView>,
) -> impl IntoElement {
    let source = p.library_rows.clone();
    let cache = p.row_cache.clone();
    let owner = cx.entity_id();
    let tracks = p.model.tracks.clone();
    let ranges = p.selection.selected_ranges.clone();
    let selecting = p.selection.selected_count() > 0 || p.selection.managing;
    let active = p.model.active_track_id.clone();
    let generation = p.model.content_revision;
    let actions = p.actions.clone();
    library_css::PageRows::new(
        total,
        move |range, window, cx| {
            let rows = source.as_ref().map_or_else(
                || {
                    Ok(range
                        .clone()
                        .map(|index| tracks.get(index).cloned().map(|track| (index, std::sync::Arc::new(track))))
                        .collect())
                },
                |source| cache.get(source, range.clone(), owner, &actions, window, cx),
            );
            match rows {
                Ok(rows) => rows
                    .into_iter()
                    .map(|row| {
                        let Some((index, track)) = row else {
                            return div().w_full().into_any_element();
                        };
                        let selected = ranges
                            .iter()
                            .any(|&(start, end)| start <= index && index < end);
                        catalog_table::row(
                            &track,
                            index,
                            index,
                            selecting,
                            selected,
                            active.as_deref() == Some(&track.id),
                            dark,
                            track.version_label.clone(),
                            Some(catalog_table::ManualDrag {
                                generation,
                                index,
                                ranges: ranges.clone(),
                                title: track.title.clone(),
                            }),
                            &actions,
                            window,
                            cx,
                        )
                    })
                    .collect(),
                Err(error) => {
                    let message = match error {
                        super::RowsReadError::Stale => "正在刷新歌曲列表…".into(),
                        super::RowsReadError::Failed(message) => message,
                    };
                    range.enumerate()
                        .map(|(offset, _)| div().w_full().when(offset == 0, |d| d.child(message.clone())).into_any_element())
                        .collect()
                }
            }
        },
        p.table_scroll.clone(),
        p.library_table_geometry.clone(),
    )
    .row_semantic(library_css::row_semantic(false, false, true))
}
