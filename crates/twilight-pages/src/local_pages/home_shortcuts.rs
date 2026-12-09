//! LocalDashboard library shortcuts: typography, responsive rows and native button input.
use super::*;
use twilight_ui::native_style_scope::NativeStyleElement as _;
use crate::home_text::TrackedText;
use gpui::{Bounds, FocusHandle, Role, canvas, quad, size};
use std::time::Instant;
use twilight_ui::theme_cx::CubicBezier;

struct HoverMotion {
    focus: FocusHandle,
    hovered: bool,
    start: Instant,
    from: f32,
    from_shift: f32,
    target: f32,
}
impl HoverMotion {
    fn progress(&mut self, target: f32, animate: bool) -> (f32, f32, bool) {
        let t = (self.start.elapsed().as_secs_f32() / 0.160).min(1.);
        let ease = CubicBezier {
            x1: 0.25,
            y1: 0.1,
            x2: 0.25,
            y2: 1.,
        };
        let soft = CubicBezier {
            x1: 0.22,
            y1: 1.,
            x2: 0.36,
            y2: 1.,
        };
        let color = self.from + (self.target - self.from) * ease.sample(t);
        let shift = self.from_shift + (self.target - self.from_shift) * soft.sample(t);
        if target != self.target {
            self.from = color;
            self.from_shift = shift;
            self.target = target;
            self.start = Instant::now();
        }
        if !animate {
            self.from = target;
            self.from_shift = target;
            self.target = target;
            return (target, target, false);
        }
        (color, shift, t < 1. || (color - target).abs() > 0.001)
    }
}

fn interpolate(a: gpui::Hsla, b: gpui::Hsla, t: f32) -> gpui::Hsla {
    let a: gpui::Rgba = a.into();
    let b: gpui::Rgba = b.into();
    gpui::Rgba {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
    .into()
}

fn grouped_count(value: usize) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn glyph(code: char, side: f32, color: gpui::Hsla) -> gpui::Div {
    div()
        .size(px(side))
        .flex_shrink_0()
        .font_family("Phosphor")
        .font_weight(FontWeight::NORMAL)
        .text_size(px(side))
        .line_height(px(side))
        .text_color(color)
        .child(code.to_string())
}

pub(super) fn render(
    h: &HomeRenderCtx<'_>,
    content_width: f32,
    motion: bool,
    window: &mut Window,
    cx: &mut Context<LocalPagesView>,
) -> AnyElement {
    let theme =
        ActiveThemeState::for_window(window, cx).unwrap_or_else(|| cx.global::<ActiveThemeState>());
    let body = theme
        .tokens
        .length("typography.bodySize", h.viewport_width)
        .as_f32();
    let display = theme.tokens.fonts("typography.display").first().cloned();
    let hover_bg = theme.tokens.color("surface.hover");
    let ink = h.home_ink;
    let accent = h.home_accent;
    let muted = h.home_muted;
    let stacked = content_width <= 44. * body;
    let small = content_width <= 520.;
    let count_size = (if small { 20. } else { 22. }) * body / 14.;
    let label_size = (if small { 11.5 } else { 12. }) * body / 14.;
    let padding = (content_width * 0.028).clamp(20., 36.);
    let duration = if h.locale.is_en() {
        format!(
            "Tracks · {}",
            format_library_duration_for(h.m.total_library_duration_sec, h.locale)
        )
    } else {
        format!(
            "首歌曲 · 共 {}",
            format_library_duration(h.m.total_library_duration_sec)
        )
    };
    let rows = [
        (
            "fig-tracks",
            '\u{e340}',
            h.track_count,
            duration,
            h.act_songs.clone(),
            SongListDisplayMode::Table,
        ),
        (
            "fig-albums",
            '\u{ecac}',
            h.album_count,
            l(h.locale, "张专辑", "Albums").into(),
            h.act_albums.clone(),
            SongListDisplayMode::AlbumGrid,
        ),
        (
            "fig-artists",
            '\u{e75c}',
            h.artist_count,
            l(h.locale, "位艺术家", "Artists").into(),
            h.act_artists.clone(),
            SongListDisplayMode::ArtistGrid,
        ),
    ];
    let mut grid = div()
        .w_full()
        .grid()
        .grid_cols(if stacked { 1 } else { 3 })
        .gap(px(if stacked { 8. } else { 14. }));
    for (id, icon, count, label, actions, mode) in rows {
        let state = window.use_keyed_state(format!("{id}-interaction"), cx, |_, cx| HoverMotion {
            focus: cx.focus_handle().tab_stop(true),
            hovered: false,
            start: Instant::now(),
            from: 0.,
            from_shift: 0.,
            target: 0.,
        });
        let focus = state.read(cx).focus.clone();
        let keyboard = focus.is_focused(window) && window.last_input_was_keyboard();
        let hovered = state.read(cx).hovered
            && !window.last_input_was_touch()
            && !window.last_input_was_keyboard();
        let animate = motion && !cx.reduce_motion() && !keyboard;
        let (fade, shift, moving) = state.update(cx, |s, _| {
            s.progress(if hovered { 1. } else { 0. }, animate)
        });
        if moving {
            window.request_animation_frame();
        }
        let border = interpolate(h.home_line, ink.opacity(0.16), fade);
        let arrow_color = if keyboard {
            ink
        } else {
            interpolate(muted, ink, fade)
        };
        let accessible = format!("{} {label}", grouped_count(count));
        let audit_id = id.to_owned();
        let audit_focus = focus.clone();
        let card = div().relative().min_w(px(0.)).w_full().flex().items_center().gap(px(14.))
            .px(px(padding)).py(px(18.)).border_1().border_color(if hovered || moving {border} else {h.home_line})
            .rounded(px(16.)).bg(if hovered {h.home_card.blend(hover_bg)} else {h.home_card})
            .text_color(ink)
            .child(canvas(move |bounds, w, cx| {
                let border_box = Bounds::new(bounds.origin - point(px(1.),px(1.)),bounds.size + size(px(2.),px(2.)));
                twilight_ui::audit::record(audit_id.clone(),vec![border_box],cx);
                if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some() {
                    let audit=cx.global_mut::<twilight_ui::audit::NativeUiAudit>();
                    audit.values.insert(audit_id.clone(),serde_json::json!({"focused":audit_focus.is_focused(w),"hovered":hovered,"shift":shift,"count":count,"stacked":stacked,"countSize":count_size,"labelSize":label_size}).to_string());
                }
                border_box
            }, {
                let focus=focus.clone();
                move |_, bounds: Bounds<gpui::Pixels>, w, _| {
                    if focus.is_focused(w) && w.last_input_was_keyboard() {
                        let outer=Bounds::new(bounds.origin-point(px(6.),px(6.)),bounds.size+size(px(12.),px(12.)));
                        w.paint_quad(quad(outer,px(22.),gpui::transparent_black(),px(2.),accent,Default::default()));
                    }
                }
            }).absolute().inset_0().size_full())
            .child(glyph(icon,22.*body/14.,accent).css_scope("i", &["ph","figure-icon"]).css_attribute(home_css::COMPONENT,""))
            .child(div().min_w(px(0.)).flex().flex_col().gap(px(2.))
                .child(div().text_size(px(count_size)).line_height(px(count_size*1.25)).font_weight(FontWeight(650.))
                    .font_features(gpui::FontFeatures(Arc::new(["kern","liga","calt","ss01","tnum"].into_iter().map(|s|(s.to_owned(),1)).collect())))
                    .when_some(display.clone(),|d,f|d.font_family(f))
                    .child(TrackedText::new(format!("{id}-count"),grouped_count(count)).tracking(px(-0.03*count_size)).css_tracking())
                    .css_scope("strong", &[]).css_attribute(home_css::COMPONENT,""))
                .child(div().text_size(px(label_size)).line_height(px(label_size*1.5)).font_weight(FontWeight::NORMAL)
                    .text_color(muted).text_ellipsis().child(label).css_scope("span", &[]).css_attribute(home_css::COMPONENT,""))
                .css_scope("span", &["figure-copy"]).css_attribute(home_css::COMPONENT,""))
            .child({
                let side=12.*body/14.;let offset=if animate {2.*shift} else {0.};
                canvas(move |bounds,w,_| {
                    let mut style=w.text_style();style.font_family="Phosphor".into();style.font_weight=FontWeight::NORMAL;style.color=arrow_color;
                    let text:SharedString="\u{e092}".into();
                    let line=w.text_system().shape_line(text.clone(),px(side),&[style.to_run(text.len())],None);
                    (bounds,line)
                },move |_,(bounds,line),w,cx| {
                    let _=line.paint(bounds.origin+point(px(offset),px(-offset)),px(side),gpui::TextAlign::Left,None,w,cx);
                }).ml_auto().flex_shrink_0().size(px(side))
            })
            .id(id).role(Role::Button).aria_label(accessible).track_focus(&focus).tab_stop(true)
            .cursor_pointer().on_hover(move |hover,w,cx| {
                state.update(cx,|s,_|s.hovered=*hover);w.refresh();
            })
            .on_click(move |_,_,_| {
                actions.dispatch(&LocalPagesAction::NavigateRoute(LocalPageRoute::SongList));
                actions.dispatch(&LocalPagesAction::SetDisplayMode(mode));
            });
        grid = grid.child(card.css_scope("button", &["figure"]).css_attribute(home_css::COMPONENT,"")
            .prepare(move|element,semantic,_,_|{semantic.state.hover=hovered;semantic.state.focus=keyboard;semantic.state.focus_visible=keyboard;element}));
    }
    grid.css_scope("section", &["figures"]).css_attribute(home_css::COMPONENT,"").into_any_element()
}
