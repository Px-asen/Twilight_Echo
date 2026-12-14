//! Floating controls for the production streaming list. The locator addresses
//! the current display projection, not the playback queue or an unseen part page.
use super::{Detail, Library, view::row};
use gpui::{
    App, Bounds, Context, Div, ListOffset, ListState, Pixels, Window, canvas, div, prelude::*, px,
    rgb, rgba,
};
use twilight_ui::{
    ActiveThemeState, BohrPalette,
    icons::{prime_icon, ui_svg_icon},
};

const LOCATE: &str = "stream-detail-locate-playing";
const BACK_TO_TOP: &str = "stream-detail-back-to-top";
const CROSSHAIR: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"><circle cx="12" cy="12" r="8"/><path d="M12 2v5m0 10v5M2 12h5m10 0h5"/></svg>"#;
const SIZE: f32 = 40.;
const EDGE: f32 = 16.;
const STACK: f32 = SIZE + EDGE;

pub(super) fn has_sticky_heading(list: &ListState) -> bool {
    let pos = list.logical_scroll_top();
    pos.item_ix > 0
        || list
            .bounds_for_item(0)
            .is_some_and(|b| pos.offset_in_item > b.size.height - px(46.))
}

impl Detail {
    fn projected_item(&self, id: &str) -> Option<usize> {
        let row = if self.parts.enabled {
            self.parts.displayed_track_id(id)
        } else {
            self.pages
                .iter()
                .find_map(|(offset, tracks)| {
                    tracks
                        .iter()
                        .position(|track| track["id"].as_str() == Some(id))
                        .map(|index| offset + index)
                })
                .filter(|index| *index < self.total)
        }?;
        // Item zero contains the hero, toolbar, and original table heading.
        Some(row + 1)
    }
}

#[derive(PartialEq)]
struct Controls {
    locate: Option<usize>,
    top: bool,
    bottom: Pixels,
}

fn usable_bottom(
    viewport: Bounds<Pixels>,
    player: Option<twilight_shell::metrics::ShellRect>,
) -> Pixels {
    player
        .filter(|bar| px(bar.x) < viewport.right() && px(bar.right()) > viewport.left())
        .map_or(viewport.bottom(), |bar| viewport.bottom().min(px(bar.y)))
}

fn controls(
    list: &ListState,
    item: Option<usize>,
    player: Option<twilight_shell::metrics::ShellRect>,
) -> Controls {
    let viewport = list.viewport_bounds();
    let bottom = usable_bottom(viewport, player);
    let max = list.max_offset_for_scrollbar().y;
    let visible_top = viewport.top()
        + if has_sticky_heading(list) {
            px(46.)
        } else {
            px(0.)
        };
    let locate = item.filter(|&index| {
        max >= px(8.)
            && bottom - viewport.top() >= px(SIZE * 2. + EDGE * 3.)
            && !list
                .bounds_for_item(index)
                .is_some_and(|row| row.bottom() > visible_top && row.top() < bottom)
    });
    let reveal = (viewport.size.height * 0.5).clamp(px(240.), px(420.));
    let top = viewport.size.height >= px(320.)
        && max >= px(8.)
        && -list.scroll_px_offset_for_scrollbar().y >= reveal
        && bottom - viewport.top() >= px(STACK + SIZE + EDGE * 2.);
    Controls {
        locate,
        top,
        bottom: viewport.bottom() - bottom,
    }
}

impl Library {
    fn player_obstruction(
        &self,
        w: &Window,
        cx: &App,
    ) -> Option<twilight_shell::metrics::ShellRect> {
        let shell = self.shell.as_ref()?.upgrade()?;
        let shell = shell.read(cx);
        let bar = twilight_shell::player_bar::resolve_player_bar_geometry(&shell.model);
        if !shell.model.window.has_player_bar
            || bar.presentation.hidden
            || (bar.presentation.auto_hide && !shell.model.auto_hide_revealed)
        {
            return None;
        }
        if shell.model.custom_layout.is_some() {
            return shell
                .resolve_geometry_with_theme(ActiveThemeState::for_window(w, cx))
                .custom_grid
                .and_then(|grid| grid.player_bar);
        }
        Some(bar.bounds)
    }

    pub(super) fn detail_scroll_controls(
        &self,
        mut body: Div,
        gutter: f32,
        palette: &BohrPalette,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some(detail) = &self.detail else {
            return body;
        };
        let list = detail.list.clone();
        let player = self.player_obstruction(w, cx);
        let item = self
            .current
            .as_ref()
            .filter(|_| !self.busy)
            .and_then(|(id, _)| detail.projected_item(id));
        let shown = controls(&list, item, player);
        for (visible, id, label, bottom) in [
            (
                shown.top,
                BACK_TO_TOP,
                "回到开头",
                shown.bottom + px(EDGE + STACK),
            ),
            (
                shown.locate.is_some(),
                LOCATE,
                "定位正在播放的歌曲",
                shown.bottom + px(EDGE),
            ),
        ] {
            if !visible {
                continue;
            }
            let (bg, hover, border, ink, shadow): (gpui::Hsla, gpui::Hsla, gpui::Hsla, gpui::Hsla, &str) = if let Some(c) = self.echo_float_colors() {
                c
            } else if palette.is_dark {
                (
                    rgba(0x1c1c1fe6).into(),
                    rgba(0x2e2e33f5).into(),
                    rgba(0xffffff24).into(),
                    rgb(0x60a5fa).into(),
                    "0 10px 28px rgba(0,0,0,0.44)",
                )
            } else {
                (
                    rgba(0xffffffeb).into(),
                    rgba(0xffffffff).into(),
                    rgba(0x0f172a1a).into(),
                    rgb(0x2563eb).into(),
                    "0 8px 24px rgba(15,23,42,0.14)",
                )
            };
            let icon = if id == LOCATE {
                ui_svg_icon(CROSSHAIR, px(18.), ink)
            } else {
                prime_icon("arrow-up", px(18.), ink)
            };
            let button = row()
                .id(id)
                .role(gpui::Role::Button)
                .aria_label(label)
                .focusable()
                .tab_stop(true)
                .occlude()
                .size(px(SIZE))
                .justify_center()
                .rounded_full()
                .border_1()
                .border_color(border)
                .bg(bg)
                .shadow(twilight_ui::parse_css_shadows(shadow))
                .cursor_pointer()
                .hover(move |b| b.bg(hover))
                .focus_visible(move |b| b.border_color(ink))
                .child(icon)
                .on_click(cx.listener(move |s, _, w, cx| {
                    s.activate_scroll_control(id, w, cx);
                    cx.stop_propagation();
                }));
            body = body.child(
                div()
                    .absolute()
                    .right(px(gutter + EDGE))
                    .bottom(bottom)
                    .on_children_prepainted(move |bounds, w, cx| {
                        twilight_ui::audit::record(
                            format!("window:{:?}:{id}", w.window_handle().window_id()),
                            bounds.clone(),
                            cx,
                        );
                        twilight_ui::audit::record(id.into(), bounds, cx);
                    })
                    .child(button),
            );
        }
        // Resize and measured row heights settle during list layout, after render.
        body.child(
            canvas(
                move |_, w, _| {
                    if controls(&list, item, player) != shown {
                        w.request_layout_retry();
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_0(),
        )
    }

    fn activate_scroll_control(&self, id: &str, w: &mut Window, cx: &mut Context<Self>) {
        let Some(detail) = &self.detail else { return };
        let list = &detail.list;
        if id == BACK_TO_TOP {
            list.scroll_to(ListOffset {
                item_ix: 0,
                offset_in_item: px(0.),
            });
        } else {
            let player = self.player_obstruction(w, cx);
            let item = self
                .current
                .as_ref()
                .filter(|_| !self.busy)
                .and_then(|(id, _)| detail.projected_item(id));
            let Some(index) = controls(list, item, player).locate else {
                return;
            };
            let viewport = list.viewport_bounds();
            let center = (viewport.top() + usable_bottom(viewport, player)) * 0.5;
            let row_center = list.bounds_for_item(index).map_or_else(
                || {
                    list.scroll_to(ListOffset {
                        item_ix: index,
                        offset_in_item: px(0.),
                    });
                    // An unmeasured track has the list's standard track estimate.
                    viewport.top() + px(32.)
                },
                |row| (row.top() + row.bottom()) * 0.5,
            );
            list.scroll_by(row_center - center);
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use twilight_shell::metrics::ShellRect;

    #[test]
    fn ordinary_detail_uses_display_order_with_header_and_ignores_stale_rows() {
        let mut detail = Detail::new(json!({"id":"release"}));
        detail
            .pages
            .insert(200, vec![json!({"id":"last"}), json!({"id":"obsolete"})]);
        detail.total = 201;
        assert_eq!(detail.projected_item("last"), Some(201));
        assert_eq!(detail.projected_item("obsolete"), None);
        detail.parts.enabled = true;
        assert_eq!(detail.projected_item("last"), None);
    }

    #[test]
    fn docked_player_only_clips_a_scrollport_it_overlaps() {
        let viewport = Bounds::new(
            gpui::point(px(100.), px(40.)),
            gpui::size(px(550.), px(687.)),
        );
        assert_eq!(usable_bottom(viewport, None), px(727.));
        assert_eq!(
            usable_bottom(viewport, Some(ShellRect::new(110., 645., 530., 70.))),
            px(645.)
        );
        assert_eq!(
            usable_bottom(viewport, Some(ShellRect::new(5., 645., 80., 70.))),
            px(727.)
        );
    }
}
