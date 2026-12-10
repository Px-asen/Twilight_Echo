//! Native counterpart of useDomTrackLocator: register painted song rows, not catalog positions.
use super::{HomeVariant, LocalPagesView};
use twilight_ui::native_style_scope::NativeStyleElement as _;
use gpui::prelude::*;
use gpui::{AnyElement, Bounds, Context, Div, Pixels, Role, ScrollHandle, Window, canvas, div, px};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

#[derive(Copy, Clone, Default)]
pub struct HomeChrome {
    pub bar: Option<[f32; 4]>,
    pub title: Option<[f32; 4]>,
    pub motion: bool,
}
#[derive(Copy, Clone, Debug, Default, PartialEq)]
struct Controls {
    top: Option<(i32, i32)>,
    locate: Option<(i32, i32)>,
}
#[derive(Default)]
struct Observed {
    controls: Controls,
    target: Option<f32>,
    viewport: [f32; 2],
    offset: f32,
    limit: f32,
}
#[derive(Default, Clone)]
pub(super) struct HomeLocator {
    scroll: ScrollHandle,
    rows: Rc<RefCell<Vec<Bounds<Pixels>>>>,
    observed: Rc<RefCell<Observed>>,
    animation: Rc<Cell<u64>>,
    variant: Option<HomeVariant>,
}
fn overlap_x(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] < b[0] + b[2] && a[0] + a[2] > b[0]
}
fn artist_anchor(
    host: [f32; 4],
    window: [f32; 2],
    chrome: HomeChrome,
    gutter: f32,
    offset: f32,
    limit: f32,
) -> Option<(i32, i32)> {
    let [x, y, width, height] = host;
    let client_height = height + chrome.title
        .filter(|title| overlap_x(*title, host) && (title[1] + title[3] - y).abs() <= 1.)
        .map_or(0., |title| title[3]);
    if client_height < 320. || limit < 8. || offset < (client_height * 0.5).clamp(240., 420.) {
        return None;
    }
    let mut bottom = (y + height).min(window[1]);
    if let Some(bar) = chrome.bar.filter(|bar| overlap_x(*bar, host)) {
        bottom = bottom.min(bar[1]);
    }
    let ax = (x + width - gutter).min(window[0]) - 56.;
    // SongList registers the playing-track companion even on artist tabs
    // without rows. Chromium keeps its lower slot reserved when hidden.
    let ay = bottom - 56. - 56.;
    if ax < x + 16. || ay < y + 16. || ax < 0. || ay < 0. {
        return None;
    }
    Some(((ax.round() - x.round()) as i32, (ay.round() - y.round()) as i32))
}
fn policy(
    host: [f32; 4],
    window: [f32; 2],
    chrome: HomeChrome,
    offset: f32,
    limit: f32,
    rows: impl Iterator<Item = (f32, f32)>,
) -> Observed {
    let [x, y, width, height] = host;
    let mut top = y.max(0.);
    let mut bottom = (y + height).min(window[1]);
    if let Some(t) = chrome
        .title
        .filter(|t| overlap_x(*t, host) && t[1] <= top && t[1] + t[3] > top)
    {
        top = t[1] + t[3];
    }
    if let Some(b) = chrome.bar.filter(|b| overlap_x(*b, host)) {
        bottom = bottom.min(b[1]);
    }
    let mut out = Observed {
        viewport: [top, bottom],
        offset,
        limit,
        ..Default::default()
    };
    let ax = (x + width - 10.).min(window[0]) - 16. - 40.;
    let ay = bottom - 16. - 40.;
    if limit < 8. || height < 128. || ay < y + 16. || ax < x + 16. || bottom <= top {
        return out;
    }
    let anchor = (
        (ax.round() - x.round()) as i32,
        (ay.round() - y.round()) as i32,
    );
    let center = (top + bottom) / 2.;
    let mut closest = None::<f32>;
    let mut visible = false;
    for (r, b) in rows.filter(|(r, b)| r < b) {
        if b > top && r < bottom {
            visible = true;
            break;
        }
        let d = (r + b) / 2. - center;
        if closest.is_none_or(|prev| d.abs() < prev.abs()) {
            closest = Some(d);
        }
    }
    if !visible && let Some(d) = closest {
        out.controls.locate = Some(anchor);
        out.target = Some((offset + d).clamp(0., limit));
    }
    // Once registered, the companion always owns the bottom slot, even on a page with no matches.
    if height >= 320. && offset >= (height * 0.5).clamp(240., 420.) && ay - 56. >= top {
        out.controls.top = Some((anchor.0, anchor.1 - 56));
    }
    out
}
impl HomeLocator {
    pub(super) fn reset(&mut self, variant: Option<HomeVariant>) {
        if self.variant != variant {
            self.variant = variant;
            self.animation.set(self.animation.get().wrapping_add(1));
            self.scroll = ScrollHandle::new();
            self.rows.borrow_mut().clear();
            *self.observed.borrow_mut() = Default::default();
        }
    }
    fn set_y(&self, n: f32) {
        let mut off = self.scroll.offset();
        off.y = px(-n);
        self.scroll.set_offset(off);
    }
    fn animate(&self, window: &mut Window, to: f32, smooth: bool) {
        let epoch = self.animation.get().wrapping_add(1);
        self.animation.set(epoch);
        let at = -self.scroll.offset().y.as_f32();
        if !smooth || (at - to).abs() < 1. {
            self.set_y(to);
            window.refresh();
            return;
        }
        fn next(
            l: HomeLocator,
            w: &mut Window,
            epoch: u64,
            start: Instant,
            from: f32,
            to: f32,
            last: f32,
        ) {
            w.on_next_frame(move |w, _| {
                if l.animation.get() != epoch || (-l.scroll.offset().y.as_f32() - last).abs() > 1. {
                    return;
                }
                let t = (start.elapsed().as_secs_f32() / Duration::from_millis(240).as_secs_f32())
                    .clamp(0., 1.);
                let value = from + (to - from) * (1. - (1. - t).powi(3));
                l.set_y(value);
                w.refresh();
                if t < 1. {
                    next(l, w, epoch, start, from, to, value);
                }
            });
            // on_next_frame schedules the platform frame even from an input handler.
        }
        next(self.clone(), window, epoch, Instant::now(), at, to, at);
    }
    fn activate(&self, id: &str, w: &mut Window, smooth: bool) {
        let target = if id == "home-scroll-top" {
            Some(0.)
        } else {
            self.observed.borrow().target
        };
        if let Some(target) = target {
            self.animate(w, target, smooth);
        }
    }
    pub(super) fn wrap(
        &self,
        content: impl IntoElement,
        chrome: HomeChrome,
        preview: bool,
        cx: &mut Context<LocalPagesView>,
    ) -> AnyElement {
        let rows = self.rows.clone();
        let l = self.clone();
        let weak = cx.weak_entity();
        let dark =
            cx.global::<twilight_ui::ActiveThemeState>().tone == twilight_theme::ThemeTone::Dark;
        let (bg, hover, border, ink, shadow, y, blur) = if dark {
            (
                gpui::rgba(0x1c1c1fe6),
                gpui::rgba(0x2e2e33f5),
                gpui::rgba(0xffffff24),
                gpui::rgb(0x60a5fa),
                gpui::rgba(0x00000070),
                10.,
                28.,
            )
        } else {
            (
                gpui::rgba(0xffffffeb),
                gpui::rgb(0xffffff),
                gpui::rgba(0x0f172a1a),
                gpui::rgb(0x2563eb),
                gpui::rgba(0x0f172a24),
                8.,
                24.,
            )
        };
        let material = gpui::BoxShadow {
            inset:false, color: shadow.into(),
            offset: gpui::point(px(0.), px(y)),
            blur_radius: px(blur),
            spread_radius: px(0.),
        };
        let control = l.observed.borrow().controls;
        let mut result = div()
            .relative()
            .size_full()
            .child(
                canvas(move |_, _, _| rows.borrow_mut().clear(), |_, _, _, _| {})
                    .absolute()
                    .inset_0()
                    .size_full(),
            )
            .child({
                let scroll = div()
                    .id("lp-home-scroll")
                    .size_full()
                    .track_scroll(&self.scroll)
                    .overflow_y_scroll()
                    .pr(px(10.))
                    .child(content);
                if self.variant==Some(HomeVariant::LocalHome) {
                    let scope=scroll.css_scope("div", &["home", "dashboard-wrapper"])
                        .css_attribute(super::home_css::COMPONENT,"");
                    if preview {
                        scope.css_attribute("data-home-preview", "").into_any_element()
                    } else {scope.into_any_element()}
                } else if self.variant==Some(HomeVariant::ArchiveHome) {
                    super::home_variants::archive_css::root(scroll).into_any_element()
                } else { scroll.into_any_element() }
            })
            .child(
                canvas(
                    move |b, w, cx| {
                        let s = w.viewport_size();
                        let h = [
                            b.origin.x.as_f32(),
                            b.origin.y.as_f32(),
                            b.size.width.as_f32(),
                            b.size.height.as_f32(),
                        ];
                        let m = policy(
                            h,
                            [s.width.as_f32(), s.height.as_f32()],
                            chrome,
                            -l.scroll.offset().y.as_f32(),
                            l.scroll.max_offset().y.as_f32(),
                            l.rows.borrow().iter().map(|r| {
                                (r.origin.y.as_f32(), (r.origin.y + r.size.height).as_f32())
                            }),
                        );
                        let changed = l.observed.borrow().controls != m.controls;
                        *l.observed.borrow_mut() = m;
                        if changed {
                            let _ = weak.update(cx, |_, cx| cx.notify());
                            w.request_animation_frame();
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0()
                .size_full(),
            );
        let locale = twilight_ui::ActiveLocaleState::current(cx);
        for (id, label, glyph, placement) in [
            (
                "home-scroll-top",
                twilight_ui::l(locale, "回到顶部", "Back to top"),
                "\u{e08e}",
                control.top,
            ),
            (
                "home-locate-current",
                twilight_ui::l(locale, "定位正在播放的歌曲", "Locate currently playing track"),
                "\u{e1d6}",
                control.locate,
            ),
        ] {
            if let Some((x, y)) = placement {
                let l = self.clone();
                let keyboard = self.clone();
                result = result.child(
                    div()
                        .on_children_prepainted(move |b, _, cx| {
                            twilight_ui::audit::record(id.into(), b, cx)
                        })
                        .id(id)
                        .role(Role::Button)
                        .aria_label(label)
                        .focusable()
                        .tab_stop(true)
                        .occlude()
                        .absolute()
                        .left(px(x as f32))
                        .top(px(y as f32))
                        .size(px(40.))
                        .rounded_full()
                        .bg(bg)
                        .border_1()
                        .border_color(border)
                        .hover(move |d| d.bg(hover))
                        .shadow(vec![material.clone()])
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_center()
                        .on_key_down(move |e, w, cx| {
                            if matches!(e.keystroke.key.as_str(), "enter" | "space" | " ") {
                                cx.stop_propagation();
                                w.prevent_default();
                                keyboard.activate(id, w, chrome.motion);
                            }
                        })
                        .on_click(move |_, w, _| l.activate(id, w, chrome.motion))
                        .child(
                            div()
                                .font_family("Phosphor")
                                .text_size(px(18.))
                                .line_height(px(18.))
                                .text_color(ink)
                                .child(glyph),
                        ),
                );
            }
        }
        result.into_any_element()
    }
}
impl LocalPagesView {
    /// Place inside the relative outer element of each real song row, never the hero.
    pub(super) fn home_track_marker(&self, id: &str) -> AnyElement {
        if self.model.active_track_id.as_deref() != Some(id) {
            return div().absolute().size(px(0.)).into_any_element();
        }
        let rows = self.home_locator.rows.clone();
        canvas(
            move |bounds, _, _| rows.borrow_mut().push(bounds),
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
        .size_full()
        .into_any_element()
    }
    #[doc(hidden)]
    pub fn home_scroll_observation(&self) -> serde_json::Value {
        let l = &self.home_locator;
        let v = l.observed.borrow();
        serde_json::json!({"top":v.controls.top,"locate":v.controls.locate,"target":v.target,"viewport":v.viewport,
          "offset":v.offset,"max":v.limit,"rows":l.rows.borrow().iter().map(|b|[b.origin.y.as_f32(),(b.origin.y+b.size.height).as_f32()]).collect::<Vec<_>>()})
    }
}
/// The artist overview and identity tab reserve the SongList companion slot.
pub(super) fn artist_back_to_start(
    mut host: Div,
    scroll: &ScrollHandle,
    gutter: f32,
    chrome: HomeChrome,
    window: &mut Window,
    cx: &mut Context<LocalPagesView>,
) -> Div {
    const ID: &str = "artist-scroll-top";
    let locator = window.use_keyed_state(ID, cx, |_, _| HomeLocator::default()).read(cx).clone();
    let current = locator.observed.borrow().controls.top;
    let observed = locator.observed.clone();
    let handle = scroll.clone();
    let entity = cx.weak_entity();
    host = host.child(canvas(
        move |b, w, cx| {
            let vw = w.viewport_size();
            let next = artist_anchor(
                [b.origin.x.as_f32(), b.origin.y.as_f32(), b.size.width.as_f32(), b.size.height.as_f32()],
                [vw.width.as_f32(), vw.height.as_f32()], chrome, gutter,
                -handle.offset().y.as_f32(), handle.max_offset().y.as_f32(),
            );
            if next != observed.borrow().controls.top {
                observed.borrow_mut().controls.top = next;
                let _ = entity.update(cx, |_, cx| cx.notify());
                w.request_animation_frame();
            }
        },
        |_, _, _, _| {},
    ).absolute().inset_0().size_full());
    let Some((x, y)) = current else { return host };
    let dark = twilight_ui::ActiveThemeState::for_window(window, cx)
        .is_some_and(|theme| theme.tone == twilight_theme::ThemeTone::Dark);
    let (bg, hover, border, ink, shadow, shadow_y, blur) = if dark {
        (0x1c1c1fe6, 0x2e2e33f5, 0xffffff24, 0x60a5fa, 0x00000070, 10., 28.)
    } else {
        (0xffffffeb, 0xffffffff, 0x0f172a1a, 0x2563eb, 0x0f172a24, 8., 24.)
    };
    let label = twilight_ui::l(twilight_ui::ActiveLocaleState::current(cx), "回到开头", "Back to Top");
    let locator = HomeLocator { scroll: scroll.clone(), ..locator };
    let keyboard = locator.clone();
    let button = div()
        .id(ID).role(Role::Button).aria_label(label).focusable().tab_stop(true).occlude()
        .size_full().rounded_full()
        .flex().items_center().justify_center().cursor_pointer()
        .bg(gpui::rgba(bg)).border_1().border_color(gpui::rgba(border))
        .hover(move |d| d.bg(gpui::rgba(hover)))
        .shadow(vec![gpui::BoxShadow {
            inset: false, color: gpui::rgba(shadow).into(), offset: gpui::point(px(0.), px(shadow_y)),
            blur_radius: px(blur), spread_radius: px(0.),
        }])
        .on_click(move |_, w, cx| locator.animate(w, 0., chrome.motion && !cx.reduce_motion()))
        .on_key_down(move |e, w, cx| {
            if matches!(e.keystroke.key.as_str(), "enter" | "space" | " ") {
                cx.stop_propagation();
                w.prevent_default();
                keyboard.animate(w, 0., chrome.motion && !cx.reduce_motion());
            }
        })
        .child(div().font_family("Phosphor").text_size(px(18.)).line_height(px(18.))
            .text_color(gpui::rgb(ink)).child("\u{e08e}"));
    host.child(div().absolute().left(px(x as f32)).top(px(y as f32)).size(px(40.))
        .on_children_prepainted(|bounds, _, cx| twilight_ui::audit::record(ID.into(), bounds, cx))
        .child(button))
}
#[cfg(test)]
mod tests {
    use super::*;
    fn layout(offset: f32, rows: &[(f32, f32)]) -> Observed {
        policy(
            [4., 0., 1000., 700.],
            [1010., 704.],
            HomeChrome {
                bar: Some([18., 620., 970., 72.]),
                title: Some([0., 0., 1010., 40.]),
                motion: false,
            },
            offset,
            1000.,
            rows.iter().copied(),
        )
    }
    #[test]
    fn closest_duplicate_visible_copies_filtered_pages_and_reserved_slots() {
        let hidden = layout(360., &[(-240., -120.), (660., 700.)]);
        assert_eq!(hidden.viewport, [40., 620.]);
        assert_eq!(hidden.target, Some(710.));
        assert_eq!(hidden.controls.locate, Some((934, 564)));
        assert_eq!(hidden.controls.top, Some((934, 508)));
        assert_eq!(layout(360., &[(10., 42.), (660., 700.)]).target, None);
        let absent = layout(360., &[]);
        assert_eq!(absent.controls.locate, None);
        assert_eq!(absent.controls.top, hidden.controls.top);
        assert_eq!(layout(349., &[]).controls.top, None);
        let not_scrollable = policy(
            [0., 0., 500., 800.],
            [500., 800.],
            Default::default(),
            500.,
            7.9,
            [(900., 950.)].into_iter(),
        );
        assert_eq!(not_scrollable.controls, Controls::default());
        let detached = policy(
            [0., 0., 500., 800.],
            [1000., 800.],
            HomeChrome {
                bar: Some([600., 500., 100., 50.]),
                ..Default::default()
            },
            0.,
            1000.,
            [(650., 660.)].into_iter(),
        );
        assert_eq!(detached.target, None);
    }
    #[test]
    fn artist_control_reserves_companion_slot_above_visible_player_bar() {
        let host = [4., 44., 1172., 752.];
        let window = [1180., 800.];
        let chrome = HomeChrome { bar: Some([16., 716., 1148., 72.]),
            title: Some([4., 0., 1172., 44.]), motion: false };
        assert_eq!(artist_anchor(host, window, chrome, 10., 397., 900.), None);
        assert_eq!(artist_anchor(host, window, chrome, 10., 398., 900.), Some((1106, 560)));
        assert_eq!(artist_anchor(host, window, HomeChrome { bar: None, ..chrome }, 10., 398., 900.), Some((1106, 640)));
        assert_eq!(artist_anchor(host, window, chrome, 10., 398., 7.), None);
    }
}
