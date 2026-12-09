use super::*;
fn color_var(cx: &App, key: &str, otherwise: Hsla) -> Hsla {
    cx.global::<ActiveThemeState>()
        .runtime
        .css_variables
        .get(key)
        .and_then(|v| twilight_ui::theme_cx::parse_css_color(v))
        .unwrap_or(otherwise)
}
pub(super) fn width(w: f32) -> f32 {
    (0.19 * w).clamp(168., 224.)
}
pub(super) fn group(w: f32) -> Div {
    let available = (w - 2. * (w * 0.08).clamp(24., 120.)).max(0.);
    row()
        .justify_center()
        .flex_wrap()
        .gap(px(18.))
        .w(px(available.min(3. * width(w) + 36.)))
}
pub(super) fn card(
    u: &Ui<'_>,
    id: &str,
    title: &str,
    desc: &str,
    name: &str,
    hot: bool,
    action: Action,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let selected = !u.m.flow.draft["usage"].is_null();
    let short = w.viewport_size().height.as_f32() <= 880.;
    let bg = if hot {
        u.accent.opacity(0.1)
    } else if u.dark {
        color(0x1e1e20).opacity(0.82)
    } else {
        color_var(cx, "--te-glass-bg", color(0xffffff).opacity(0.9))
    };
    let edge = if hot {
        u.accent
    } else if u.dark {
        color(0xffffff).opacity(0.09)
    } else {
        color_var(cx, "--te-glass-border", color(0xffffff).opacity(0.55))
    };
    let mut shadows = if u.dark {
        vec![shadow(color(0).opacity(0.42), 20., 70., 0.)]
    } else {
        cx.global::<ActiveThemeState>()
            .runtime
            .css_variables
            .get("--te-glass-shadow")
            .map(|v| twilight_ui::theme_cx::parse_css_shadows(v))
            .unwrap_or_else(|| vec![shadow(color(0x5646a0).opacity(0.16), 20., 70., 0.)])
    };
    if hot {
        shadows.push(shadow(u.accent.opacity(0.12), 0., 0., 4.));
        shadows.push(shadow(u.accent.opacity(0.22), 14., 44., 0.));
    }
    // CSS forbids an outset shadow from tinting the translucent interior.
    // Keep the existing default plane; the selected card has two extra accent shadows.
    let selected_shadows = if hot {
        Some(std::mem::take(&mut shadows))
    } else {
        None
    };
    let mut card = col()
        .relative()
        .w(px(width(u.width)))
        .flex_shrink_0()
        .items_center()
        .gap(px(10.))
        .pt(px(if short { 22. } else { 28. }))
        .pb(px(if short { 18. } else { 24. }))
        .px(px(if short { 18. } else { 20. }))
        .rounded(px(20.))
        .border_2()
        .border_color(edge)
        .bg(bg)
        .shadow(shadows)
        .child(glyph(name, 46., u.accent))
        .child(
            txt(title, 17., u.ink)
                .font_weight(FontWeight::SEMIBOLD)
                .line_height(px(28.05))
                .text_center(),
        )
        .child(
            txt(desc, 12.5, u.muted)
                .line_height(px(19.375))
                .text_center(),
        );
    if hot {
        card = card.child(
            div()
                .absolute()
                .top(px(10.))
                .right(px(10.))
                .size(px(24.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(u.accent)
                .shadow(vec![shadow(u.accent.opacity(0.4), 4., 12., 0.)])
                .child(glyph(
                    "check",
                    14.,
                    rgb(if u.dark { 0x16130c } else { 0xffffff }).into(),
                )),
        )
    }
    let button = u.action(
        id,
        title,
        action,
        true,
        gpui::Role::RadioButton,
        Some(hot),
        card,
        w,
        cx,
    );
    let surface = if let Some(shadows) = selected_shadows {
        div()
            .relative()
            .flex()
            .w(px(width(u.width)))
            .flex_shrink_0()
            .child(
                gpui::canvas(
                    |_, _, _| (),
                    move |bounds, _, w, _| {
                        w.paint_css_outset_shadows(bounds, px(20.).into(), &shadows)
                    },
                )
                .absolute()
                .inset_0(),
            )
            .child(button)
            .into_any_element()
    } else {
        button
    };
    u.rise.card(hot, selected, surface)
}
