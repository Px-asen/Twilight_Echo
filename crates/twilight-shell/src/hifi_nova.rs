//! The Nova HiFi console: the right-hand signal panel printed in the library's flat ink, with the
//! cover's colour as its one bold accent. Every switch, select and audit rect of the classic
//! console is kept; only the print changes.
mod dsp;
pub(crate) mod kit;
mod output;
mod path;
mod tools;

use crate::echo::*;
use crate::metrics::ShellRect;
use crate::view_model::{
    HifiPanelState, HifiPanelTab, PlayerExtensionButton, ShellAction, ShellActions, ShellInteractionState,
    ShellViewModel,
};
use gpui::{
    AnyElement, AnyView, App, BoxShadow, Div, FontWeight, Hsla, MouseButton, SharedString, Window, canvas,
    div, linear_color_stop, linear_gradient, point, prelude::*, px,
};
use kit::*;
use std::{
    f32::consts::{PI, TAU},
    sync::{Arc, Mutex},
};
use twilight_core::AppLocale;

/// What the console reads from the player, copied once per frame.
struct Play {
    pub present: bool,
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub buffering: bool,
    pub volume: f32,
    pub position: f64,
    pub duration: f64,
    pub spectrum: Vec<f32>,
}

/// Everything a page needs to print itself.
struct Ctx<'a> {
    pub h: &'a HifiPanelState,
    pub play: &'a Play,
    pub locale: AppLocale,
    pub actions: &'a ShellActions,
    pub p: Pal,
    pub mo: Mo,
    /// The page's entrance timeline.
    pub beat: Beat,
    /// Width of a card's content box.
    pub inner: f32,
    /// 1 while music plays, easing to 0 on pause; loops scale their speed by it.
    pub amp: f32,
}

impl Ctx<'_> {
    pub fn t(&self, zh: &'static str, en: &'static str) -> &'static str {
        tr(self.locale, zh, en)
    }
    pub fn en(&self) -> bool {
        self.locale == AppLocale::EnUs
    }
    pub fn send(&self, a: ShellAction) -> Act {
        send(self.actions, a)
    }
}

#[derive(IntoElement)]
pub(crate) struct Console {
    h: HifiPanelState,
    play: Play,
    locale: AppLocale,
    extensions: Vec<PlayerExtensionButton>,
    policy_ms: u32,
    bounds: ShellRect,
    actions: ShellActions,
    drag: Arc<Mutex<Option<(f32, f32)>>>,
    lyrics: Option<AnyView>,
    extras: Option<AnyView>,
}

impl Console {
    pub(crate) fn new(
        model: &ShellViewModel,
        bounds: ShellRect,
        actions: &ShellActions,
        interaction: &ShellInteractionState,
        lyrics: Option<AnyView>,
        extras: Option<AnyView>,
    ) -> Self {
        let pb = &model.playback;
        Self {
            h: model.hifi.clone(),
            play: Play {
                present: pb.track_id.is_some(),
                title: pb.title.clone(),
                artist: pb.artist.clone(),
                playing: pb.is_playing,
                buffering: pb.is_buffering,
                volume: pb.volume,
                position: pb.position_sec,
                duration: pb.duration_sec,
                spectrum: pb.spectrum.clone(),
            },
            locale: model.locale,
            extensions: model.player_extension_buttons.clone(),
            policy_ms: model.bar_motion_ms,
            bounds,
            actions: actions.clone(),
            drag: interaction.hifi_resize_drag.clone(),
            lyrics,
            extras,
        }
    }
}

const TABS: [(&str, HifiPanelTab, &str, &str, usize); 5] = [
    ("hifi-tab-path", HifiPanelTab::SignalPath, "链路", "Path", 0),
    ("hifi-tab-output", HifiPanelTab::Output, "输出", "Output", 1),
    ("hifi-tab-dsp", HifiPanelTab::Dsp, "音效", "DSP", 2),
    ("hifi-tab-tools", HifiPanelTab::Tools, "工具", "Tools", 3),
    ("hifi-tab-lyrics", HifiPanelTab::Lyrics, "歌词", "Lyrics", 4),
];

impl RenderOnce for Console {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let motion = crate::control_transition::animation_enabled(w, cx);
        let mo = Mo::entrance("hifi-nova-motion", motion, w, cx);
        let cover = self.h.use_cover_theme.then_some(self.h.cover_color).flatten();
        let p = Pal::new(cover, &mo, w, cx);
        let width = self.bounds.width;
        let header = width - 32.;

        let alive = self.play.present && self.play.playing && !self.play.buffering;
        let amp = glide("hifi-nova-amp", if alive { 1. } else { 0. }, 0.9, &mo, w, cx);
        let hero = hero(&self.h, &self.play, self.locale, &p, &mo, amp, header, w, cx);
        let tabs = tab_bar(self.h.active_tab, self.locale, &self.actions, &p, &mo, header, w, cx);

        let index = TABS.iter().position(|t| t.1 == self.h.active_tab).unwrap_or(0);
        let since = run("hifi-nova-page", signature(index), w, cx);
        let ctx = Ctx {
            h: &self.h,
            play: &self.play,
            locale: self.locale,
            actions: &self.actions,
            p,
            mo: mo.clone(),
            beat: mo.beat(Some(since)),
            inner: width - 32. - 32.,
            amp,
        };
        let blocks: Vec<AnyElement> = match self.h.active_tab {
            HifiPanelTab::SignalPath => path::page(&ctx, w, cx),
            HifiPanelTab::Output => output::page(&ctx, self.extras, w, cx),
            HifiPanelTab::Dsp => dsp::page(&ctx, w, cx),
            HifiPanelTab::Tools => tools::page(&ctx, w, cx),
            HifiPanelTab::Lyrics => vec![lyrics_page(&ctx, self.lyrics)],
        };
        let body = div().w_full().flex().flex_col().gap(px(twilight_ui::nova::space(12.))).children(
            blocks
                .into_iter()
                .enumerate()
                .map(|(i, b)| rise(div().w_full().child(b), stagger(&ctx.beat, i), 18.)),
        );
        let extensions = (!self.extensions.is_empty()).then(|| extensions_card(&ctx, &self.extensions, w, cx));

        let scroll = div()
            .id("hifi-right-scroll")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .px(px(16.))
            .pt(px(14.))
            .pb(px(28.))
            .child(crate::drawer_motion::ConsoleSections {
                tab: self.h.active_tab,
                body: body.into_any_element(),
                policy_ms: self.policy_ms,
            })
            .children(extensions.map(|e| div().w_full().mt(px(twilight_ui::nova::space(12.))).child(e)));

        let contents = div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .on_children_prepainted(|b, _, cx| {
                if let Some(r) = b.first() {
                    twilight_ui::audit::record("hifi-contents".into(), vec![*r], cx)
                }
            })
            .child(scroll)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px(14.))
                    .bg(linear_gradient(180., linear_color_stop(p.page, 0.), linear_color_stop(p.page.opacity(0.), 1.))),
            );

        let handle = resize_handle(self.drag.clone(), width, &p, &mo, w, cx);
        let mut panel = div()
            .id("player-hifi-panel")
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .relative()
            .flex()
            .flex_col()
            .w(px(width))
            .h(px(self.bounds.height))
            .bg(twilight_ui::nova::page_paper(p.page, w, cx))
            .overflow_hidden()
            .shadow(vec![BoxShadow {
                color: gpui::black().opacity(if p.dark { 0.42 } else { 0.09 }),
                offset: point(px(-10.), px(0.)),
                blur_radius: px(36.),
                spread_radius: px(0.),
                inset: false,
            }])
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(twilight_ui::nova::space(12.)))
                    .px(px(16.))
                    .pt(px(16.))
                    .flex_shrink_0()
                    .child(hero)
                    .child(tabs),
            )
            .child(contents)
            .child(handle);
        panel.style().corner_radii = crate::metrics::ShellCornerRadii {
            top_left: 24.,
            top_right: 0.,
            bottom_right: 0.,
            bottom_left: 0.,
        }
        .to_gpui_refinement();
        mo.schedule(w);
        panel
    }
}

/// The left edge drags the console wider or narrower; a short bar surfaces on hover.
fn resize_handle(
    drag: Arc<Mutex<Option<(f32, f32)>>>,
    start: f32,
    p: &Pal,
    mo: &Mo,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let (over, hv) = hover("hifi-nova-resize-hover", mo, w, cx);
    div()
        .id("hifi-resize-handle")
        .absolute()
        .top_0()
        .bottom_0()
        .left_0()
        .w(px(8.))
        .cursor_ew_resize()
        .on_hover(track_hover(&over))
        .on_mouse_down(MouseButton::Left, move |ev, _, cx| {
            cx.stop_propagation();
            *drag.lock().unwrap_or_else(|e| e.into_inner()) = Some((ev.position.x.as_f32(), start));
        })
        .child(
            div()
                .absolute()
                .left(px(3.))
                .top(gpui::relative(0.5))
                .mt(px(-24. - 6. * hv))
                .w(px(3.))
                .h(px(48. + 12. * hv))
                .rounded_full()
                .bg(p.accent.opacity(0.85 * hv)),
        )
        .into_any_element()
}

// ---------------------------------------------------------------------------------------------
// Hero
// ---------------------------------------------------------------------------------------------

fn tier_label(locale: AppLocale, tier: &str) -> Option<&'static str> {
    let en = locale == AppLocale::EnUs;
    Some(match tier {
        "DSD" => "DSD",
        "HI-RES" => if en { "Hi-Res" } else { "高解析" },
        "LOSSLESS" => if en { "Lossless" } else { "无损" },
        "HIGH" => if en { "High" } else { "高品质" },
        "LOSSY" => if en { "Lossy" } else { "有损" },
        "STANDARD" => if en { "Standard" } else { "标准" },
        _ => return None,
    })
}

/// The decoder card: a deep field in the cover's hue, the sample rate printed large, and a
/// halftone that ripples out of a slowly turning ring while music plays.
#[allow(clippy::too_many_arguments)]
fn hero(
    h: &HifiPanelState,
    play: &Play,
    locale: AppLocale,
    p: &Pal,
    mo: &Mo,
    amp: f32,
    width: f32,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let en = locale == AppLocale::EnUs;
    // The card's loops run at the look's pace, and hold still when it turns ambient motion off;
    // the sonar still sweeps while buffering.
    let amb = if twilight_ui::nova::ambient() { amp * twilight_ui::nova::pace() } else { 0. };
    let wave = drive("hifi-nova-wave", 0.1 * amb, mo, w, cx);
    let ripple = drive("hifi-nova-ripple", 2.1 * amb, mo, w, cx);
    let spin = drive("hifi-nova-spin", 0.42 * amb, mo, w, cx);
    let sonar = drive("hifi-nova-sonar", 0.62 * amb.max(if play.buffering { 0.6 } else { 0. }), mo, w, cx);
    let opened = mo.beat(Some(run("hifi-nova-hero", 0, w, cx)));

    let khz = h.sample_rate_hz as f32 / 1000.;
    let shown = glide("hifi-nova-khz", khz, 0.7, mo, w, cx) * expo(opened.lin(0.08, 1.1).powf(0.7));
    let number = if h.sample_rate_hz >= 1000 { format!("{shown:.1}") } else { "--.-".into() };
    let size = twilight_ui::nova::title((width * 0.17).clamp(52., 76.));

    let status = if !play.present {
        tr(locale, "等待信号", "Waiting for signal")
    } else if play.buffering {
        tr(locale, "正在缓冲", "Buffering")
    } else if play.playing {
        tr(locale, "正在解码", "Decoding")
    } else {
        tr(locale, "已暂停", "Paused")
    };
    let caption = if !play.present {
        tr(locale, "播放任意歌曲，这里会实时显示解码信息", "Play anything to see it decoded here").to_owned()
    } else if play.artist.is_empty() {
        play.title.clone()
    } else {
        format!("{} — {}", play.title, play.artist)
    };

    let mut tags: Vec<(String, bool)> = vec![];
    if !h.codec.is_empty() {
        tags.push((h.codec.clone(), false));
    }
    if h.bit_depth > 0 {
        tags.push((format!("{} bit", h.bit_depth), false));
    }
    if h.bitrate_kbps > 0 {
        tags.push((format!("{} kbps", h.bitrate_kbps), false));
    }
    if let Some(t) = tier_label(locale, &h.source_tier) {
        tags.push((t.to_owned(), true));
    }
    let tag_row = div().flex().flex_wrap().gap(px(6.)).children(tags.into_iter().enumerate().map(|(i, (t, solid))| {
        let k = opened.out(0.3 + i as f32 * 0.06, 0.6);
        let chip = div()
            .h(px(26.))
            .px(px(11.))
            .flex()
            .items_center()
            .rounded_full()
            .bg(if solid { p.glow } else { p.hero_ink.opacity(0.13) })
            .text_color(if solid { p.hero } else { p.hero_ink })
            .child(figure(12., FontWeight::SEMIBOLD).child(t));
        rise(chip, k, 8.)
    }));
    let source = (!h.source_label.is_empty()).then(|| {
        div()
            .flex_shrink_0()
            .h(px(26.))
            .px(px(11.))
            .flex()
            .items_center()
            .rounded_full()
            .border_1()
            .border_color(p.hero_ink.opacity(0.28))
            .text_color(p.hero_ink.opacity(0.86))
            .child(hei(12., FontWeight::MEDIUM).whitespace_nowrap().child(h.source_label.clone()))
    });

    let (glow, ink, hero_bg) = (p.glow, p.hero_ink, p.hero);
    let spectrum = play.spectrum.clone();
    let field = canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let (bw, bh) = (b.size.width.as_f32(), b.size.height.as_f32());
            halftone(w, o, bw, bh, amp, wave, ripple, &spectrum, glow);
            // The ring: a disc, a dashed orbit and one travelling dot.
            let (rx, ry, rr) = (bw - 58., 58., 34.);
            dot(w, o, (rx, ry), rr - 9., mix(hero_bg, glow, 0.16 + 0.08 * amp));
            for n in 0..18 {
                let a0 = spin + n as f32 / 18. * TAU;
                stroke_line(w, o, &arc_pts(rx, ry, rr, a0, a0 + TAU / 40.), false, 1.6, glow.opacity(0.55));
            }
            let a = spin * 2.3 - PI / 2.;
            dot(w, o, (rx + rr * a.cos(), ry + rr * a.sin()), 3.6, ink);
            dot(w, o, (rx, ry), 3.2 + 1.2 * amp * (ripple * 0.5).sin().abs(), ink.opacity(0.9));
        },
    )
    .absolute()
    .inset_0()
    .size_full();

    let pulse = canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let c = (b.size.width.as_f32() / 2., b.size.height.as_f32() / 2.);
            let s = sonar.fract();
            if sonar > 0. {
                stroke_line(w, o, &circle_pts(c.0, c.1, 4. + 7. * s, 40), true, 1.4, glow.opacity((1. - s) * 0.8));
            }
            dot(w, o, c, 3.8, glow);
        },
    )
    .w(px(22.))
    .h(px(22.))
    .flex_shrink_0();

    let card = div()
        .relative()
        .w_full()
        .rounded(twilight_ui::nova::rad(28.))
        .bg(p.hero)
        .overflow_hidden()
        .child(field)
        .child(
            div()
                .relative()
                .flex()
                .flex_col()
                .gap(px(14.))
                .p(px(20.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .ml(px(-4.))
                        .child(pulse)
                        .child(hei(13., FontWeight::SEMIBOLD).text_color(p.hero_ink.opacity(0.9)).child(status)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(
                            div()
                                .flex()
                                .items_baseline()
                                .gap(px(7.))
                                .child(figure(size, FontWeight::BOLD).text_color(p.hero_ink).child(number))
                                .child(hei(16., FontWeight::SEMIBOLD).text_color(p.glow).child("kHz")),
                        )
                        .child(
                            hei(13., FontWeight::MEDIUM)
                                .text_color(p.hero_ink.opacity(0.7))
                                .max_w(px((width - 150.).max(160.)))
                                .truncate()
                                .child(caption),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_end()
                        .justify_between()
                        .gap(px(10.))
                        .child(tag_row.flex_1().min_w_0())
                        .children(source),
                ),
        );
    let _ = en;
    let k = opened.out(0., 0.7);
    posed(card.opacity(0.4 + 0.6 * k), 0.97 + 0.03 * k, 0., 10. * (1. - k))
}

/// A field of dots, weighted to the right. While music plays a soft band sweeps across, rings
/// ripple out of the orbit and the spectrum lifts the lower rows into a dot-matrix meter.
#[allow(clippy::too_many_arguments)]
fn halftone(
    w: &mut Window,
    o: (f32, f32),
    bw: f32,
    bh: f32,
    amp: f32,
    wave: f32,
    ripple: f32,
    spectrum: &[f32],
    glow: Hsla,
) {
    if !twilight_ui::nova::halftone() {
        return;
    }
    let gap = twilight_ui::nova::pitch(11.);
    let (cols, rows) = ((bw / gap).ceil() as i32 + 1, (bh / gap).ceil() as i32 + 1);
    let centre = (bw - 58., 58.);
    let band = (wave.fract() * 1.7) - 0.35;
    let (mut dim, mut lit): (Vec<Pts>, Vec<Pts>) = (vec![], vec![]);
    let maxr = twilight_ui::nova::dot(gap * 0.36);
    for r in 0..rows {
        for c in 0..cols {
            let x = c as f32 * gap + if r % 2 == 1 { gap / 2. } else { 0. };
            let y = r as f32 * gap + 4.;
            let (u, v) = (x / bw, y / bh);
            let base = ((u - 0.34) / 0.66).clamp(0., 1.).powf(1.6) * (0.35 + 0.65 * v);
            let sweep = (-(u - band).powi(2) / 0.018).exp() * amp * (0.3 + 0.7 * base.sqrt());
            let d = ((x - centre.0).powi(2) + (y - centre.1).powi(2)).sqrt();
            let ring = ((d * 0.085 - ripple).sin() * 0.5 + 0.5).powi(3) * amp * (-d / 170.).exp();
            let spec = if spectrum.is_empty() || u < 0.3 {
                0.
            } else {
                let i = (((u - 0.3) / 0.7) * spectrum.len() as f32) as usize;
                let s = spectrum[i.min(spectrum.len() - 1)].clamp(0., 1.);
                if 1. - v < s * 0.85 { 0.55 * amp * base.sqrt() } else { 0. }
            };
            let k = (base * 0.62 + sweep * 0.5 + ring * 0.55 + spec).clamp(0., 1.);
            let rad = maxr * k;
            if rad < 0.45 || !clear_of_corners(x, y, rad, bw, bh, 28.) {
                continue;
            }
            let n = if rad < 2.2 { 8 } else { 12 };
            let poly = circle_pts(x, y, rad, n);
            if sweep + ring + spec > 0.42 { lit.push(poly) } else { dim.push(poly) }
        }
    }
    fill_polys(w, o, &dim, glow.opacity(0.22));
    fill_polys(w, o, &lit, glow.opacity(0.58));
}

// ---------------------------------------------------------------------------------------------
// Tabs
// ---------------------------------------------------------------------------------------------

/// Five sections in a field-coloured track. The accent puck travels like a drop: its leading
/// edge arrives first and the tail catches up.
#[allow(clippy::too_many_arguments)]
fn tab_bar(
    active: HifiPanelTab,
    locale: AppLocale,
    actions: &ShellActions,
    p: &Pal,
    mo: &Mo,
    width: f32,
    w: &mut Window,
    cx: &mut App,
) -> Div {
    let en = locale == AppLocale::EnUs;
    let index = TABS.iter().position(|t| t.1 == active).unwrap_or(0) as f32;
    let gear_side = 46.;
    let bar = (width - gear_side - 8.).max(220.);
    let step = (bar - 8.) / 5.;
    let lead = glide("hifi-nova-puck-lead", index, 0.3, mo, w, cx);
    let tail = glide("hifi-nova-puck-tail", index, 0.52, mo, w, cx);
    let (a, b) = (lead.min(tail), lead.max(tail));
    let glyphs = step >= if en { 80. } else { 64. };
    let accent = p.accent;
    let mut track = div()
        .relative()
        .flex()
        .w(px(bar))
        .h(px(46.))
        .p(px(4.))
        .rounded_full()
        .bg(p.field)
        .child(
            div()
                .absolute()
                .top(px(4.))
                .bottom(px(4.))
                .left(px(4. + a * step))
                .w(px((b - a + 1.) * step))
                .rounded_full()
                .bg(p.accent),
        );
    for (i, (id, tab, zh, en_label, kind)) in TABS.into_iter().enumerate() {
        let label = if en { en_label } else { zh };
        let on = tab == active;
        let cover = ((b + 1.).min(i as f32 + 1.) - a.max(i as f32)).clamp(0., 1.);
        let (over, hv) = hover(format!("{id}-nova-hover"), mo, w, cx);
        let hv = hv * (1. - cover);
        let fg = mix(mix(p.soft, p.ink, hv), p.on, cover);
        let act = actions.clone();
        track = track.child(
            div()
                .on_children_prepainted(audit(id))
                .id(id)
                .role(gpui::Role::Tab)
                .aria_label(label.to_owned())
                .aria_selected(on)
                .focusable()
                .tab_stop(true)
                .relative()
                .flex_1()
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(6.))
                .rounded_full()
                .cursor_pointer()
                .focus_visible(move |s| s.shadow(ring(accent)))
                .on_hover(track_hover(&over))
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    act.dispatch(&ShellAction::SelectHifiTab(tab));
                })
                .when(glyphs, |d| d.child(posed(mark(kind, fg, 9.), 1. + 0.25 * hv, 0., 0.)))
                .child(hei(13.5, FontWeight::SEMIBOLD).text_color(fg).whitespace_nowrap().child(label)),
        );
    }
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .w_full()
        .child(track)
        .child(settings_button(locale, actions, p, mo, gear_side, w, cx))
}

/// Opens the playback settings on press, like the classic rail; Enter and Space work too.
fn settings_button(
    locale: AppLocale,
    actions: &ShellActions,
    p: &Pal,
    mo: &Mo,
    side: f32,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let (over, hv) = hover("hifi-rail-settings-nova-hover", mo, w, cx);
    let (down, key) = (actions.clone(), actions.clone());
    let accent = p.accent;
    let label = tr(locale, "播放设置", "Settings");
    let el = div()
        .on_children_prepainted(audit("hifi-rail-settings"))
        .id("hifi-rail-settings")
        .role(gpui::Role::Button)
        .aria_label(label)
        .focusable()
        .tab_stop(true)
        .flex_shrink_0()
        .size(px(side))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(mix(p.field, p.wash, hv))
        .cursor_pointer()
        .focus_visible(move |s| s.shadow(ring(accent)))
        .on_hover(track_hover(&over))
        .tooltip(move |_, cx| {
            cx.new(|_| Hint { text: label.into(), bg: hex(0x1d1d21), fg: hex(0xf6f5f1) }).into()
        })
        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
            cx.stop_propagation();
            down.dispatch(&ShellAction::OpenPlaybackSettings);
        })
        .on_click(move |e, _, cx| {
            if e.is_keyboard() {
                cx.stop_propagation();
                key.dispatch(&ShellAction::OpenPlaybackSettings);
            }
        })
        .child(gear(mix(p.soft, p.accent, hv), 20., hv * PI / 4.));
    posed(el, 1. + 0.05 * hv, 0., 0.)
}

// ---------------------------------------------------------------------------------------------
// Lyrics and extensions
// ---------------------------------------------------------------------------------------------

fn lyrics_page(c: &Ctx, lyrics: Option<AnyView>) -> AnyElement {
    if let Some(view) = lyrics {
        return div().w_full().child(view).into_any_element();
    }
    let p = &c.p;
    card(p)
        .items_center()
        .py(px(40.))
        .gap(px(12.))
        .child(
            div()
                .size(px(64.))
                .rounded_full()
                .bg(p.wash)
                .flex()
                .items_center()
                .justify_center()
                .child(mark(4, p.accent, 22.)),
        )
        .child(hei(16., FontWeight::BOLD).text_color(p.ink).child(c.t("当前没有播放歌曲", "No track playing")))
        .child(note(c.t("开始播放后，歌词会在这里随音乐滚动。", "Lyrics scroll here once music plays."), p.mute))
        .into_any_element()
}

fn extensions_card(c: &Ctx, items: &[PlayerExtensionButton], w: &mut Window, cx: &mut App) -> AnyElement {
    let p = &c.p;
    let mut list = div().flex().flex_col().gap(px(4.));
    for item in items {
        let id = format!("player-extension-{}-{}", item.plugin_id, item.contribution_id);
        let (over, hv) = hover(format!("{id}-nova-hover"), &c.mo, w, cx);
        let act = c.send(ShellAction::RunPlayerExtension {
            plugin_id: item.plugin_id.clone(),
            contribution_id: item.contribution_id.clone(),
        });
        let accent = p.accent;
        list = list.child(
            press(
                SharedString::from(id),
                item.title.clone(),
                true,
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .px(px(14.))
                    .py(px(12.))
                    .rounded(twilight_ui::nova::rad(18.))
                    .bg(mix(p.field, p.hover_field(), hv))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(hei(14., FontWeight::SEMIBOLD).text_color(p.ink).truncate().child(item.title.clone()))
                            .when(!item.description.is_empty(), |d| {
                                d.child(note(item.description.clone(), p.mute))
                            }),
                    )
                    .child(posed(
                        arrow(mix(p.mute, p.accent, hv), 1.6).w(px(16.)).h(px(10.)).flex_shrink_0(),
                        1.,
                        4. * hv,
                        0.,
                    )),
                act,
            )
            .focus_visible(move |s| s.shadow(ring(accent)))
            .on_hover(track_hover(&over)),
        );
    }
    card(p)
        .child(head(3, c.t("扩展插件", "Extensions"), Some(meta(format!("{}", items.len()), p)), p))
        .child(list)
        .into_any_element()
}
