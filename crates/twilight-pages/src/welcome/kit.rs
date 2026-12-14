//! The pieces every chapter is built from: panels and rows, segmented pickers whose thumb
//! glides between options, switches with a knob that stretches as it travels, toggle tiles,
//! picture cards, colour swatches and the buttons along the bottom.
//!
//! Everything here reads its colours from the frame's [`Look`], so a theme picked from inside
//! the setup recolours every control smoothly along with the glass.
use super::{Fade, Look, Pose, Posed, WelcomeView, cards, mix, shadow};
use crate::dialogs::onboarding::Action;
use gpui::{
    AnyElement, Bounds, ClickEvent, Context, Div, ElementId, FontWeight, Hsla, InteractiveElement, IntoElement,
    ParentElement, Pixels, SharedString, Stateful, StatefulInteractiveElement, Styled, Window, canvas, div,
    linear_color_stop, linear_gradient, prelude::FluentBuilder, px,
};
use std::rc::Rc;
use twilight_gpu_fx::backdrop_blur::BackdropBlurCache;

/// A rough width for a label, so pickers can give every option the same width.
pub(super) fn text_w(s: &str, size: f32) -> f32 {
    s.chars()
        .map(|c| match c {
            ' ' => 0.3,
            c if c.is_ascii_uppercase() => 0.66,
            c if c.is_ascii() => 0.56,
            _ => 1.,
        })
        .sum::<f32>()
        * size
}

pub(super) fn icon(name: &str, size: f32, color: Hsla) -> AnyElement {
    twilight_ui::icons::phosphor_glyph_svg(name, twilight_theme::ThemeIconFamily::Outline)
        .map(|svg| twilight_ui::icons::ui_svg_icon(svg, px(size), color))
        .unwrap_or_else(|| div().size(px(size)).flex_shrink_0().into_any_element())
}

/// The accent turned a little around the colour wheel, for gradients that stay in its family.
pub(super) fn turn(c: Hsla, by: f32) -> Hsla {
    Hsla { h: (c.h + by).rem_euclid(1.), ..c }
}

pub(super) fn hex(s: &str) -> Hsla {
    let v = u32::from_str_radix(s.trim_start_matches('#'), 16).unwrap_or(0x888888);
    gpui::rgb(v).into()
}

/// Shadows painted outside a rounded box only, so translucent faces stay clean.
pub(super) fn outset(radius: f32, shadows: Vec<gpui::BoxShadow>) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |b, _, w, _| {
            if !shadows.is_empty() {
                w.paint_css_outset_shadows(b, gpui::Corners::all(px(radius)), &shadows)
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// A gradient ring in the accent's family, faded in by `v`.
fn accent_ring(look: Look, radius: f32, v: f32) -> impl IntoElement {
    let (a, b) = (look.tone.accent, turn(look.tone.accent, 0.07));
    let edge = look.tone.edge;
    canvas(
        |_, _, _| {},
        move |bounds, _, w, _| {
            if v < 0.999 {
                cards::paint_ring(w, bounds, radius, 1., edge.opacity(1. - v).into());
            }
            if v > 0.001 {
                let paint = linear_gradient(120., linear_color_stop(a.opacity(v), 0.), linear_color_stop(b.opacity(v), 1.));
                cards::paint_ring(w, bounds, radius, 1.75, paint);
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

pub(super) fn label(look: Look, text: impl Into<SharedString>) -> AnyElement {
    let k = look.k;
    div()
        .pl(px(4. * k))
        .pb(px(2. * k))
        .text_size(px(13. * k))
        .line_height(px(13. * k * 1.4))
        .font_weight(FontWeight::MEDIUM)
        .text_color(look.tone.soft)
        .child(text.into())
        .into_any_element()
}

/// A quiet aside, marked with a short stroke of the accent.
pub(super) fn note(look: Look, text: impl Into<SharedString>) -> AnyElement {
    let k = look.k;
    div()
        .flex()
        .flex_row()
        .gap(px(10. * k))
        .px(px(4. * k))
        .child(div().w(px(2. * k)).flex_shrink_0().rounded_full().bg(look.tone.accent.opacity(0.55)))
        .child(
            div()
                .flex_1()
                .text_size(px(12.5 * k))
                .line_height(px(12.5 * k * 1.6))
                .text_color(look.tone.soft)
                .child(text.into()),
        )
        .into_any_element()
}

/// A rounded group of rows, separated by hairlines.
pub(super) fn panel(look: Look, rows: Vec<AnyElement>) -> AnyElement {
    let Look { k, tone, .. } = look;
    let radius = 18. * k;
    let mut p = div().relative().w_full().flex().flex_col().rounded(px(radius)).bg(tone.surface).border_1().border_color(tone.edge);
    if tone.night < 0.5 {
        p = p.child(outset(radius, vec![shadow(gpui::black().opacity(0.035 * (1. - tone.night * 2.)), 6. * k, 22. * k)]));
    }
    let count = rows.len();
    for (i, row) in rows.into_iter().enumerate() {
        p = p.child(row);
        if i + 1 < count {
            p = p.child(div().h(px(1.)).mx(px(18. * k)).bg(tone.hair));
        }
    }
    p.into_any_element()
}

/// A title, an optional line of explanation, and a control at the end. Wraps the control
/// underneath when the column gets narrow.
pub(super) fn row(
    look: Look,
    title: impl Into<SharedString>,
    desc: Option<SharedString>,
    control: impl IntoElement,
) -> Div {
    let Look { k, tone, .. } = look;
    div()
        .w_full()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_x(px(16. * k))
        .gap_y(px(10. * k))
        .px(px(18. * k))
        .py(px(14. * k))
        .child(
            div()
                .flex_1()
                .min_w(px(150. * k))
                .flex()
                .flex_col()
                .gap(px(2. * k))
                .child(
                    div()
                        .text_size(px(14. * k))
                        .line_height(px(14. * k * 1.45))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tone.ink)
                        .child(title.into()),
                )
                .when_some(desc, |d, s| {
                    d.child(div().text_size(px(12.5 * k)).line_height(px(12.5 * k * 1.55)).text_color(tone.soft).child(s))
                }),
        )
        .child(div().flex_shrink_0().child(control))
}

/// One option of a segmented picker.
pub(super) struct Seg {
    pub label: &'static str,
    pub action: Action,
    pub enabled: bool,
}

impl Seg {
    pub fn new(label: &'static str, action: Action) -> Self {
        Self { label, action, enabled: true }
    }
    pub fn enabled(mut self, on: bool) -> Self {
        self.enabled = on;
        self
    }
}

/// How many tiles fit across the column, and how wide each one is.
pub(super) fn tile_width(look: Look) -> f32 {
    let cols = if look.width > 560. * look.k { 3. } else { 2. };
    ((look.width - 12. * look.k * (cols - 1.)) / cols).floor()
}

pub(super) fn grid(look: Look, items: Vec<AnyElement>) -> AnyElement {
    div().w_full().flex().flex_row().flex_wrap().gap(px(12. * look.k)).children(items).into_any_element()
}

/// The picture on a choice card: a glyph, or a small painting that knows how selected it is.
pub(super) enum Art {
    Glyph(&'static str),
    Paint(Rc<dyn Fn(&mut Window, Bounds<Pixels>, f32)>),
}

/// How the bottom buttons present themselves.
pub(super) enum Flair {
    Plain { arrow: bool },
    /// The final button: the accent's gradient with a slow, breathing glow.
    Festive,
}

impl WelcomeView {
    pub(super) fn hover_of(&self, key: &str) -> f32 {
        self.hover.get(key).map_or(0., Fade::value)
    }

    pub(super) fn hovering(&self, el: Stateful<Div>, key: SharedString, cx: &mut Context<Self>) -> Stateful<Div> {
        el.on_hover(cx.listener(move |this, on: &bool, _, cx| {
            let secs = if this.reduced { 0.08 } else if *on { 0.18 } else { 0.36 };
            this.hover.entry(key.clone()).or_insert_with(|| Fade::new(0.)).set(if *on { 1. } else { 0. }, secs);
            cx.notify();
        }))
    }

    /// Makes `el` answer clicks while the page is settled, with a hover state under `key`.
    pub(super) fn clicky(
        &self,
        el: Stateful<Div>,
        key: SharedString,
        enabled: bool,
        f: impl Fn(&mut Self, &ClickEvent, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        if !enabled {
            return el;
        }
        let el = el.cursor_pointer().on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
            if this.live() {
                f(this, e, cx)
            }
        }));
        self.hovering(el, key, cx)
    }

    /// A value gliding to `target`, remembered under `key` from frame to frame.
    pub(super) fn glide(&mut self, key: &str, target: f32, secs: f32) -> f32 {
        let secs = if self.reduced { secs.min(0.12) } else { secs };
        let f = self.glide.entry(SharedString::from(key.to_string())).or_insert_with(|| Fade::new(target));
        f.set(target, secs);
        f.value()
    }

    /// Options side by side in a well, with a thumb that glides to the selected one.
    pub(super) fn segmented(
        &mut self,
        look: Look,
        key: &str,
        segs: Vec<Seg>,
        selected: Option<usize>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Look { k, tone, .. } = look;
        let fs = 13. * k;
        let pad = 3. * k;
        let h = 34. * k;
        let n = segs.len().max(1) as f32;
        let room = look.width - 36. * k - pad * 2.;
        let seg_w = (segs.iter().map(|s| text_w(s.label, fs)).fold(0., f32::max) + 30. * k).min(room / n).max(48. * k);
        let gkey = format!("seg-{key}");
        let v = match selected {
            Some(i) => self.glide(&gkey, i as f32, 0.46),
            None => self.glide.get(gkey.as_str()).map_or(0., Fade::value),
        };
        let shown = self.glide(&format!("{gkey}-shown"), if selected.is_some() { 1. } else { 0. }, 0.2);
        let mut thumb = div()
            .absolute()
            .top(px(pad))
            .left(px(pad + v * seg_w))
            .w(px(seg_w))
            .h(px(h - pad * 2.))
            .rounded_full()
            .bg(tone.thumb.opacity(shown));
        if tone.night < 0.5 {
            thumb = thumb.shadow(vec![
                shadow(gpui::black().opacity(0.08 * shown), 1. * k, 3. * k),
                shadow(gpui::black().opacity(0.05 * shown), 3. * k, 10. * k),
            ]);
        }
        let mut well = div().relative().flex().flex_row().p(px(pad)).h(px(h)).rounded_full().bg(tone.well).child(thumb);
        for (i, seg) in segs.into_iter().enumerate() {
            let id = SharedString::from(format!("{gkey}-{i}"));
            let hv = self.hover_of(&id);
            let near = if selected.is_some() { (1. - (v - i as f32).abs()).clamp(0., 1.) } else { 0. };
            let color = mix(mix(tone.soft, tone.ink, hv * 0.7), tone.ink, near);
            let enabled = seg.enabled;
            let el = div()
                .id(ElementId::Name(id.clone()))
                .relative()
                .w(px(seg_w))
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(fs))
                .font_weight(if selected == Some(i) { FontWeight::MEDIUM } else { FontWeight::NORMAL })
                .text_color(color)
                .when(!enabled, |d| d.opacity(0.35))
                .child(seg.label);
            let action = seg.action;
            let on = selected == Some(i);
            well = well.child(self.clicky(el, id, enabled && !on, move |this, _, cx| this.act(action.clone(), cx), cx));
        }
        well.into_any_element()
    }

    /// An on/off switch. The knob stretches a little mid-way, as if pulled across.
    pub(super) fn switch(&mut self, look: Look, key: &str, on: bool) -> AnyElement {
        let Look { k, tone, .. } = look;
        let v = self.glide(&format!("sw-{key}"), if on { 1. } else { 0. }, 0.34);
        let (w, h) = (40. * k, 24. * k);
        let knob = h - 4. * k;
        let stretch = 5. * k * (v * std::f32::consts::PI).sin();
        let kw = knob + stretch;
        let left = 2. * k + (w - 4. * k - kw) * v;
        div()
            .relative()
            .w(px(w))
            .h(px(h))
            .flex_shrink_0()
            .rounded_full()
            .bg(mix(tone.track, tone.accent, v))
            .child(
                div()
                    .absolute()
                    .top(px(2. * k))
                    .left(px(left))
                    .w(px(kw))
                    .h(px(knob))
                    .rounded_full()
                    .bg(gpui::white())
                    .shadow(vec![shadow(gpui::black().opacity(0.2), 1. * k, 3. * k)]),
            )
            .into_any_element()
    }

    /// A whole row that toggles when clicked.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn switch_row(
        &mut self,
        look: Look,
        key: &str,
        title: &'static str,
        desc: &'static str,
        on: bool,
        action: Action,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sw = self.switch(look, key, on);
        let id = SharedString::from(format!("row-{key}"));
        let el = div().id(ElementId::Name(id.clone())).w_full().child(row(look, title, Some(desc.into()), sw));
        self.clicky(el, id, true, move |this, _, cx| this.act(action.clone(), cx), cx).into_any_element()
    }

    /// A card with an icon, a title, a line of explanation and a switch; clicking anywhere
    /// toggles it.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn tile(
        &mut self,
        look: Look,
        key: &str,
        glyph: &'static str,
        title: &'static str,
        desc: &'static str,
        on: bool,
        action: Action,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Look { k, tone, .. } = look;
        let width = tile_width(look);
        let id = SharedString::from(format!("tile-{key}"));
        let hv = self.hover_of(&id);
        let sw = self.switch(look, key, on);
        let v = self.glide.get(format!("sw-{key}").as_str()).map_or(on as u8 as f32, Fade::value);
        let radius = 16. * k;
        let chip = div()
            .size(px(34. * k))
            .flex_shrink_0()
            .rounded(px(11. * k))
            .flex()
            .items_center()
            .justify_center()
            .bg(mix(tone.well, tone.accent.opacity(0.16), v))
            .child(icon(glyph, 18. * k, mix(tone.soft, tone.accent, v)));
        let mut el = div()
            .id(ElementId::Name(id.clone()))
            .relative()
            .w(px(width))
            .flex()
            .flex_col()
            .gap(px(12. * k))
            .p(px(16. * k))
            .rounded(px(radius))
            .bg(mix(tone.surface, tone.surface_hover, hv))
            .child(div().flex().flex_row().items_start().child(chip).child(div().flex_1()).child(sw))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(3. * k))
                    .child(
                        div()
                            .text_size(px(14. * k))
                            .line_height(px(14. * k * 1.4))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(tone.ink)
                            .child(title),
                    )
                    .child(div().text_size(px(12. * k)).line_height(px(12. * k * 1.55)).text_color(tone.soft).child(desc)),
            )
            .child(accent_ring(look, radius, v * 0.55));
        if tone.night < 0.5 {
            el = el.child(outset(radius, vec![shadow(gpui::black().opacity((0.03 + 0.03 * hv) * (1. - tone.night * 2.)), 6. * k, 20. * k)]));
        }
        self.clicky(el, id, true, move |this, _, cx| this.act(action.clone(), cx), cx).into_any_element()
    }

    /// A selectable card with a picture on top, used where one of a few options is chosen.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn choice(
        &mut self,
        look: Look,
        key: &str,
        art: Art,
        title: &'static str,
        desc: &'static str,
        sel: bool,
        enabled: bool,
        width: f32,
        f: impl Fn(&mut Self, &ClickEvent, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Look { k, tone, .. } = look;
        let id = SharedString::from(format!("choice-{key}"));
        let hv = if enabled { self.hover_of(&id) } else { 0. };
        let v = self.glide(&format!("ch-{key}"), if sel { 1. } else { 0. }, 0.5);
        let radius = 18. * k;
        let check_tone = tone;
        let check = div().size(px(18. * k)).flex_shrink_0().child(
            canvas(
                |_, _, _| {},
                move |b, _, w, _| cards::paint_check(w, b, v, check_tone.faint, check_tone.accent, gpui::white()),
            )
            .size_full(),
        );
        let heading = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8. * k))
            .child(
                div()
                    .flex_1()
                    .text_size(px(15. * k))
                    .line_height(px(15. * k * 1.35))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tone.ink)
                    .child(title),
            )
            .child(check);
        let words = div().text_size(px(12.5 * k)).line_height(px(12.5 * k * 1.55)).text_color(tone.soft).child(desc);
        let mut el = div()
            .id(ElementId::Name(id.clone()))
            .relative()
            .w(px(width))
            .flex()
            .flex_col()
            .rounded(px(radius))
            .bg(mix(tone.surface, tone.surface_hover, hv.max(v * 0.6)))
            .when(!enabled, |d| d.opacity(0.42));
        match art {
            Art::Paint(paint) => {
                let pad = 7. * k;
                let art_h = ((width - pad * 2.) * 0.56).round();
                let well = tone.well;
                el = el.p(px(pad)).child(
                    div()
                        .relative()
                        .w_full()
                        .h(px(art_h))
                        .rounded(px(radius - pad))
                        .bg(well)
                        .child(canvas(|_, _, _| {}, move |b, _, w, _| paint(w, b, v)).size_full()),
                );
                el = el.child(div().flex().flex_col().gap(px(5. * k)).px(px(9. * k)).pt(px(12. * k)).pb(px(9. * k)).child(heading).child(words));
            }
            Art::Glyph(glyph) => {
                let chip = div()
                    .size(px(38. * k))
                    .rounded(px(12. * k))
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(mix(tone.well, tone.accent.opacity(0.16), v))
                    .child(icon(glyph, 20. * k, mix(tone.soft, tone.accent, v)));
                el = el.p(px(16. * k)).gap(px(14. * k)).child(chip).child(div().flex().flex_col().gap(px(5. * k)).child(heading).child(words));
            }
        }
        el = el.child(accent_ring(look, radius, v));
        let mut shadows = vec![];
        if tone.night < 0.5 {
            shadows.push(shadow(gpui::black().opacity((0.04 + 0.04 * hv) * (1. - tone.night * 2.)), 8. * k, 26. * k));
        }
        if v > 0.01 {
            shadows.push(shadow(tone.accent.opacity(0.2 * v), 12. * k, 34. * k));
        }
        el = el.child(outset(radius, shadows));
        let el = self.clicky(el, id, enabled && look.live, f, cx);
        // Hovering lifts the card a touch.
        let pose = Pose { dx: 0., lift: -2. * k * hv, scale: 1. + 0.008 * hv, alpha: 1., blur: 0. };
        Posed::new(el, pose, BackdropBlurCache::default()).into_any_element()
    }

    /// A round swatch of an accent colour; picking one drops it into the glass.
    pub(super) fn swatch(
        &mut self,
        look: Look,
        id: &'static str,
        name: &'static str,
        sel: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let k = look.k;
        let key = SharedString::from(format!("accent-{id}"));
        let hv = self.hover_of(&key);
        let v = self.glide(&format!("acc-{id}"), if sel { 1. } else { 0. }, 0.45);
        let color = super::accent_color(id);
        let el = div()
            .id(ElementId::Name(key.clone()))
            .size(px(36. * k))
            .flex_shrink_0()
            .aria_label(name)
            .child(
                canvas(
                    |_, _, _| {},
                    move |b, _, w, _| {
                        let c = b.center();
                        let (x, y) = (c.x.as_f32(), c.y.as_f32());
                        let r = 11.5 * k + 1.2 * k * hv - 2. * k * v;
                        if v > 0.01 {
                            cards::ring(w, x, y, 16. * k, 2. * k, color.opacity(v));
                        }
                        let paint = linear_gradient(
                            135.,
                            linear_color_stop(turn(color, -0.02), 0.),
                            linear_color_stop(turn(color, 0.05), 1.),
                        );
                        cards::disc(w, x, y, r, paint);
                        if v > 0.3 {
                            cards::disc(w, x, y, 3. * k * ((v - 0.3) / 0.7), gpui::white().opacity(0.95));
                        }
                    },
                )
                .size_full(),
            );
        self.clicky(
            el,
            key,
            !sel,
            move |this, e, cx| {
                this.tap = Some((e.position(), std::time::Instant::now()));
                this.act(Action::Live("accent".into(), serde_json::json!(id)), cx);
            },
            cx,
        )
        .into_any_element()
    }

    /// A small chip of a background colour, named underneath.
    pub(super) fn backdrop_chip(
        &mut self,
        look: Look,
        hexv: &'static str,
        name: &'static str,
        sel: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Look { k, tone, .. } = look;
        let key = SharedString::from(format!("bg-{hexv}"));
        let hv = self.hover_of(&key);
        let v = self.glide(&format!("bgc-{hexv}"), if sel { 1. } else { 0. }, 0.45);
        let fill = hex(hexv);
        let dark_fill = fill.l < 0.5;
        let radius = 10. * k;
        let accent = tone.accent;
        let edge = mix(tone.edge, gpui::black().opacity(0.1), 0.5);
        let face = div()
            .relative()
            .w(px(48. * k))
            .h(px(34. * k))
            .child(
                canvas(
                    |_, _, _| {},
                    move |b, _, w, _| {
                        let grow = 1.5 * k * hv;
                        let bb = Bounds::new(
                            gpui::point(b.origin.x - px(grow * 0.5), b.origin.y - px(grow * 0.5)),
                            gpui::size(b.size.width + px(grow), b.size.height + px(grow)),
                        );
                        cards::block(w, bb, radius, fill);
                        cards::paint_ring(w, bb, radius, 1., edge.into());
                        if v > 0.01 {
                            let out = 3.5 * k;
                            let ob = Bounds::new(
                                gpui::point(bb.origin.x - px(out), bb.origin.y - px(out)),
                                gpui::size(bb.size.width + px(out * 2.), bb.size.height + px(out * 2.)),
                            );
                            cards::paint_ring(w, ob, radius + out, 2. * k, accent.opacity(v).into());
                            let c = bb.center();
                            let tick = if dark_fill { gpui::white() } else { gpui::black().opacity(0.7) };
                            cards::disc(w, c.x.as_f32(), c.y.as_f32(), 3. * k * v, tick);
                        }
                    },
                )
                .size_full(),
            );
        let el = div()
            .id(ElementId::Name(key.clone()))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(8. * k))
            .child(face)
            .child(
                div()
                    .text_size(px(11.5 * k))
                    .line_height(px(11.5 * k * 1.3))
                    .text_color(mix(tone.soft, tone.ink, v.max(hv * 0.6)))
                    .child(name),
            );
        self.clicky(
            el,
            key,
            !sel,
            move |this, _, cx| this.act(Action::Live("bg".into(), serde_json::json!(hexv)), cx),
            cx,
        )
        .into_any_element()
    }

    /// The main button at the bottom of a page.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn primary(
        &mut self,
        look: Look,
        id: &'static str,
        text: &'static str,
        enabled: bool,
        flair: Flair,
        f: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Look { k, tone, clock, .. } = look;
        let key = SharedString::from(id);
        let hv = if enabled { self.hover_of(&key) } else { 0. };
        let h = 46. * k;
        let mut el = div()
            .id(ElementId::Name(key.clone()))
            .relative()
            .h(px(h))
            .min_w(px(150. * k))
            .px(px(28. * k))
            .rounded_full()
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .gap(px(8. * k))
            .text_size(px(15. * k))
            .font_weight(FontWeight::SEMIBOLD)
            .active(|s| s.opacity(0.84));
        match flair {
            Flair::Plain { arrow } => {
                el = el.bg(mix(tone.button, tone.button_hover, hv)).text_color(tone.button_ink).child(text);
                if arrow {
                    el = el.child(div().relative().left(px(3. * k * hv)).child(icon("arrow-right", 16. * k, tone.button_ink)));
                }
            }
            Flair::Festive => {
                let a = tone.accent;
                let b = turn(a, 0.08);
                let angle = 105. + 25. * (clock * 0.7).sin();
                let breathe = 0.5 + 0.5 * (clock * 1.7).sin();
                el = el
                    .bg(linear_gradient(
                        angle,
                        linear_color_stop(mix(a, gpui::white(), 0.08 * hv), 0.),
                        linear_color_stop(mix(b, gpui::white(), 0.08 * hv), 1.),
                    ))
                    .text_color(gpui::white())
                    .shadow(vec![
                        shadow(a.opacity(0.28 + 0.12 * breathe + 0.1 * hv), 10. * k, (22. + 10. * breathe) * k),
                        shadow(b.opacity(0.18), 2. * k, 6. * k),
                    ])
                    .child(text)
                    .child(div().relative().left(px(3. * k * hv)).child(icon("arrow-right", 16. * k, gpui::white())));
            }
        }
        if !enabled {
            el = el.opacity(0.32);
        }
        let el = self.clicky(el, key, enabled, move |this, _, cx| f(this, cx), cx);
        let pose = Pose { dx: 0., lift: 0., scale: 1. + 0.025 * hv, alpha: 1., blur: 0. };
        Posed::new(el, pose, BackdropBlurCache::default()).into_any_element()
    }

    /// A quiet pill button beside the main one.
    pub(super) fn ghost(
        &mut self,
        look: Look,
        id: &'static str,
        text: &'static str,
        f: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Look { k, tone, .. } = look;
        let key = SharedString::from(id);
        let hv = self.hover_of(&key);
        let el = div()
            .id(ElementId::Name(key.clone()))
            .h(px(46. * k))
            .px(px(22. * k))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(tone.well.opacity(hv))
            .text_size(px(14.5 * k))
            .font_weight(FontWeight::MEDIUM)
            .text_color(mix(tone.soft, tone.ink, hv))
            .active(|s| s.opacity(0.8))
            .child(text);
        self.clicky(el, key, true, move |this, _, cx| f(this, cx), cx).into_any_element()
    }

    /// A text link.
    pub(super) fn link(
        &mut self,
        look: Look,
        id: &'static str,
        text: &'static str,
        f: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Look { k, tone, .. } = look;
        let key = SharedString::from(id);
        let hv = self.hover_of(&key);
        let el = div()
            .id(ElementId::Name(key.clone()))
            .py(px(6. * k))
            .text_size(px(13. * k))
            .text_color(mix(tone.soft, tone.ink, hv))
            .child(text);
        self.clicky(el, key, true, move |this, _, cx| f(this, cx), cx).into_any_element()
    }

    /// A small rounded action, like "add folder" or "retry".
    pub(super) fn pill(
        &mut self,
        look: Look,
        id: &str,
        glyph: Option<&'static str>,
        text: impl Into<SharedString>,
        enabled: bool,
        f: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Look { k, tone, .. } = look;
        let key = SharedString::from(id.to_string());
        let hv = if enabled { self.hover_of(&key) } else { 0. };
        let ink = mix(tone.ink.opacity(0.85), tone.ink, hv);
        let el = div()
            .id(ElementId::Name(key.clone()))
            .h(px(32. * k))
            .px(px(14. * k))
            .flex_shrink_0()
            .rounded_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6. * k))
            .bg(Hsla { a: (tone.well.a * (1. + 0.9 * hv)).min(1.), ..tone.well })
            .border_1()
            .border_color(tone.hair)
            .text_size(px(13. * k))
            .font_weight(FontWeight::MEDIUM)
            .text_color(ink)
            .active(|s| s.opacity(0.8))
            .when(!enabled, |d| d.opacity(0.4))
            .when_some(glyph, |d, g| d.child(icon(g, 15. * k, ink)))
            .child(text.into());
        self.clicky(el, key, enabled, move |this, _, cx| f(this, cx), cx).into_any_element()
    }
}
