//! The Nova theme editor's page: a colour-field hero with a live proof of the look, an
//! action bar, a category rail whose plate glides between rows, and one card stack per
//! category. Every control draws in the look it edits.

use super::*;
use gpui::prelude::*;
use gpui::{
    AnyElement, Bounds, BoxShadow, ClickEvent, Div, ElementId, FontWeight, Hsla, PathBuilder, Pixels, Render, Rgba,
    Stateful, Window, canvas, div, linear_color_stop, linear_gradient, point, px, size,
};
use std::cell::Cell;
use std::f32::consts::PI;
use twilight_theme::{NovaAccentSource, NovaPuckStyle, NovaSidebarFill, nova_ranges as r};
use twilight_ui::controls::{use_persistent_drag_state, wire_track_drag};
use twilight_ui::icons::prime_icon;
use twilight_ui::{BohrInput, BohrSelect, SelectOption, nova};

mod backdrop;
mod layout;
mod stage;

const RAIL_ROW: f32 = 40.;
const RAIL_GAP: f32 = 4.;

// ---------------------------------------------------------------------------------------------
// Colour
// ---------------------------------------------------------------------------------------------

fn hex(v: u32) -> Hsla {
    gpui::rgb(v).into()
}

fn white() -> Hsla {
    hex(0xffffff)
}

fn mix(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let (a, b) = (a.to_rgb(), b.to_rgb());
    let t = t.clamp(0., 1.);
    let l = |x: f32, y: f32| x + (y - x) * t;
    Rgba { r: l(a.r, b.r), g: l(a.g, b.g), b: l(a.b, b.b), a: l(a.a, b.a) }.into()
}

fn parse(value: &str) -> Option<Hsla> {
    let c = twilight_theme::parse_theme_rgb(value)?;
    Some(Rgba { r: c.r as f32 / 255., g: c.g as f32 / 255., b: c.b as f32 / 255., a: 1. }.into())
}

fn to_hex(c: Hsla) -> String {
    let c = c.to_rgb();
    let b = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    format!("#{:02x}{:02x}{:02x}", b(c.r), b(c.g), b(c.b))
}

fn lum(c: Hsla) -> f32 {
    let c = c.to_rgb();
    let lin = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
}

fn hsl(h: f32, s: f32, l: f32) -> Hsla {
    Hsla { h: h.rem_euclid(1.), s: s.clamp(0., 1.), l: l.clamp(0., 1.), a: 1. }
}

fn expo(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    if t >= 1. { 1. } else { 1. - 2f32.powf(-10. * t) }
}

fn cubic_io(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    if t < 0.5 { 4. * t * t * t } else { 1. - (-2. * t + 2.).powi(3) / 2. }
}

/// The page's colours, read from the theme the look has already recoloured.
#[derive(Clone, Copy)]
struct Pal {
    dark: bool,
    page: Hsla,
    ink: Hsla,
    mute: Hsla,
    soft: Hsla,
    hair: Hsla,
    field: Hsla,
    lift: Hsla,
    accent: Hsla,
    /// The theme's own paper and ink, before the look recoloured them.
    base: [Hsla; 2],
}

fn pal(cx: &App) -> Pal {
    let t = cx.global::<ActiveThemeState>();
    let dark = t.palette.is_dark;
    let page = Hsla { a: 1., ..t.tokens.color("surface.app") };
    let ink = Hsla { a: 1., ..t.palette.fg };
    let accent = nova::fixed_accent(dark).unwrap_or(Hsla { a: 1., ..t.palette.primary });
    let base = [parse(&t.nova_base[0]).unwrap_or(page), parse(&t.nova_base[1]).unwrap_or(ink)];
    Pal {
        dark,
        page,
        ink,
        mute: mix(ink, page, nova::mute(0.42)),
        soft: mix(ink, page, nova::mute(0.2)),
        hair: ink.opacity(nova::hair(if dark { 0.12 } else { 0.1 })),
        field: mix(page, ink, if dark { 0.075 } else { 0.05 }),
        lift: if dark { mix(page, ink, 0.055) } else { mix(page, white(), 0.72) },
        accent,
        base,
    }
}

impl Pal {
    /// The theme's paper or ink for a tone, guessed for the tone that is not showing.
    fn base_for(&self, which: Swatch, dark: bool) -> Hsla {
        match (which, dark == self.dark) {
            (Swatch::Paper, true) => self.base[0],
            (Swatch::Ink, true) => self.base[1],
            (Swatch::Paper, false) => if dark { hex(0x0f0f12) } else { hex(0xf7f7f8) },
            (Swatch::Ink, false) => if dark { hex(0xf2f2f4) } else { hex(0x16161a) },
            (Swatch::Accent, _) => if dark { hex(0x7d9bf0) } else { hex(0x315ac6) },
            (Swatch::Backdrop, _) => if dark { hex(0x17181a) } else { hex(0xf4f4f7) },
        }
    }
}

/// The hero's field: the accent, deep enough for white type.
fn hero_field(p: &Pal) -> Hsla {
    let mut f = p.accent;
    if p.dark {
        f = mix(f, hex(0x0b0b10), 0.36);
    }
    for _ in 0..8 {
        if lum(f) <= 0.17 {
            break;
        }
        f = mix(f, hex(0x0b0b10), 0.16);
    }
    Hsla { s: (f.s * nova::chroma()).clamp(0., 1.), ..f }
}

/// Ready-made colours for the picker.
fn swatches(w: Swatch, dark: bool) -> &'static [u32] {
    match (w, dark) {
        (Swatch::Paper, false) => &[0xffffff, 0xf7f6f2, 0xf4efe4, 0xefe8d8, 0xfbf1e6, 0xf6ece8, 0xf3eff7, 0xeef2f7, 0xebf3f1, 0xf1f4ea, 0xececec, 0xe6e1d3],
        (Swatch::Paper, true) => &[0x000000, 0x0b0b0f, 0x121214, 0x17161a, 0x1a1714, 0x1b1416, 0x16131d, 0x0f141c, 0x0f1815, 0x161a12, 0x1e1e1e, 0x22201c],
        (Swatch::Ink, false) => &[0x000000, 0x111111, 0x1b1b1f, 0x2a2521, 0x3b2a20, 0x402226, 0x2f2342, 0x1d2a44, 0x173530, 0x283520, 0x333333, 0x4a4a4a],
        (Swatch::Ink, true) => &[0xffffff, 0xf5f5f7, 0xece6da, 0xf3e3d3, 0xf5dfe2, 0xe9e0f5, 0xdde6f5, 0xd8efe9, 0xe4eed8, 0xd6d6d6, 0xbfbfbf, 0xfdf6e3],
        (Swatch::Accent, false) => &[0x315ac6, 0x1b72a3, 0x0b8172, 0x2c7a4c, 0x6b8e23, 0xc98a12, 0xe85d04, 0xb8432f, 0xd9467e, 0x7b4fd6, 0x5b6573, 0x111111],
        (Swatch::Accent, true) => &[0x7d9bf0, 0x5fb3e0, 0x3fbfaa, 0x5fbf86, 0xa8c66c, 0xe8b445, 0xff8f4a, 0xe0795f, 0xf07aa8, 0xa98cf0, 0x9aa5b4, 0xf2f2f2],
        (Swatch::Backdrop, false) => &[0xf4f4f7, 0xe9e4d8, 0xdfe6ee, 0xdde9e2, 0xefe0d6, 0xe8dcea, 0xc9d6e3, 0xbfd4c4, 0xe6c7b5, 0x2b3a55, 0x3b3226, 0x1d1d1f],
        (Swatch::Backdrop, true) => &[0x17181a, 0x0b0d12, 0x101826, 0x0f1d1a, 0x1f1512, 0x1c1424, 0x23272e, 0x2a2018, 0x13233a, 0x2d1b2a, 0x1a2a1d, 0x000000],
    }
}

// ---------------------------------------------------------------------------------------------
// Type and small parts
// ---------------------------------------------------------------------------------------------

fn hei(size: f32, weight: FontWeight) -> Div {
    div().font_family(nova::hei()).text_size(px(nova::text(size))).line_height(px(nova::text(size) * nova::leading(1.45))).font_weight(nova::weight(weight))
}

fn num(size: f32) -> Div {
    div().font_family(nova::num()).text_size(px(nova::text(size))).line_height(px(nova::text(size) * 1.4))
}

fn sid(key: impl AsRef<str>) -> ElementId {
    ElementId::Name(SharedString::from(format!("nova-studio-{}", key.as_ref())))
}

fn card(p: &Pal) -> Div {
    div()
        .w_full()
        .flex()
        .flex_col()
        .rounded(nova::rad(22.))
        .bg(p.lift)
        .border_1()
        .border_color(p.hair.opacity(0.7))
        .px(px(6.))
        .py(px(4.))
}

fn divider(p: &Pal) -> Div {
    div().mx(px(16.)).h(px(1.)).bg(p.hair)
}

/// Rows separated by hairlines inside one card.
fn stack(p: &Pal, rows: Vec<AnyElement>) -> Div {
    let n = rows.len();
    let mut c = card(p);
    for (i, row) in rows.into_iter().enumerate() {
        c = c.child(row);
        if i + 1 < n {
            c = c.child(divider(p));
        }
    }
    c
}

fn row(p: &Pal, title: &str, note: &str, control: impl IntoElement) -> Div {
    div()
        .w_full()
        .min_h(px(64.))
        .px(px(16.))
        .py(px(12.))
        .flex()
        .items_center()
        .gap(px(20.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(hei(14., FontWeight::SEMIBOLD).text_color(p.ink).child(title.to_string()))
                .when(!note.is_empty(), |d| d.child(hei(12., FontWeight::NORMAL).text_color(p.mute).child(note.to_string()))),
        )
        .child(div().flex_shrink_0().flex().items_center().justify_end().child(control))
}

fn floating_only(mut glass: LiquidGlassSettings) -> LiquidGlassSettings {
    glass.playbar_enabled = true;
    glass.navigation_enabled = false;
    glass.full_navigation_enabled = false;
    glass.titlebar_enabled = false;
    glass.settings_navigation_enabled = false;
    glass.home_cards.enabled = false;
    glass.coverage = twilight_theme::LiquidGlassCoverage::Functional;
    glass
}

fn group_label(p: &Pal, text: &str) -> Div {
    hei(12.5, FontWeight::SEMIBOLD).text_color(p.mute).mt(px(6.)).px(px(4.)).child(text.to_string())
}

fn pill(key: &str, p: &Pal, enabled: bool) -> Stateful<Div> {
    let over = mix(p.field, p.ink, 0.07);
    div()
        .id(sid(key))
        .h(px(34.))
        .px(px(14.))
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(8.))
        .rounded(nova::rad(17.))
        .bg(p.field)
        .font_family(nova::hei())
        .text_size(px(nova::text(13.)))
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.ink)
        .when(enabled, |d| d.cursor_pointer().hover(move |s| s.bg(over)))
        .when(!enabled, |d| d.opacity(0.4))
}

/// A curved arrow for undo, mirrored for redo.
fn turn_mark(color: Hsla, redo: bool) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let s = b.size.width.as_f32();
            let (ox, oy) = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let (cx, cy, rr) = (ox + s * 0.5, oy + s * 0.56, s * 0.3);
            let flip = |x: f32| if redo { 2. * cx - x } else { x };
            let n = 18;
            let pts: Vec<_> = (0..=n)
                .map(|i| {
                    let a = 0.2 * PI - (1.2 * PI) * i as f32 / n as f32;
                    point(px(flip(cx + rr * a.cos())), px(cy + rr * a.sin()))
                })
                .collect();
            let mut pb = PathBuilder::stroke(px(1.6));
            pb.add_polygon(&pts, false);
            if let Ok(path) = pb.build() {
                w.paint_path(path, color);
            }
            let (tx, ty) = (cx - rr, cy + s * 0.04);
            let head = [
                point(px(flip(tx)), px(ty + s * 0.2)),
                point(px(flip(tx - s * 0.17)), px(ty - s * 0.04)),
                point(px(flip(tx + s * 0.17)), px(ty - s * 0.04)),
            ];
            let mut pb = PathBuilder::fill();
            pb.add_polygon(&head, true);
            if let Ok(path) = pb.build() {
                w.paint_path(path, color);
            }
        },
    )
    .size(px(16.))
    .flex_shrink_0()
}

fn disc_quad(w: &mut Window, x: f32, y: f32, r: f32, color: Hsla) {
    if r <= 0.15 || color.a <= 0.003 {
        return;
    }
    let b = Bounds::new(point(px(x - r), px(y - r)), size(px(r * 2.), px(r * 2.)));
    w.paint_quad(gpui::quad(b, px(r), color, px(0.), gpui::transparent_black(), gpui::BorderStyle::Solid));
}

/// A halftone patch in `b`: a grid of dots whose size follows `amount(u, v)` in `0..=1`.
fn halftone(w: &mut Window, b: Bounds<Pixels>, pitch: f32, max_r: f32, color: Hsla, amount: impl Fn(f32, f32) -> f32) {
    let (bx, by) = (b.origin.x.as_f32(), b.origin.y.as_f32());
    let (bw, bh) = (b.size.width.as_f32(), b.size.height.as_f32());
    let pitch = pitch.max(2.5);
    let (cols, rows) = ((bw / pitch).ceil() as i32 + 1, (bh / pitch).ceil() as i32 + 1);
    if cols * rows > 9000 {
        return;
    }
    for j in 0..rows {
        for i in 0..cols {
            let x = bx + i as f32 * pitch + if j % 2 == 1 { pitch / 2. } else { 0. };
            let y = by + j as f32 * pitch;
            if x > bx + bw + pitch || y > by + bh + pitch {
                continue;
            }
            let a = amount((x - bx) / bw.max(1.), (y - by) / bh.max(1.)).clamp(0., 1.);
            disc_quad(w, x, y, max_r * a, color);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The page
// ---------------------------------------------------------------------------------------------

/// Requests another frame while anything in this pass is still moving.
type Want = Rc<Cell<bool>>;

#[derive(gpui::IntoElement)]
struct StudioPage {
    studio: Entity<NovaStudio>,
    bar_clearance: f32,
}

impl gpui::View for StudioPage {
    fn entity_id(&self) -> Option<gpui::EntityId> {
        Some(self.studio.entity_id())
    }

    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        self.studio.update(cx, |studio, cx| studio.page(self.bar_clearance, window, cx).into_any_element())
    }
}

impl Render for NovaStudio {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.page(0., window, cx)
    }
}

impl NovaStudio {
    pub fn in_shell(studio: Entity<Self>, bar_clearance: f32) -> impl IntoElement {
        StudioPage { studio, bar_clearance }
    }

    fn page(&mut self, bar_clearance: f32, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = pal(cx);
        let want: Want = Rc::default();
        let compact = window.viewport_size().width.as_f32() < 1120.;
        self.schedule_notice(cx);

        let hero = self.hero(&p, compact, &want, cx);
        let actions = self.actions(&p, cx);
        let rail = self.rail(&p, compact, &want, cx);
        let content = self.content(&p, compact, &want, window, cx);
        let wallpaper = ActiveThemeState::nova_wallpaper(window, cx).is_some();
        let panel = |el: AnyElement, pad: f32| {
            if !wallpaper { return el; }
            div().w_full().p(px(pad)).rounded(nova::rad(24.))
                .bg(p.page.opacity(if p.dark { 0.86 } else { 0.9 }))
                .child(el).into_any_element()
        };
        let actions = panel(actions, 8.);
        let rail = panel(rail, 8.);
        let content = panel(content, 16.);
        let body = if compact {
            div().w_full().flex().flex_col().gap(px(16.)).child(rail).child(content)
        } else {
            div()
                .w_full()
                .flex()
                .items_start()
                .gap(px(26.))
                .child(div().w(px(204.)).flex_shrink_0().child(rail))
                .child(div().flex_1().min_w_0().child(content))
        };
        if want.get() {
            window.request_animation_frame();
        }
        div()
            .id("nova-studio")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .bg(nova::page_paper(p.page, window, cx))
            .font_family(nova::hei())
            .text_color(p.ink)
            .child(
                div()
                    .w_full()
                    .max_w(px(1180.))
                    .mx_auto()
                    .px(px(if compact { 20. } else { 30. }))
                    .pt(px(18.))
                    // Let the cards scroll behind the floating bar, but clear it at the end.
                    .pb(px(48. + bar_clearance))
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(hero)
                    .child(actions)
                    .child(body),
            )
    }
}

impl NovaStudio {
    fn schedule_notice(&mut self, cx: &mut Context<Self>) {
        if let Some(n) = self.notice.as_mut() {
            if n.at.elapsed().as_secs_f32() > 5. {
                self.notice = None;
            } else if !n.scheduled {
                n.scheduled = true;
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(std::time::Duration::from_millis(5100)).await;
                    let _ = this.update(cx, |_, cx| cx.notify());
                })
                .detach();
            }
        }
    }

    /// Seconds-based entrance since `at`, sped up by the look's pace; `1` when entrances are off.
    fn enter(at: Instant, delay: f32, dur: f32, want: &Want) -> f32 {
        if !nova::entrance() {
            return 1.;
        }
        let t = at.elapsed().as_secs_f32() * nova::pace();
        let k = expo((t - delay) / dur);
        if k < 1. {
            want.set(true);
        }
        k
    }

    // -----------------------------------------------------------------------------------------
    // Hero
    // -----------------------------------------------------------------------------------------

    fn hero(&self, p: &Pal, compact: bool, want: &Want, _cx: &mut Context<Self>) -> AnyElement {
        let field = hero_field(p);
        let spark = hsl(field.h + 0.46, 0.85, 0.8);
        let wh = white();
        let at = self.opened_at;
        let k = |delay: f32, dur: f32| Self::enter(at, delay, dur, want);
        let lift = |el: Div, kk: f32, d: f32| div().relative().top(px(d * (1. - kk))).opacity(kk).child(el);
        let name = self.matching().map(|m| m.1).unwrap_or_else(|| "自定义".into());
        let height = if compact { 210. } else { 246. };

        let kicker = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(px(nova::text(13.)))
            .font_weight(FontWeight::MEDIUM)
            .text_color(wh.opacity(0.8))
            .child(div().size(px(9.)).rounded_full().border_2().border_color(spark))
            .child(div().font_weight(FontWeight::SEMIBOLD).text_color(wh.opacity(0.94)).child("外观"))
            .child("·")
            .child("Nova");
        let title = hei(if compact { 32. } else { 40. }, FontWeight::BOLD).text_color(wh).whitespace_nowrap().child("自定义主题");
        let note = hei(14., FontWeight::NORMAL)
            .text_color(wh.opacity(0.82))
            .child("纸色、墨色、网点、字体、圆角和动效，改动会立刻作用到整个 Nova 界面。");
        let chip = |dot: Hsla, text: String| {
            div()
                .h(px(28.))
                .px(px(12.))
                .flex()
                .items_center()
                .gap(px(7.))
                .rounded(nova::rad(14.))
                .bg(wh.opacity(0.15))
                .text_size(px(nova::text(12.5)))
                .font_weight(FontWeight::MEDIUM)
                .text_color(wh.opacity(0.95))
                .child(div().size(px(6.)).rounded_full().bg(dot))
                .child(text)
        };
        let chips = div()
            .flex()
            .gap(px(8.))
            .child(chip(spark, format!("当前外观：{name}")))
            .when(!compact, |d| d.child(chip(wh.opacity(0.7), "即时生效 · 自动保存".into())));
        let words = div()
            .relative()
            .h_full()
            .flex()
            .flex_col()
            .justify_between()
            .px(px(30.))
            .py(px(if compact { 24. } else { 30. }))
            .max_w(gpui::relative(if compact { 0.9 } else { 0.56 }))
            .child(lift(kicker, k(0.04, 0.7), 14.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(lift(title, k(0.1, 0.8), 18.))
                    .child(lift(note, k(0.17, 0.8), 14.))
                    .child(div().mt(px(10.)).child(lift(chips, k(0.26, 0.7), 10.))),
            );

        // The big halftone disc printed on the field.
        let grow = k(0.05, 1.3);
        let dots = nova::halftone();
        let (pitch, dot) = (nova::pitch(11.), nova::dot(4.3));
        let disc = canvas(
            |_, _, _| (),
            move |b, _, w, _| {
                let (bx, by) = (b.origin.x.as_f32(), b.origin.y.as_f32());
                let (bw, bh) = (b.size.width.as_f32(), b.size.height.as_f32());
                let (cx, cy) = (bx + bw - if compact { 70. } else { 150. }, by + bh * 0.42);
                let rr = bh * if compact { 0.62 } else { 0.78 };
                if dots {
                    let area = Bounds::new(point(px(cx - rr), px(cy - rr)), size(px(rr * 2.), px(rr * 2.)));
                    halftone(w, area, pitch, dot, spark.opacity(0.55), |u, v| {
                        let d = ((u - 0.5).powi(2) + (v - 0.5).powi(2)).sqrt() * 2.;
                        let edge = (grow * 1.15 - d).clamp(0., 1.);
                        (1. - d).max(0.).powf(0.6) * edge.min(1.)
                    });
                } else {
                    disc_quad(w, cx, cy, rr * 0.82 * grow, spark.opacity(0.22));
                }
            },
        )
        .absolute()
        .inset_0();

        let proof = (!compact).then(|| lift(self.proof(p), k(0.2, 0.9), 16.));
        div()
            .id("nova-studio-hero")
            .relative()
            .w_full()
            .h(px(height))
            .rounded(nova::rad(30.))
            .overflow_hidden()
            .bg(field)
            .child(disc)
            .child(words)
            .when_some(proof, |d, proof| d.child(div().absolute().right(px(36.)).top(px(42.)).child(proof)))
            .into_any_element()
    }

    /// A small "now playing" card in the live look.
    fn proof(&self, p: &Pal) -> Div {
        let cover_ink = mix(p.accent, white(), 0.58);
        let dots = nova::halftone();
        let (pitch, dot) = (nova::pitch(6.5), nova::dot(2.4));
        let accent = Hsla { s: (p.accent.s * nova::chroma()).clamp(0., 1.), ..p.accent };
        let cover = div()
            .relative()
            .size(px(104.))
            .flex_shrink_0()
            .rounded(nova::rad(16.))
            .overflow_hidden()
            .bg(if dots { accent.into() } else { linear_gradient(150., linear_color_stop(accent, 0.), linear_color_stop(cover_ink, 1.)) })
            .when(dots, |d| {
                d.child(
                    canvas(
                        |_, _, _| (),
                        move |b, _, w, _| {
                            halftone(w, b, pitch, dot, cover_ink, |u, v| (1.15 - (u * 0.6 + v * 0.8)).clamp(0., 1.));
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
            })
            .child(div().absolute().left(px(12.)).bottom(px(8.)).child(hei(30., FontWeight::BOLD).text_color(white().opacity(0.92)).child("夜")));
        let puck = self.puck_sample(p, 118., 28., "正在播放");
        let info = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(hei(11., FontWeight::MEDIUM).text_color(p.mute).child("正在播放"))
            .child(hei(18., FontWeight::BOLD).text_color(p.ink).truncate().child("永夜的回声"))
            .child(num(12.).text_color(p.mute).truncate().child("Twilight Echo · 03:47"))
            .child(
                div()
                    .mt(px(6.))
                    .h(px(3.))
                    .w_full()
                    .rounded_full()
                    .bg(p.hair)
                    .child(div().h_full().w(gpui::relative(0.62)).rounded_full().bg(accent)),
            )
            .child(div().mt(px(8.)).child(puck));
        div()
            .w(px(330.))
            .p(px(14.))
            .flex()
            .gap(px(14.))
            .items_center()
            .rounded(nova::rad(24.))
            .bg(p.page)
            .shadow(vec![BoxShadow {
                color: hex(0x000000).opacity(0.22),
                offset: point(px(0.), px(14.)),
                blur_radius: px(32.),
                spread_radius: px(-10.),
                inset: false,
            }])
            .child(cover)
            .child(info)
    }

    /// The sidebar's selection marker in a given puck style.
    fn puck_sample(&self, p: &Pal, w: f32, h: f32, label: &str) -> Div {
        puck_in(self.look.puck, self.look.radius, self.look.halftone, p.ink, p.page, p.accent, w, h, label)
    }

    // -----------------------------------------------------------------------------------------
    // Actions
    // -----------------------------------------------------------------------------------------

    fn actions(&self, p: &Pal, cx: &mut Context<Self>) -> AnyElement {
        let (undo, redo, dirty) = (self.can_undo(), self.can_redo(), !self.look.is_default());
        let sep = div().w(px(1.)).h(px(20.)).mx(px(4.)).bg(p.hair);
        let bar = div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(
                pill("undo", p, undo)
                    .child(turn_mark(p.ink, false))
                    .child("撤销")
                    .when(undo, |d| d.on_click(cx.listener(|s, _: &ClickEvent, _, cx| s.undo(cx)))),
            )
            .child(
                pill("redo", p, redo)
                    .child(turn_mark(p.ink, true))
                    .child("重做")
                    .when(redo, |d| d.on_click(cx.listener(|s, _: &ClickEvent, _, cx| s.redo(cx)))),
            )
            .child(
                pill("reset", p, dirty)
                    .child(prime_icon("replay", px(13.), p.ink))
                    .child("恢复默认")
                    .when(dirty, |d| d.on_click(cx.listener(|s, _: &ClickEvent, _, cx| s.reset(cx)))),
            )
            .child(sep)
            .child(
                pill("export", p, true)
                    .child(prime_icon("copy", px(13.), p.ink))
                    .child("复制主题代码")
                    .on_click(cx.listener(|s, _: &ClickEvent, _, cx| s.export(cx))),
            )
            .child(
                pill("import", p, true)
                    .child(prime_icon("clipboard", px(13.), p.ink))
                    .child("从剪贴板导入")
                    .on_click(cx.listener(|s, _: &ClickEvent, _, cx| s.import(cx))),
            )
            .child(div().flex_1())
            .child(
                pill("install-package", p, true)
                    .bg(p.accent.opacity(0.14))
                    .child(prime_icon("upload", px(14.), p.ink))
                    .child("安装主题包")
                    .on_click(cx.listener(|s, _: &ClickEvent, _, cx| s.open_classic(true, cx))),
            )
            .child(
                div()
                    .id(sid("classic"))
                    .h(px(34.))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .rounded(nova::rad(17.))
                    .cursor_pointer()
                    .text_size(px(nova::text(13.)))
                    .text_color(p.mute)
                    .hover({
                        let ink = p.ink;
                        move |s| s.text_color(ink)
                    })
                    .child("经典版主题工坊")
                    .child(prime_icon("arrow-right", px(12.), p.mute))
                    .on_click(cx.listener(|s, _: &ClickEvent, _, cx| s.open_classic(false, cx))),
            );
        let notice = self.notice.as_ref().filter(|n| n.at.elapsed().as_secs_f32() <= 5.).map(|n| {
            let color = if n.error { hex(0xd04437) } else { p.accent };
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(4.))
                .child(div().size(px(6.)).rounded_full().bg(color))
                .child(hei(12.5, FontWeight::MEDIUM).text_color(if n.error { color } else { p.soft }).child(n.text.clone()))
        });
        div().w_full().flex().flex_col().gap(px(8.)).child(bar).when_some(notice, |d, n| d.child(n)).into_any_element()
    }

    // -----------------------------------------------------------------------------------------
    // Rail
    // -----------------------------------------------------------------------------------------

    fn rail(&mut self, p: &Pal, compact: bool, want: &Want, cx: &mut Context<Self>) -> AnyElement {
        let index = Section::ALL.iter().position(|s| *s == self.section).unwrap_or(0);
        if compact {
            let mut strip = div().id("nova-studio-rail").w_full().flex().gap(px(6.)).overflow_x_scroll().pb(px(2.));
            for s in Section::ALL {
                let on = s == self.section;
                strip = strip.child(
                    div()
                        .id(sid(format!("chip-{}", s.key())))
                        .h(px(34.))
                        .px(px(14.))
                        .flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap(px(6.))
                        .rounded(nova::rad(17.))
                        .cursor_pointer()
                        .bg(if on { p.ink } else { p.field })
                        .text_size(px(nova::text(13.)))
                        .font_weight(if on { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                        .text_color(if on { p.page } else { p.soft })
                        .child(s.label())
                        .when(self.section_changed(s), |d| d.child(div().size(px(5.)).rounded_full().bg(if on { p.page } else { p.accent })))
                        .on_click(cx.listener(move |st, _: &ClickEvent, _, cx| st.select(s, cx))),
                );
            }
            return strip.into_any_element();
        }
        let pitch = RAIL_ROW + RAIL_GAP;
        let target = index as f32 * pitch;
        let t = if nova::entrance() || nova::pace() > 0. { self.section_at.elapsed().as_secs_f32() * nova::pace() / 0.45 } else { 1. };
        let y = self.rail_from + (target - self.rail_from) * cubic_io(t);
        if t < 1. {
            want.set(true);
        }
        self.rail_shown = y;
        let at = y / pitch;
        let plate = if p.dark { white().opacity(0.075) } else { white() };
        let shadow = if p.dark {
            vec![]
        } else {
            vec![BoxShadow {
                color: hex(0x1a1f3d).opacity(0.08),
                offset: point(px(0.), px(6.)),
                blur_radius: px(18.),
                spread_radius: px(-4.),
                inset: false,
            }]
        };
        let mut rail = div().relative().w_full().flex().flex_col().gap(px(RAIL_GAP)).child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(px(y))
                .h(px(RAIL_ROW))
                .rounded(nova::rad(20.))
                .bg(plate)
                .shadow(shadow),
        );
        for (i, s) in Section::ALL.into_iter().enumerate() {
            let lit = cubic_io((1. - (at - i as f32).abs()).clamp(0., 1.));
            let icon = match s {
                Section::Looks => "sparkles",
                Section::Colour => "palette",
                Section::Backdrop => "image",
                Section::Layout => "table",
                Section::Type => "language",
                Section::Print => "th-large",
                Section::Shape => "stop",
                Section::Sidebar => "objects-column",
                Section::Stage => "microphone",
                Section::Bar => "sliders-h",
                Section::LiquidGlass => "objects-column",
                Section::Motion => "bolt",
            };
            let disc_bg = mix(p.field, p.ink, lit);
            let glyph = mix(p.soft, p.page, lit);
            rail = rail.child(
                div()
                    .id(sid(format!("nav-{}", s.key())))
                    .w_full()
                    .h(px(RAIL_ROW))
                    .flex_shrink_0()
                    .pl(px(6.))
                    .pr(px(14.))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .rounded(nova::rad(20.))
                    .cursor_pointer()
                    .hover({
                        let h = p.ink.opacity(if p.dark { 0.05 } else { 0.035 });
                        move |st| st.bg(h)
                    })
                    .on_click(cx.listener(move |st, _: &ClickEvent, _, cx| st.select(s, cx)))
                    .child(
                        div()
                            .size(px(28.))
                            .flex_shrink_0()
                            .rounded(nova::rad(14.))
                            .bg(disc_bg)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(prime_icon(icon, px(13.), glyph)),
                    )
                    .child(
                        hei(14., if i == index { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(mix(p.mute, p.ink, lit.max(0.25)))
                            .child(s.label()),
                    )
                    .when(self.section_changed(s), |d| d.child(div().size(px(6.)).rounded_full().bg(p.accent))),
            );
        }
        rail.into_any_element()
    }

    // -----------------------------------------------------------------------------------------
    // Content
    // -----------------------------------------------------------------------------------------

    fn content(&mut self, p: &Pal, compact: bool, want: &Want, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let s = self.section;
        let k = Self::enter(self.section_at, 0., 0.55, want);
        let changed = self.section_changed(s);
        let head = div()
            .w_full()
            .flex()
            .items_end()
            .gap(px(16.))
            .px(px(4.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(hei(22., FontWeight::BOLD).text_color(p.ink).child(s.label()))
                    .child(hei(13., FontWeight::NORMAL).text_color(p.mute).child(s.note())),
            )
            .when(changed, |d| {
                d.child(
                    pill(&format!("reset-{}", s.key()), p, true)
                        .h(px(30.))
                        .child(prime_icon("replay", px(12.), p.ink))
                        .child("恢复本组默认")
                        .on_click(cx.listener(move |st, _: &ClickEvent, _, cx| st.reset_section(s, cx))),
                )
            });
        let body = match s {
            Section::Looks => self.looks(p, compact, window, cx),
            Section::Colour => self.colour(p, compact, window, cx),
            Section::Backdrop => self.backdrop(p, compact, window, cx),
            Section::Layout => self.layout(p, compact, window, cx),
            Section::Print => self.print(p, compact, window, cx),
            Section::Type => self.typeface(p, compact, window, cx),
            Section::Shape => self.shape(p, compact, window, cx),
            Section::Sidebar => self.sidebar(p, cx),
            Section::Stage => self.stage_section(p, compact, window, cx),
            Section::Motion => self.motion(p, compact, window, cx),
            Section::Bar => self.player_bar(p),
            Section::LiquidGlass => self.liquid_glass(p, compact, window, cx),
        };
        div()
            .relative()
            .top(px(14. * (1. - k)))
            .opacity(k.max(0.001))
            .w_full()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(head)
            .child(body)
            .into_any_element()
    }

    // -----------------------------------------------------------------------------------------
    // Controls
    // -----------------------------------------------------------------------------------------

    /// A draggable rule. `paint` is `None` for the plain ink rule, or the gradient stops of a
    /// colour channel. `on` receives the pointer position as `0..=1` and whether it let go.
    #[allow(clippy::too_many_arguments)]
    fn track(
        &self,
        key: &str,
        p: &Pal,
        ratio: f32,
        stock: Option<f32>,
        paint: Option<(Vec<Hsla>, Hsla)>,
        width: f32,
        disabled: bool,
        on: Rc<dyn Fn(&mut NovaStudio, f32, bool, &mut Context<NovaStudio>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = sid(format!("track-{key}"));
        let (bounds, dragging) = use_persistent_drag_state(&id, window, cx);
        let ratio = ratio.clamp(0., 1.);
        let mut el = div().id(id).relative().w(px(width)).h(px(28.)).flex_shrink_0();
        match paint {
            None => {
                el = el
                    .child(div().absolute().left_0().right_0().top(px(12.5)).h(px(3.)).rounded_full().bg(p.field.opacity(1.)).bg(mix(p.field, p.ink, 0.08)))
                    .child(div().absolute().left_0().top(px(12.5)).h(px(3.)).w(gpui::relative(ratio)).rounded_full().bg(p.ink))
                    .when_some(stock, |d, s| {
                        d.child(div().absolute().top(px(8.)).left(gpui::relative(s.clamp(0., 1.))).ml(px(-1.)).w(px(2.)).h(px(12.)).rounded_full().bg(p.mute.opacity(0.55)))
                    })
                    .child(
                        div()
                            .absolute()
                            .top(px(5.))
                            .left(gpui::relative(ratio))
                            .ml(px(-9.))
                            .size(px(18.))
                            .rounded(nova::rad(9.))
                            .bg(p.page)
                            .border_2()
                            .border_color(p.ink),
                    );
            }
            Some((stops, thumb)) => {
                let n = stops.len().max(2) - 1;
                let mut bar = div().absolute().left_0().right_0().top(px(8.)).h(px(12.)).flex().rounded(nova::rad(6.)).overflow_hidden();
                for i in 0..n {
                    let (a, b) = (stops[i], stops[(i + 1).min(stops.len() - 1)]);
                    bar = bar.child(div().flex_1().h_full().bg(linear_gradient(90., linear_color_stop(a, 0.), linear_color_stop(b, 1.))));
                }
                el = el.child(bar).child(
                    div()
                        .absolute()
                        .top(px(4.))
                        .left(gpui::relative(ratio))
                        .ml(px(-10.))
                        .size(px(20.))
                        .rounded(nova::rad(10.))
                        .bg(thumb)
                        .border_3()
                        .border_color(white())
                        .shadow(vec![BoxShadow {
                            color: hex(0x000000).opacity(0.25),
                            offset: point(px(0.), px(1.)),
                            blur_radius: px(4.),
                            spread_radius: px(0.),
                            inset: false,
                        }]),
                );
            }
        }
        if disabled {
            return el.opacity(0.35).into_any_element();
        }
        let weak = cx.entity().downgrade();
        wire_track_drag(
            el.cursor_pointer(),
            bounds,
            dragging,
            Rc::new(move |b: &Bounds<Pixels>, pos: gpui::Point<Pixels>, committed: bool, _: &mut Window, cx: &mut App| {
                let w = b.size.width.as_f32();
                if w <= 0. {
                    return;
                }
                let t = ((pos.x - b.origin.x).as_f32() / w).clamp(0., 1.);
                let on = on.clone();
                let _ = weak.update(cx, |s, cx| on(s, t, committed, cx));
            }),
        )
        .into_any_element()
    }

    /// A rule for one numeric knob of the look, with its value and a way back to the stock value.
    #[allow(clippy::too_many_arguments)]
    fn slider(
        &self,
        key: &str,
        p: &Pal,
        value: f32,
        range: (f32, f32),
        stock: f32,
        fmt: fn(f32) -> String,
        disabled: bool,
        set: fn(&mut NovaLook, f32),
        compact: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let set: Rc<dyn Fn(&mut Snap, f32)> = Rc::new(move |s: &mut Snap, v: f32| set(&mut s.look, v));
        self.knob(key, p, value, range, stock, 0.01, fmt, disabled, set, compact, window, cx)
    }

    /// A rule for any numeric value the editor owns, snapped to `step`.
    #[allow(clippy::too_many_arguments)]
    fn knob(
        &self,
        key: &str,
        p: &Pal,
        value: f32,
        range: (f32, f32),
        stock: f32,
        step: f32,
        fmt: impl Fn(f32) -> String,
        disabled: bool,
        set: Rc<dyn Fn(&mut Snap, f32)>,
        compact: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (lo, hi) = range;
        let span = (hi - lo).max(1e-4);
        let step = step.max(1e-4);
        let reset = set.clone();
        let on: Rc<dyn Fn(&mut NovaStudio, f32, bool, &mut Context<NovaStudio>)> = Rc::new(move |s: &mut NovaStudio, t: f32, committed: bool, cx: &mut Context<NovaStudio>| {
            let mut v = lo + span * t;
            if (v - stock).abs() < span * 0.025 {
                v = stock;
            }
            let v = ((v / step).round() * step).clamp(lo, hi);
            s.edit_all(committed, |x| set(x, v), cx);
        });
        let track = self.track(key, p, (value - lo) / span, Some((stock - lo) / span), None, if compact { 180. } else { 240. }, disabled, on, window, cx);
        let off_stock = (value - stock).abs() > 1e-3;
        div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(track)
            .child(num(12.5).w(px(46.)).flex().justify_end().text_color(p.soft).child(fmt(value)))
            .child(
                div()
                    .id(sid(format!("stock-{key}")))
                    .size(px(22.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(nova::rad(11.))
                    .when(off_stock && !disabled, |d| {
                        let over = p.field;
                        d.cursor_pointer()
                            .hover(move |st| st.bg(over))
                            .child(prime_icon("replay", px(11.), p.mute))
                            .on_click(cx.listener(move |s, _: &ClickEvent, _, cx| s.edit_all(true, |x| reset(x, stock), cx)))
                    }),
            )
            .into_any_element()
    }

    fn switch(&self, key: &str, p: &Pal, on: bool, set: fn(&mut NovaLook, bool), cx: &mut Context<Self>) -> AnyElement {
        self.toggle(key, p, on, Rc::new(move |s: &mut Snap, v: bool| set(&mut s.look, v)), cx)
    }

    /// A switch for any flag the editor owns.
    fn toggle(&self, key: &str, p: &Pal, on: bool, set: Rc<dyn Fn(&mut Snap, bool)>, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id(sid(format!("switch-{key}")))
            .relative()
            .w(px(42.))
            .h(px(24.))
            .flex_shrink_0()
            .rounded(nova::rad(12.))
            .cursor_pointer()
            .bg(if on { p.ink } else { p.field })
            .border_1()
            .border_color(if on { p.ink } else { mix(p.field, p.ink, 0.14) })
            .child(
                div()
                    .absolute()
                    .top(px(3.))
                    .left(px(if on { 21. } else { 3. }))
                    .size(px(16.))
                    .rounded(nova::rad(8.))
                    .bg(if on { p.page } else { p.ink.opacity(0.5) }),
            )
            .on_click(cx.listener(move |s, _: &ClickEvent, _, cx| s.edit_all(true, |x| set(x, !on), cx)))
            .into_any_element()
    }

    fn segmented<T: Copy + PartialEq + 'static>(
        &self,
        key: &str,
        p: &Pal,
        current: T,
        options: &[(T, &'static str)],
        on: Rc<dyn Fn(&mut NovaStudio, T, &mut Context<NovaStudio>)>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut seg = div().flex().items_center().gap(px(2.)).p(px(3.)).rounded(nova::rad(18.)).bg(p.field);
        for (i, (value, label)) in options.iter().copied().enumerate() {
            let selected = value == current;
            let on = on.clone();
            let over = p.hair;
            seg = seg.child(
                div()
                    .id(sid(format!("seg-{key}-{i}")))
                    .h(px(30.))
                    .px(px(14.))
                    .flex()
                    .items_center()
                    .rounded(nova::rad(15.))
                    .text_size(px(nova::text(13.)))
                    .font_weight(if selected { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                    .text_color(if selected { p.page } else { p.soft })
                    .when(selected, |d| d.bg(p.ink))
                    .when(!selected, |d| d.cursor_pointer().hover(move |s| s.bg(over)))
                    .child(label)
                    .on_click(cx.listener(move |s, _: &ClickEvent, _, cx| on(s, value, cx))),
            );
        }
        seg.into_any_element()
    }

    // -----------------------------------------------------------------------------------------
    // 外观预设
    // -----------------------------------------------------------------------------------------

    fn looks(&mut self, p: &Pal, _compact: bool, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let current = self.matching().map(|m| m.0);
        let mut built = div().w_full().flex().flex_wrap().gap(px(14.));
        for preset in built_in_nova_looks() {
            let active = current.as_deref() == Some(preset.id.as_str());
            built = built.child(self.preset_card(p, &preset, active, false, cx));
        }
        let mut mine = div().w_full().flex().flex_wrap().gap(px(14.));
        for preset in self.mine.clone() {
            let active = current.as_deref() == Some(preset.id.as_str());
            mine = mine.child(self.preset_card(p, &preset, active, true, cx));
        }
        let over = mix(p.field, p.ink, 0.05);
        mine = mine.child(
            div()
                .id(sid("save-new"))
                .w(px(188.))
                .h(px(148.))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.))
                .rounded(nova::rad(18.))
                .border_1()
                .border_color(mix(p.field, p.ink, 0.16))
                .bg(p.field)
                .cursor_pointer()
                .hover(move |s| s.bg(over))
                .child(
                    div()
                        .size(px(36.))
                        .rounded(nova::rad(18.))
                        .bg(p.ink)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(prime_icon("plus", px(14.), p.page)),
                )
                .child(hei(13., FontWeight::SEMIBOLD).text_color(p.ink).child("存为我的外观"))
                .child(hei(11.5, FontWeight::NORMAL).text_color(p.mute).child("保存当前的所有调整"))
                .on_click(cx.listener(|s, _: &ClickEvent, _, cx| s.save_as_new(cx))),
        );
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(group_label(p, "成品外观"))
            .child(built)
            .child(group_label(p, "我的外观"))
            .child(mine)
            .into_any_element()
    }

    fn preset_card(&self, p: &Pal, preset: &NovaLookPreset, active: bool, user: bool, cx: &mut Context<Self>) -> AnyElement {
        let look = preset.look.clone();
        let dark = p.dark;
        let paper = look.paper.pick(dark).and_then(parse).unwrap_or(p.base[0]);
        let ink = look.ink.pick(dark).and_then(parse).unwrap_or(p.base[1]);
        let accent = match look.accent_source {
            NovaAccentSource::Fixed => look.accent.pick(dark).and_then(parse),
            NovaAccentSource::Cover => None,
        }
        .unwrap_or(p.base_for(Swatch::Accent, dark));
        let accent = Hsla { s: (accent.s * look.chroma).clamp(0., 1.), ..accent };
        let rf = look.radius;
        let (dots, pitch, dot) = (look.halftone, 6.5 / look.dot_density.max(0.1), 2.3 * look.dot_size);
        let mute = mix(ink, paper, (0.42 / look.contrast.max(0.1)).clamp(0.02, 0.9));
        let hei_face = SharedString::from(look.font_hei.clone());
        let num_face = SharedString::from(look.font_num.clone());
        let sample = div()
            .relative()
            .w_full()
            .h(px(104.))
            .rounded(px(14. * rf))
            .overflow_hidden()
            .bg(paper)
            .border_1()
            .border_color(ink.opacity((0.1 * look.hairline).clamp(0., 1.)))
            .child(
                canvas(
                    |_, _, _| (),
                    move |b, _, w, _| {
                        let (bx, by) = (b.origin.x.as_f32(), b.origin.y.as_f32());
                        let bw = b.size.width.as_f32();
                        let (cx, cy, rr) = (bx + bw - 30., by + 26., 52.);
                        if dots {
                            let area = Bounds::new(point(px(cx - rr), px(cy - rr)), size(px(rr * 2.), px(rr * 2.)));
                            halftone(w, area, pitch, dot, accent.opacity(0.85), |u, v| {
                                let d = ((u - 0.5).powi(2) + (v - 0.5).powi(2)).sqrt() * 2.;
                                (1. - d).max(0.).powf(0.55)
                            });
                        } else {
                            disc_quad(w, cx, cy, rr * 0.62, accent.opacity(0.85));
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
            .child(
                div()
                    .absolute()
                    .left(px(12.))
                    .bottom(px(10.))
                    .flex()
                    .items_end()
                    .gap(px(8.))
                    .child(div().font_family(hei_face.clone()).text_size(px(30. * look.text_scale)).line_height(px(34.)).font_weight(FontWeight::BOLD).text_color(ink).child("永"))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .pb(px(3.))
                            .child(div().font_family(hei_face).text_size(px(11. * look.text_scale)).font_weight(FontWeight::SEMIBOLD).text_color(ink).child("夜色温柔"))
                            .child(div().font_family(num_face).text_size(px(10.5 * look.text_scale)).text_color(mute).child("Aa 03:47")),
                    ),
            )
            .child(div().absolute().right(px(10.)).bottom(px(12.)).child(puck_in(look.puck, rf, dots, ink, paper, accent, 44., 16., "")));
        let name = preset.name.clone();
        let id = preset.id.clone();
        let chosen = preset.clone();
        let carries_wallpaper = preset.background.is_some();
        let renaming = self.renaming.as_ref().filter(|r| user && r.0 == preset.id).cloned();
        let label: AnyElement = if let Some((_, text, serial)) = renaming {
            BohrInput::new(sid(format!("rename-{serial}")), text)
                .select_on_mount(true)
                .font_size(13.)
                .max_length(40)
                .h(px(28.))
                .w_full()
                .on_change({
                    let weak = cx.entity().downgrade();
                    move |v, _, cx| {
                        let _ = weak.update(cx, |s, cx| {
                            if let Some(r) = s.renaming.as_mut() {
                                r.1 = v;
                            }
                            cx.notify()
                        });
                    }
                })
                .on_submit({
                    let weak = cx.entity().downgrade();
                    move |_, _, cx| {
                        let _ = weak.update(cx, |s, cx| s.finish_rename(cx));
                    }
                })
                .on_cancel({
                    let weak = cx.entity().downgrade();
                    move |_, cx| {
                        let _ = weak.update(cx, |s, cx| s.finish_rename(cx));
                    }
                })
                .into_any_element()
        } else {
            let mut row = div()
                .w_full()
                .h(px(28.))
                .flex()
                .items_center()
                .gap(px(6.))
                .child(hei(13., FontWeight::SEMIBOLD).flex_1().min_w_0().truncate().text_color(p.ink).child(name.clone()))
                .when(carries_wallpaper, |d| d.child(prime_icon("image", px(11.), p.mute)))
                .when(active, |d| d.child(prime_icon("check", px(12.), p.accent)));
            if user {
                let icon_btn = |key: &str, icon: &'static str| {
                    let over = p.field;
                    div()
                        .id(sid(format!("{key}-{}", preset.id)))
                        .size(px(24.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(nova::rad(12.))
                        .cursor_pointer()
                        .hover(move |s| s.bg(over))
                        .child(prime_icon(icon, px(11.), p.mute))
                };
                let (a, b, c) = (id.clone(), id.clone(), id.clone());
                row = row
                    .child(icon_btn("rename", "pencil").on_click(cx.listener(move |s, _: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        s.start_rename(&a, cx)
                    })))
                    .child(icon_btn("overwrite", "save").on_click(cx.listener(move |s, _: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        s.overwrite(&b, cx)
                    })))
                    .child(icon_btn("delete", "trash").on_click(cx.listener(move |s, _: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        s.delete(&c, cx)
                    })));
            }
            row.into_any_element()
        };
        let edge = if active { p.ink } else { p.hair.opacity(0.0) };
        let over = mix(p.lift, p.ink, 0.03);
        div()
            .id(sid(format!("preset-{}", preset.id)))
            .w(px(188.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .p(px(6.))
            .pb(px(4.))
            .rounded(nova::rad(18.))
            .bg(p.lift)
            .border_2()
            .border_color(edge)
            .cursor_pointer()
            .hover(move |s| s.bg(over))
            .child(sample)
            .child(div().px(px(4.)).child(label))
            .on_click(cx.listener(move |s, _: &ClickEvent, _, cx| {
                if !active {
                    s.apply_preset(&chosen, cx);
                }
            }))
            .into_any_element()
    }

    // -----------------------------------------------------------------------------------------
    // 配色
    // -----------------------------------------------------------------------------------------

    fn colour(&mut self, p: &Pal, compact: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let dark = self.editing_dark(cx);
        let tone = self.segmented(
            "tone",
            p,
            dark,
            &[(false, "浅色配色"), (true, "深色配色")],
            Rc::new(|s: &mut NovaStudio, v: bool, cx: &mut Context<NovaStudio>| {
                s.tone = Some(v);
                s.picker = None;
                s.picker_hsl = None;
                s.hex_draft = None;
                cx.notify()
            }),
            cx,
        );
        let tone_note = if dark == p.dark {
            "纸色、墨色和强调色可以为浅色和深色分别设置。".to_string()
        } else {
            format!("现在是{}主题，这组配色会在切到{}后生效。", if p.dark { "深色" } else { "浅色" }, if dark { "深色" } else { "浅色" })
        };
        let accent_fixed = self.look.accent_source == NovaAccentSource::Fixed;
        let source = self.segmented(
            "accent-source",
            p,
            self.look.accent_source,
            &[(NovaAccentSource::Cover, "跟随封面"), (NovaAccentSource::Fixed, "固定颜色")],
            Rc::new(|s: &mut NovaStudio, v: NovaAccentSource, cx: &mut Context<NovaStudio>| s.edit(true, |l| l.accent_source = v, cx)),
            cx,
        );
        let mut colours = vec![
            row(p, "编辑哪一组", &tone_note, tone).into_any_element(),
            self.colour_row(Swatch::Paper, p, dark, "纸色", "页面的底色。留空则沿用主题。", window, cx),
            self.colour_row(Swatch::Ink, p, dark, "墨色", "正文与标题的颜色，次要文字由它和纸色调出。", window, cx),
            row(p, "强调色", "跟随封面时，每页的色块取自正在展示的封面；固定后全应用统一用一种颜色。", source).into_any_element(),
        ];
        if accent_fixed {
            colours.push(self.colour_row(Swatch::Accent, p, dark, "固定强调色", "色块、进度条和高亮使用的颜色。", window, cx));
        }
        let pct = |v: f32| format!("{:.0}%", v * 100.);
        let d = NovaLook::default();
        let l = self.look.clone();
        let knobs = vec![
            row(
                p,
                "封面染色",
                "封面颜色渗进纸面和色块的程度。0% 时页面保持中性。",
                self.slider("cover-tint", p, l.cover_tint, r::COVER_TINT, d.cover_tint, pct, false, |l, v| l.cover_tint = v, compact, window, cx),
            )
            .into_any_element(),
            row(
                p,
                "色彩浓度",
                "色块与底纹的饱和度。",
                self.slider("chroma", p, l.chroma, r::CHROMA, d.chroma, pct, false, |l, v| l.chroma = v, compact, window, cx),
            )
            .into_any_element(),
            row(
                p,
                "次要文字对比",
                "副标题、说明和时间等次要文字的清晰程度。",
                self.slider("contrast", p, l.contrast, r::CONTRAST, d.contrast, pct, false, |l, v| l.contrast = v, compact, window, cx),
            )
            .into_any_element(),
        ];
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(stack(p, colours))
            .child(group_label(p, "浓淡"))
            .child(stack(p, knobs))
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn colour_row(&mut self, which: Swatch, p: &Pal, dark: bool, title: &str, note: &str, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let set = self.swatch_get(which, dark).as_deref().and_then(parse);
        let shown = set.unwrap_or_else(|| if dark == p.dark && which == Swatch::Accent { p.accent } else { p.base_for(which, dark) });
        let open = self.picker == Some(which);
        let follows = set.is_none() && matches!(which, Swatch::Paper | Swatch::Ink);
        let control = div()
            .id(sid(format!("colour-{}", which.label())))
            .flex()
            .items_center()
            .gap(px(10.))
            .h(px(36.))
            .pl(px(12.))
            .pr(px(6.))
            .rounded(nova::rad(18.))
            .cursor_pointer()
            .bg(if open { p.field } else { gpui::transparent_black() })
            .hover({
                let f = p.field;
                move |s| s.bg(f)
            })
            .when(follows, |d| d.child(hei(12., FontWeight::MEDIUM).text_color(p.mute).child("跟随主题")))
            .when(!follows, |d| d.child(num(12.5).text_color(p.soft).child(to_hex(shown))))
            .child(
                div()
                    .size(px(26.))
                    .rounded(nova::rad(13.))
                    .bg(shown)
                    .border_2()
                    .border_color(if open { p.ink } else { mix(p.field, p.ink, 0.2) }),
            )
            .child(prime_icon(if open { "chevron-down" } else { "angle-right" }, px(11.), p.mute))
            .on_click(cx.listener(move |s, _: &ClickEvent, _, cx| {
                if s.picker == Some(which) {
                    s.picker = None;
                } else {
                    s.picker = Some(which);
                    s.picker_hsl = Some(shown);
                }
                s.hex_draft = None;
                cx.notify()
            }));
        let mut el = div().w_full().flex().flex_col().child(row(p, title, note, control));
        if open {
            el = el.child(self.picker_panel(which, p, dark, shown, window, cx));
        }
        el.into_any_element()
    }

    fn picker_panel(&mut self, which: Swatch, p: &Pal, dark: bool, shown: Hsla, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let c = self.picker_hsl.unwrap_or(shown);
        let current = to_hex(shown);
        let scope = self.bg_scope;
        let set_hex = move |s: &mut NovaStudio, hex: String, committed: bool, cx: &mut Context<NovaStudio>| {
            s.edit_all(committed, move |x| NovaStudio::swatch_set(x, which, dark, scope, hex), cx);
        };
        let chosen = self.swatch_get(which, dark).is_some();
        // Ready-made colours.
        let mut chips = div().flex().flex_wrap().items_center().gap(px(8.));
        for (i, v) in swatches(which, dark).iter().copied().enumerate() {
            let col = hex(v);
            let hx = to_hex(col);
            let on = hx == current && chosen;
            chips = chips.child(
                div()
                    .id(sid(format!("swatch-{}-{i}", which.label())))
                    .size(px(28.))
                    .rounded(nova::rad(14.))
                    .cursor_pointer()
                    .bg(col)
                    .border_2()
                    .border_color(if on { p.ink } else { mix(p.field, p.ink, 0.16) })
                    .on_click(cx.listener(move |s, _: &ClickEvent, _, cx| {
                        s.picker_hsl = Some(col);
                        s.hex_draft = None;
                        set_hex(s, hx.clone(), true, cx);
                    })),
            );
        }
        if matches!(which, Swatch::Paper | Swatch::Ink) {
            let follows = !chosen;
            chips = chips.child(
                div()
                    .id(sid(format!("follow-{}", which.label())))
                    .h(px(28.))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .rounded(nova::rad(14.))
                    .cursor_pointer()
                    .border_1()
                    .border_color(if follows { p.ink } else { mix(p.field, p.ink, 0.16) })
                    .text_size(px(nova::text(12.)))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if follows { p.ink } else { p.soft })
                    .child("跟随主题")
                    .on_click(cx.listener(move |s, _: &ClickEvent, _, cx| {
                        s.picker_hsl = None;
                        s.hex_draft = None;
                        s.edit_all(true, |x| NovaStudio::swatch_set(x, which, dark, None, String::new()), cx);
                    })),
            );
        }
        // Hue, saturation and lightness.
        let channel = |key: &str, label: &str, ratio: f32, stops: Vec<Hsla>, apply: fn(Hsla, f32) -> Hsla, this: &Self, window: &mut Window, cx: &mut Context<Self>| {
            let on: Rc<dyn Fn(&mut NovaStudio, f32, bool, &mut Context<NovaStudio>)> = Rc::new(move |s: &mut NovaStudio, t: f32, committed: bool, cx: &mut Context<NovaStudio>| {
                let base = s.picker_hsl.unwrap_or(shown);
                let next = apply(base, t);
                s.picker_hsl = Some(next);
                s.hex_draft = None;
                set_hex(s, to_hex(next), committed, cx);
            });
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .child(hei(12., FontWeight::MEDIUM).w(px(40.)).text_color(p.mute).child(label.to_string()))
                .child(this.track(&format!("{key}-{}", which.label()), p, ratio, None, Some((stops, c)), 280., false, on, window, cx))
        };
        let hues: Vec<Hsla> = (0..=12).map(|i| hsl(i as f32 / 12., c.s.max(0.55), c.l.clamp(0.35, 0.65))).collect();
        let h_row = channel("hue", "色相", c.h, hues, |b, t| Hsla { h: t.min(0.999), ..b }, self, window, cx);
        let s_row = channel("sat", "饱和", c.s, vec![hsl(c.h, 0., c.l), hsl(c.h, 0.5, c.l), hsl(c.h, 1., c.l)], |b, t| Hsla { s: t, ..b }, self, window, cx);
        let l_row = channel("light", "明度", c.l, vec![hsl(c.h, c.s, 0.), hsl(c.h, c.s, 0.5), hsl(c.h, c.s, 1.)], |b, t| Hsla { l: t, ..b }, self, window, cx);
        // Hex entry and the system picker.
        let draft = self.hex_draft.as_ref().filter(|d| d.0 == which).map(|d| d.1.clone()).unwrap_or_else(|| current.clone());
        let weak = cx.entity().downgrade();
        let input = BohrInput::new(sid(format!("hex-{}", which.label())), draft)
            .font_size(13.)
            .max_length(7)
            .w(px(112.))
            .h(px(32.))
            .on_change(move |v, _, cx| {
                let _ = weak.update(cx, |s, cx| {
                    let valid = twilight_theme::nova_look::normalize_hex(&v).filter(|_| v.trim().trim_start_matches('#').len() == 6);
                    s.hex_draft = Some((which, v));
                    if let Some(hx) = valid {
                        s.picker_hsl = parse(&hx);
                        set_hex(s, hx, true, cx);
                    }
                    cx.notify()
                });
            });
        let system = pill(&format!("system-{}", which.label()), p, true)
            .h(px(32.))
            .child(prime_icon("palette", px(12.), p.ink))
            .child(if cfg!(windows) { "系统取色器" } else { "RGB 取色器" })
            .on_click(cx.listener(move |s, _: &ClickEvent, w, cx| s.system_pick(which, dark, w, cx)));
        let done = pill(&format!("done-{}", which.label()), p, true)
            .h(px(32.))
            .bg(p.ink)
            .text_color(p.page)
            .child("完成")
            .on_click(cx.listener(|s, _: &ClickEvent, _, cx| {
                s.picker = None;
                s.hex_draft = None;
                cx.notify()
            }));
        div()
            .mx(px(12.))
            .mb(px(12.))
            .p(px(16.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .rounded(nova::rad(18.))
            .bg(p.field)
            .child(chips)
            .child(div().flex().flex_col().gap(px(4.)).child(h_row).child(s_row).child(l_row))
            .child(div().flex().flex_wrap().items_center().gap(px(10.)).child(input).child(system).child(div().flex_1()).child(done))
            .into_any_element()
    }

    fn system_pick(&mut self, which: Swatch, dark: bool, window: &mut Window, cx: &mut Context<Self>) {
        let seed = self.swatch_get(which, dark).unwrap_or_else(|| "#808080".into());
        let scope = self.bg_scope;
        {
            let picker = twilight_windows::color_picker::pick(window, seed, cx);
            cx.spawn(async move |this, cx| {
                let result = picker.await;
                let _ = this.update(cx, |s, cx| match result {
                    Ok(Some(hx)) => {
                        s.picker_hsl = parse(&hx);
                        s.hex_draft = None;
                        s.edit_all(true, move |x| NovaStudio::swatch_set(x, which, dark, scope, hx), cx);
                    }
                    Ok(None) => {}
                    Err(e) => {
                        s.say(e, true);
                        cx.notify()
                    }
                });
            })
            .detach();
        }
    }

    // -----------------------------------------------------------------------------------------
    // 印刷网点
    // -----------------------------------------------------------------------------------------

    fn print(&mut self, p: &Pal, compact: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let l = self.look.clone();
        let d = NovaLook::default();
        let pct = |v: f32| format!("{:.0}%", v * 100.);
        let rows = vec![
            row(p, "半色调网点", "色块、封面底纹和选中标记上的印刷网点。关闭后改为平涂。", self.switch("halftone", p, l.halftone, |l, v| l.halftone = v, cx)).into_any_element(),
            row(
                p,
                "网点大小",
                "单个网点的直径。",
                self.slider("dot-size", p, l.dot_size, r::DOT_SIZE, d.dot_size, pct, !l.halftone, |l, v| l.dot_size = v, compact, window, cx),
            )
            .into_any_element(),
            row(
                p,
                "网点密度",
                "网点之间的疏密，越大越细密。",
                self.slider("dot-density", p, l.dot_density, r::DOT_DENSITY, d.dot_density, pct, !l.halftone, |l, v| l.dot_density = v, compact, window, cx),
            )
            .into_any_element(),
        ];
        // A strip printed with the current dots, from full tone to paper.
        let (on, pitch, dot) = (l.halftone, nova::pitch(7.), nova::dot(2.7));
        let (ink, accent) = (p.ink, Hsla { s: (p.accent.s * nova::chroma()).clamp(0., 1.), ..p.accent });
        let strip = div()
            .relative()
            .w_full()
            .h(px(128.))
            .rounded(nova::rad(22.))
            .overflow_hidden()
            .bg(nova::paper(p.page))
            .border_1()
            .border_color(p.hair)
            .child(
                canvas(
                    |_, _, _| (),
                    move |b, _, w, _| {
                        let (bx, by) = (b.origin.x.as_f32(), b.origin.y.as_f32());
                        let (bw, bh) = (b.size.width.as_f32(), b.size.height.as_f32());
                        let top = Bounds::new(point(px(bx), px(by)), size(px(bw), px(bh * 0.5)));
                        let bottom = Bounds::new(point(px(bx), px(by + bh * 0.5)), size(px(bw), px(bh * 0.5)));
                        if on {
                            halftone(w, top, pitch, dot, accent, |u, _| (1. - u).powf(0.8));
                            halftone(w, bottom, pitch, dot, ink, |u, v| (u * 0.9 + (1. - v) * 0.2).clamp(0., 1.).powf(1.1));
                        } else {
                            let steps = 24;
                            for i in 0..steps {
                                let u = i as f32 / steps as f32;
                                let x0 = bx + bw * u;
                                let seg = Bounds::new(point(px(x0), px(by)), size(px(bw / steps as f32 + 1.), px(bh * 0.5)));
                                w.paint_quad(gpui::fill(seg, accent.opacity((1. - u).powf(0.8))));
                                let seg = Bounds::new(point(px(x0), px(by + bh * 0.5)), size(px(bw / steps as f32 + 1.), px(bh * 0.5)));
                                w.paint_quad(gpui::fill(seg, ink.opacity(u.powf(1.1))));
                            }
                        }
                    },
                )
                .absolute()
                .inset_0(),
            );
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(stack(p, rows))
            .child(group_label(p, "印样"))
            .child(strip)
            .into_any_element()
    }

    // -----------------------------------------------------------------------------------------
    // 文字
    // -----------------------------------------------------------------------------------------

    fn typeface(&mut self, p: &Pal, compact: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let installed = self.fonts(cx);
        let has = |name: &str| installed.iter().any(|f| f.eq_ignore_ascii_case(name));
        const HEI: &[(&str, &str)] = &[
            ("MiSans", "MiSans"),
            ("Microsoft YaHei UI", "微软雅黑"),
            ("DengXian", "等线"),
            ("HarmonyOS Sans SC", "鸿蒙黑体"),
            ("Source Han Sans SC", "思源黑体"),
            ("Noto Sans SC", "思源黑体"),
            ("SimSun", "宋体"),
            ("Source Han Serif SC", "思源宋体"),
            ("Noto Serif SC", "思源宋体"),
            ("LXGW WenKai", "霞鹜文楷"),
            ("KaiTi", "楷体"),
            ("FangSong", "仿宋"),
        ];
        const NUM: &[(&str, &str)] = &[
            ("Inter", "Inter"),
            ("Twilight Archive Serif", "档案衬线"),
            ("Twilight Deck Mono", "甲板等宽"),
            ("Twilight Rhine Regular", "莱茵"),
            ("Segoe UI", "Segoe UI"),
            ("Bahnschrift", "Bahnschrift"),
            ("Georgia", "Georgia"),
            ("Cascadia Code", "Cascadia"),
            ("Consolas", "Consolas"),
            ("MiSans", "MiSans"),
        ];
        let pick = |list: &[(&'static str, &'static str)], current: &str| {
            let mut out: Vec<(String, String)> = Vec::new();
            for (face, label) in list {
                if (has(face) || matches!(*face, "MiSans" | "Inter")) && !out.iter().any(|(_, l)| l == label) {
                    out.push((face.to_string(), label.to_string()));
                }
            }
            if !out.iter().any(|(f, _)| f.eq_ignore_ascii_case(current)) {
                out.push((current.to_string(), current.to_string()));
            }
            out
        };
        let hei_list = pick(HEI, &self.look.font_hei);
        let num_list = pick(NUM, &self.look.font_num);
        let hei_tiles = self.font_tiles(p, 0, &hei_list, &self.look.font_hei.clone(), "永夜", cx);
        let num_tiles = self.font_tiles(p, 1, &num_list, &self.look.font_num.clone(), "Aa 09", cx);
        let options: Vec<SelectOption> = installed.iter().map(|f| SelectOption::new(f.clone(), f.clone())).collect();
        let more = |slot: u8, current: String, this: &Self, cx: &mut Context<Self>| {
            let open = this.font_menu == Some(slot);
            BohrSelect::new(sid(format!("font-more-{slot}")), current, options.clone())
                .settings_style()
                .accessible_label(if slot == 0 { "中文字体" } else { "数字与西文字体" })
                .open(open)
                .w(px(if compact { 220. } else { 280. }))
                .on_toggle({
                    let weak = cx.entity().downgrade();
                    move |open, _, cx| {
                        let _ = weak.update(cx, |s, cx| {
                            s.font_menu = open.then_some(slot);
                            cx.notify()
                        });
                    }
                })
                .on_select({
                    let weak = cx.entity().downgrade();
                    move |v, _, cx| {
                        let face = v.to_string();
                        let _ = weak.update(cx, |s, cx| {
                            s.font_menu = None;
                            s.edit(true, move |l| if slot == 0 { l.font_hei = face } else { l.font_num = face }, cx);
                        });
                    }
                })
        };
        let d = NovaLook::default();
        let pct = |v: f32| format!("{:.0}%", v * 100.);
        let scale = self.slider("text-scale", p, self.look.text_scale, r::TEXT_SCALE, d.text_scale, pct, false, |l, v| l.text_scale = v, compact, window, cx);
        let title = self.slider("title-scale", p, self.look.title_scale, r::TITLE_SCALE, d.title_scale, pct, false, |l, v| l.title_scale = v, compact, window, cx);
        let leading = self.slider("leading", p, self.look.leading, r::LEADING, d.leading, pct, false, |l, v| l.leading = v, compact, window, cx);
        let weight = self.segmented(
            "weight",
            p,
            self.look.weight.round() as i32,
            &[(-200, "更细"), (-100, "细"), (0, "标准"), (100, "粗"), (200, "更粗")],
            Rc::new(|s: &mut NovaStudio, v: i32, cx: &mut Context<NovaStudio>| s.edit(true, |l| l.weight = v as f32, cx)),
            cx,
        );
        let more_hei = more(0, self.look.font_hei.clone(), self, cx);
        let more_num = more(1, self.look.font_num.clone(), self, cx);
        let specimen = div()
            .w_full()
            .p(px(22.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .rounded(nova::rad(22.))
            .bg(nova::paper(p.page))
            .border_1()
            .border_color(p.hair)
            .child(hei(12., FontWeight::MEDIUM).text_color(p.mute).child("印样"))
            .child(
                div()
                    .font_family(nova::hei())
                    .text_size(px(nova::title(26.)))
                    .line_height(px(nova::title(26.) * nova::leading(1.25)))
                    .font_weight(nova::weight(FontWeight::BOLD))
                    .text_color(p.ink)
                    .child("夜色温柔，回声未眠"),
            )
            .child(hei(14., FontWeight::NORMAL).text_color(p.soft).child("把喜欢的唱片一张张摆上桌，听它们在纸面上慢慢展开。"))
            .child(num(15.).mt(px(6.)).text_color(p.ink).child("Tender Is the Night · 03:47 / 1,024 tracks · 24bit 96kHz"));
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(group_label(p, "标题与正文"))
            .child(hei_tiles)
            .child(stack(p, vec![row(p, "其他字体", "从本机已安装的字体里选。", more_hei).into_any_element()]))
            .child(group_label(p, "数字与西文"))
            .child(num_tiles)
            .child(stack(
                p,
                vec![row(p, "其他字体", "时间、编号和英文标题使用的字体。", more_num).into_any_element()],
            ))
            .child(group_label(p, "字号与行距"))
            .child(stack(
                p,
                vec![
                    row(p, "正文字号", "Nova 页面所有文字一起放大或缩小。", scale).into_any_element(),
                    row(p, "标题字号", "页面大标题和区块标题在正文之外再放大或缩小。", title).into_any_element(),
                    row(p, "行距", "多行文字之间的距离。", leading).into_any_element(),
                    row(p, "字重", "整体加粗或变细，标题和正文一起变。", weight).into_any_element(),
                ],
            ))
            .child(specimen)
            .into_any_element()
    }

    fn font_tiles(&self, p: &Pal, slot: u8, list: &[(String, String)], current: &str, sample: &'static str, cx: &mut Context<Self>) -> AnyElement {
        let mut tiles = div().w_full().flex().flex_wrap().gap(px(10.));
        for (i, (face, label)) in list.iter().enumerate() {
            let on = face.eq_ignore_ascii_case(current);
            let f = face.clone();
            let over = mix(p.lift, p.ink, 0.04);
            tiles = tiles.child(
                div()
                    .id(sid(format!("font-{slot}-{i}")))
                    .w(px(128.))
                    .h(px(88.))
                    .p(px(12.))
                    .flex()
                    .flex_col()
                    .justify_between()
                    .rounded(nova::rad(16.))
                    .bg(p.lift)
                    .border_2()
                    .border_color(if on { p.ink } else { p.hair.opacity(0.7) })
                    .cursor_pointer()
                    .hover(move |s| s.bg(over))
                    .child(div().font_family(SharedString::from(face.clone())).text_size(px(28.)).line_height(px(34.)).font_weight(FontWeight::SEMIBOLD).text_color(p.ink).child(sample))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .child(hei(11.5, FontWeight::MEDIUM).flex_1().min_w_0().truncate().text_color(if on { p.ink } else { p.mute }).child(label.clone()))
                            .when(on, |d| d.child(prime_icon("check", px(10.), p.accent))),
                    )
                    .on_click(cx.listener(move |s, _: &ClickEvent, _, cx| {
                        let face = f.clone();
                        s.edit(true, move |l| if slot == 0 { l.font_hei = face } else { l.font_num = face }, cx);
                    })),
            );
        }
        tiles.into_any_element()
    }

    // -----------------------------------------------------------------------------------------
    // 形状与纸面
    // -----------------------------------------------------------------------------------------

    fn shape(&mut self, p: &Pal, compact: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let l = self.look.clone();
        let d = NovaLook::default();
        let pct = |v: f32| format!("{:.0}%", v * 100.);
        let shapes = div()
            .flex()
            .items_end()
            .gap(px(10.))
            .child(div().size(px(54.)).rounded(nova::rad(14.)).bg(p.ink))
            .child(div().w(px(84.)).h(px(40.)).rounded(nova::rad(20.)).bg(p.field).border_1().border_color(p.hair))
            .child(div().w(px(64.)).h(px(28.)).rounded(nova::rad(14.)).bg(p.accent));
        let rows = vec![
            row(
                p,
                "圆角",
                "卡片、封面和按钮的转角。0% 时全部变成直角。",
                self.slider("radius", p, l.radius, r::RADIUS, d.radius, pct, false, |l, v| l.radius = v, compact, window, cx),
            )
            .into_any_element(),
            div().w_full().px(px(16.)).pb(px(14.)).child(shapes).into_any_element(),
            row(
                p,
                "分隔线",
                "列表分隔线与卡片描边的浓淡，0% 时完全隐去。",
                self.slider("hairline", p, l.hairline, r::HAIRLINE, d.hairline, pct, false, |l, v| l.hairline = v, compact, window, cx),
            )
            .into_any_element(),
        ];
        // A short list ruled with the current hairline.
        let ruled = (0..3).fold(div().w_full().px(px(16.)).pb(px(14.)).flex().flex_col(), |d, i| {
            d.child(
                div()
                    .h(px(34.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .when(i > 0, |d| d.border_t_1().border_color(p.hair))
                    .child(div().size(px(22.)).rounded(nova::rad(6.)).bg(mix(p.field, p.ink, 0.1 + 0.05 * i as f32)))
                    .child(hei(12.5, FontWeight::MEDIUM).text_color(p.ink).child(["夜航星", "回声", "温柔的夜"][i]))
                    .child(div().flex_1())
                    .child(num(11.5).text_color(p.mute).child(["03:47", "04:12", "05:01"][i])),
            )
        });
        let mut rows = rows;
        rows.push(ruled.into_any_element());
        stack(p, rows).into_any_element()
    }

    // -----------------------------------------------------------------------------------------
    // 侧边栏
    // -----------------------------------------------------------------------------------------

    fn sidebar(&mut self, p: &Pal, cx: &mut Context<Self>) -> AnyElement {
        let l = self.look.clone();
        let fills = [(NovaSidebarFill::Clear, "透明", "直接印在页面上"), (NovaSidebarFill::Paper, "纸面", "浮起的一张纸"), (NovaSidebarFill::Tint, "着色", "带一点强调色")];
        let pucks = [(NovaPuckStyle::Print, "印刷", "实心带网点"), (NovaPuckStyle::Solid, "实心", "干净的色块"), (NovaPuckStyle::Outline, "描边", "只有一圈细线")];
        let mut fill_row = div().w_full().flex().flex_wrap().gap(px(12.));
        for (i, (v, name, note)) in fills.into_iter().enumerate() {
            let on = l.sidebar == v;
            let bar_bg = match v {
                NovaSidebarFill::Clear => gpui::transparent_black(),
                NovaSidebarFill::Paper => if p.dark { mix(p.page, p.ink, 0.08) } else { mix(p.page, white(), 0.8) },
                NovaSidebarFill::Tint => mix(p.page, p.accent, if p.dark { 0.16 } else { 0.11 }),
            };
            let mock = div()
                .w_full()
                .h(px(96.))
                .rounded(nova::rad(14.))
                .overflow_hidden()
                .bg(mix(p.page, p.ink, if p.dark { 0.02 } else { 0.015 }))
                .border_1()
                .border_color(p.hair)
                .flex()
                .child(
                    div()
                        .w(px(64.))
                        .h_full()
                        .bg(bar_bg)
                        .when(v != NovaSidebarFill::Clear, |d| d.border_r_1().border_color(p.hair))
                        .p(px(8.))
                        .flex()
                        .flex_col()
                        .gap(px(7.))
                        .child(puck_in(l.puck, l.radius, l.halftone, p.ink, p.page, p.accent, 48., 14., ""))
                        .children((0..3).map(|_| div().h(px(6.)).w(px(36.)).ml(px(6.)).rounded(nova::rad(3.)).bg(p.ink.opacity(0.18)))),
                )
                .child(
                    div()
                        .flex_1()
                        .p(px(10.))
                        .flex()
                        .flex_col()
                        .gap(px(7.))
                        .child(div().h(px(28.)).w_full().rounded(nova::rad(8.)).bg(p.accent.opacity(0.85)))
                        .child(div().h(px(6.)).w(px(60.)).rounded(nova::rad(3.)).bg(p.ink.opacity(0.22)))
                        .child(div().h(px(6.)).w(px(42.)).rounded(nova::rad(3.)).bg(p.ink.opacity(0.14))),
                );
            fill_row = fill_row.child(self.choice_tile(p, &format!("fill-{i}"), on, mock, name, note, cx.listener(move |s, _: &ClickEvent, _, cx| s.edit(true, |l| l.sidebar = v, cx))));
        }
        let mut puck_row = div().w_full().flex().flex_wrap().gap(px(12.));
        for (i, (v, name, note)) in pucks.into_iter().enumerate() {
            let on = l.puck == v;
            let mock = div()
                .w_full()
                .h(px(96.))
                .rounded(nova::rad(14.))
                .bg(mix(p.page, p.ink, if p.dark { 0.02 } else { 0.015 }))
                .border_1()
                .border_color(p.hair)
                .flex()
                .items_center()
                .justify_center()
                .child(puck_in(v, l.radius, l.halftone, p.ink, p.page, p.accent, 124., 34., "资料库"));
            puck_row = puck_row.child(self.choice_tile(p, &format!("puck-{i}"), on, mock, name, note, cx.listener(move |s, _: &ClickEvent, _, cx| s.edit(true, |l| l.puck = v, cx))));
        }
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(group_label(p, "底色"))
            .child(fill_row)
            .child(group_label(p, "选中标记"))
            .child(puck_row)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn choice_tile(
        &self,
        p: &Pal,
        key: &str,
        on: bool,
        mock: Div,
        name: &str,
        note: &str,
        click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let over = mix(p.lift, p.ink, 0.03);
        div()
            .id(sid(key))
            .w(px(196.))
            .p(px(6.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .rounded(nova::rad(18.))
            .bg(p.lift)
            .border_2()
            .border_color(if on { p.ink } else { p.hair.opacity(0.7) })
            .cursor_pointer()
            .hover(move |s| s.bg(over))
            .child(mock)
            .child(
                div()
                    .px(px(6.))
                    .pb(px(4.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(hei(13., FontWeight::SEMIBOLD).text_color(p.ink).child(name.to_string()))
                            .child(hei(11.5, FontWeight::NORMAL).text_color(p.mute).child(note.to_string())),
                    )
                    .when(on, |d| d.child(prime_icon("check", px(12.), p.accent))),
            )
            .on_click(click)
            .into_any_element()
    }

    // -----------------------------------------------------------------------------------------
    // 动效
    // -----------------------------------------------------------------------------------------

    fn motion(&mut self, p: &Pal, compact: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let l = self.look.clone();
        let d = NovaLook::default();
        let pace = |v: f32| format!("{v:.1}×");
        let replay = pill("replay-entrance", p, l.entrance)
            .child(prime_icon("play", px(11.), p.ink))
            .child("重播入场")
            .when(l.entrance, |el| {
                el.on_click(cx.listener(|s, _: &ClickEvent, _, cx| {
                    s.opened_at = Instant::now();
                    s.section_at = Instant::now();
                    s.rail_from = s.rail_shown;
                    cx.notify()
                }))
            });
        let rows = vec![
            row(
                p,
                "动画速度",
                "所有 Nova 动画的快慢，越大越快。",
                self.slider("motion", p, l.motion, r::MOTION, d.motion, pace, false, |l, v| l.motion = v, compact, window, cx),
            )
            .into_any_element(),
            row(p, "页面入场动画", "打开页面时标题、色块和列表依次浮现。", self.switch("entrance", p, l.entrance, |l, v| l.entrance = v, cx)).into_any_element(),
            row(p, "环境动画", "唱片旋转、色块漂移等常驻的循环动画。关闭可以更省电。", self.switch("ambient", p, l.ambient, |l, v| l.ambient = v, cx)).into_any_element(),
            row(p, "预览", "用当前设置重新播放这一页的入场动画。", replay).into_any_element(),
        ];
        stack(p, rows).into_any_element()
    }

    // -----------------------------------------------------------------------------------------
    // 液态玻璃
    // -----------------------------------------------------------------------------------------

    fn liquid_glass(&mut self, p: &Pal, compact: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let lg = self.liquid_glass;
        let dark = self.editing_dark(cx);
        let theme = if dark { lg.dark } else { lg.light };
        let stock = if dark { LiquidGlassSettings::default().dark } else { LiquidGlassSettings::default().light };
        let bounds = twilight_theme::LIQUID_GLASS_BOUNDS;
        let applied = self.surface_material == SurfaceMaterial::Standard && lg == floating_only(lg);
        let floating = pill("glass-floating-only", p, !applied)
            .role(gpui::Role::Button)
            .aria_label("仅悬浮控件")
            .aria_disabled(applied)
            .child(if applied { "已应用" } else { "应用" })
            .when(!applied, |button| button.on_click(cx.listener(|s, _: &ClickEvent, _, cx| {
                s.edit_all(true, |snap| {
                    snap.surface_material = SurfaceMaterial::Standard;
                    snap.liquid_glass = floating_only(snap.liquid_glass);
                }, cx)
            })));

        let material = self.segmented(
            "glass-material",
            p,
            self.surface_material,
            &[
                (SurfaceMaterial::Standard, "标准"),
                (SurfaceMaterial::Transparent, "透明"),
                (SurfaceMaterial::LiquidGlass, "液态玻璃"),
            ],
            Rc::new(|s: &mut NovaStudio, v: SurfaceMaterial, cx: &mut Context<NovaStudio>| {
                s.edit_all(true, |x| x.surface_material = v, cx)
            }),
            cx,
        );
        let tone = self.segmented(
            "glass-tone",
            p,
            dark,
            &[(false, "浅色参数"), (true, "深色参数")],
            Rc::new(|s: &mut NovaStudio, v: bool, cx: &mut Context<NovaStudio>| {
                s.tone = Some(v);
                cx.notify();
            }),
            cx,
        );

        let theme_set = |set: fn(&mut twilight_theme::LiquidGlassTheme, f64), dark: bool| {
            Rc::new(move |s: &mut Snap, v: f32| {
                let target = if dark { &mut s.liquid_glass.dark } else { &mut s.liquid_glass.light };
                set(target, v as f64);
            }) as Rc<dyn Fn(&mut Snap, f32)>
        };
        let optics = vec![
            row(
                p,
                "折射位移强度",
                "曲面把背景拉开的程度。",
                self.knob(
                    "glass-displacement",
                    p,
                    theme.displacement_scale as f32,
                    (bounds.displacement_scale.min as f32, bounds.displacement_scale.max as f32),
                    stock.displacement_scale as f32,
                    1.,
                    |v| format!("{v:.0}"),
                    false,
                    theme_set(|t, v| t.displacement_scale = v, dark),
                    compact,
                    window,
                    cx,
                ),
            )
            .into_any_element(),
            row(
                p,
                "光学模糊",
                "玻璃背后的柔化程度。",
                self.knob(
                    "glass-blur",
                    p,
                    theme.blur_amount as f32,
                    (bounds.blur_amount.min as f32, bounds.blur_amount.max as f32),
                    stock.blur_amount as f32,
                    0.5,
                    |v| format!("{v:.1} px"),
                    false,
                    theme_set(|t, v| t.blur_amount = v, dark),
                    compact,
                    window,
                    cx,
                ),
            )
            .into_any_element(),
            row(
                p,
                "色彩饱和度",
                "折射后颜色的浓度。",
                self.knob(
                    "glass-saturation",
                    p,
                    theme.saturation as f32,
                    (bounds.saturation.min as f32, bounds.saturation.max as f32),
                    stock.saturation as f32,
                    1.,
                    |v| format!("{v:.0}%"),
                    false,
                    theme_set(|t, v| t.saturation = v, dark),
                    compact,
                    window,
                    cx,
                ),
            )
            .into_any_element(),
            row(
                p,
                "边缘色散",
                "边缘的彩色折射强度。",
                self.knob(
                    "glass-aberration",
                    p,
                    theme.aberration_intensity as f32,
                    (bounds.aberration_intensity.min as f32, bounds.aberration_intensity.max as f32),
                    stock.aberration_intensity as f32,
                    0.1,
                    |v| format!("{v:.1}"),
                    false,
                    theme_set(|t, v| t.aberration_intensity = v, dark),
                    compact,
                    window,
                    cx,
                ),
            )
            .into_any_element(),
            row(
                p,
                "阻尼弹性",
                "指针跟随高光的缓冲感。",
                self.knob(
                    "glass-elasticity",
                    p,
                    theme.elasticity as f32,
                    (bounds.elasticity.min as f32, bounds.elasticity.max as f32),
                    stock.elasticity as f32,
                    1.,
                    |v| format!("{v:.0}%"),
                    false,
                    theme_set(|t, v| t.elasticity = v, dark),
                    compact,
                    window,
                    cx,
                ),
            )
            .into_any_element(),
            row(
                p,
                "高光强度",
                "边缘高光的亮度。",
                self.knob(
                    "glass-specular",
                    p,
                    theme.specular_opacity as f32,
                    (bounds.specular_opacity.min as f32, bounds.specular_opacity.max as f32),
                    stock.specular_opacity as f32,
                    1.,
                    |v| format!("{v:.0}%"),
                    false,
                    theme_set(|t, v| t.specular_opacity = v, dark),
                    compact,
                    window,
                    cx,
                ),
            )
            .into_any_element(),
            row(
                p,
                "玻璃染色透明度",
                "玻璃自身色调的覆盖程度。",
                self.knob(
                    "glass-tint",
                    p,
                    theme.tint_opacity as f32,
                    (bounds.tint_opacity.min as f32, bounds.tint_opacity.max as f32),
                    stock.tint_opacity as f32,
                    1.,
                    |v| format!("{v:.0}%"),
                    false,
                    theme_set(|t, v| t.tint_opacity = v, dark),
                    compact,
                    window,
                    cx,
                ),
            )
            .into_any_element(),
        ];

        let switches = vec![
            row(
                p,
                "导航选中胶囊",
                "在当前选中项上显示玻璃折射。",
                self.toggle(
                    "glass-navigation",
                    p,
                    lg.navigation_enabled,
                    Rc::new(|s: &mut Snap, v| s.liquid_glass.navigation_enabled = v),
                    cx,
                ),
            )
            .into_any_element(),
            row(
                p,
                "整块侧栏玻璃",
                "改用整块玻璃，避免与选中胶囊叠加。",
                self.toggle(
                    "glass-full-navigation",
                    p,
                    lg.full_navigation_enabled,
                    Rc::new(|s: &mut Snap, v| s.liquid_glass.full_navigation_enabled = v),
                    cx,
                ),
            )
            .into_any_element(),
            row(
                p,
                "标题栏玻璃",
                "为顶部窗口工具栏添加整条玻璃。",
                self.toggle(
                    "glass-titlebar",
                    p,
                    lg.titlebar_enabled,
                    Rc::new(|s: &mut Snap, v| s.liquid_glass.titlebar_enabled = v),
                    cx,
                ),
            )
            .into_any_element(),
            row(
                p,
                "播放栏与悬浮控件",
                "标准播放栏、音量、队列和菜单。",
                self.toggle(
                    "glass-playbar",
                    p,
                    lg.playbar_enabled,
                    Rc::new(|s: &mut Snap, v| s.liquid_glass.playbar_enabled = v),
                    cx,
                ),
            )
            .into_any_element(),
            row(
                p,
                "设置页选中胶囊",
                "为当前设置分类添加玻璃折射。",
                self.toggle(
                    "glass-settings-navigation",
                    p,
                    lg.settings_navigation_enabled,
                    Rc::new(|s: &mut Snap, v| s.liquid_glass.settings_navigation_enabled = v),
                    cx,
                ),
            )
            .into_any_element(),
            row(
                p,
                "背景亮度自适应",
                "根据壁纸亮度切换高光和暗调。",
                self.toggle(
                    "glass-adaptive-tone",
                    p,
                    lg.adaptive_tone,
                    Rc::new(|s: &mut Snap, v| s.liquid_glass.adaptive_tone = v),
                    cx,
                ),
            )
            .into_any_element(),
            row(
                p,
                "指针跟随高光",
                "鼠标悬浮时计算曲面光泽偏移。",
                self.toggle(
                    "glass-follow-pointer",
                    p,
                    lg.follow_pointer,
                    Rc::new(|s: &mut Snap, v| s.liquid_glass.follow_pointer = v),
                    cx,
                ),
            )
            .into_any_element(),
        ];

        div()
            .id(sid("liquid-glass-panel"))
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(group_label(p, "全局材质"))
            .child(stack(p, vec![
                row(p, "仅悬浮控件", "保留侧栏样式，关闭导航和标题栏玻璃。", floating).into_any_element(),
                row(p, "窗口材质", "", material).into_any_element(),
            ]))
            .child(group_label(p, "功能开关"))
            .child(stack(p, switches))
            .child(group_label(p, "编辑哪一组光学参数"))
            .child(stack(p, vec![row(p, "色调参数", "浅色和深色可以分别调校。", tone).into_any_element()]))
            .child(group_label(p, "光学参数"))
            .child(stack(p, optics))
            .into_any_element()
    }

    // -----------------------------------------------------------------------------------------
    // 播放栏
    // -----------------------------------------------------------------------------------------

    fn player_bar(&self, p: &Pal) -> AnyElement {
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(div().w_full().p(px(18.)).rounded(nova::rad(22.)).bg(p.lift).border_1().border_color(p.hair.opacity(0.7)).child(self.bar.clone()))
            .child(hei(12., FontWeight::NORMAL).px(px(4.)).text_color(p.mute).child("播放栏的配色、圆角和字体跟随上面的外观设置；全屏播放页和歌词在「播放页与歌词」里调整。"))
            .into_any_element()
    }
}

/// The sidebar's selection marker drawn in `style`.
#[allow(clippy::too_many_arguments)]
fn puck_in(style: NovaPuckStyle, radius: f32, dots: bool, ink: Hsla, page: Hsla, accent: Hsla, w: f32, h: f32, label: &str) -> Div {
    let r = (h / 2. * radius).min(h / 2.);
    let base = div().relative().w(px(w)).h(px(h)).flex_shrink_0().rounded(px(r)).overflow_hidden().flex().items_center().px(px(h * 0.42));
    let text = |c: Hsla| div().text_size(px((h * 0.42).max(9.))).font_weight(FontWeight::SEMIBOLD).text_color(c).child(label.to_string());
    match style {
        NovaPuckStyle::Print => {
            let wake = mix(ink, accent, 0.5);
            base.bg(ink)
                .when(dots, |d| {
                    d.child(
                        canvas(
                            |_, _, _| (),
                            move |b, _, w, _| {
                                let g = (h * 0.2).max(3.);
                                halftone(w, b, g, g * 0.32, wake, |u, _| ((u - 0.55) / 0.45).clamp(0., 1.));
                            },
                        )
                        .absolute()
                        .inset_0(),
                    )
                })
                .when(!label.is_empty(), |d| d.child(div().relative().child(text(page))))
        }
        NovaPuckStyle::Solid => base.bg(ink).when(!label.is_empty(), |d| d.child(text(page))),
        NovaPuckStyle::Outline => base.border(px(1.5)).border_color(mix(ink, accent, 0.35).opacity(0.85)).when(!label.is_empty(), |d| d.child(text(ink))),
    }
}
