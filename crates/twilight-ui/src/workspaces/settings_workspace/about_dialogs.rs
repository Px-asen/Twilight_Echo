use super::*;
use crate::control_clock::{Timing, Tween};
use gpui::{AnyElement, Entity, FocusHandle, linear_color_stop, linear_gradient};
use std::time::Instant;

fn hover_surface(
    element: gpui::Div,
    id: String,
    link: bool,
    pal: &WorkspacePalette,
    w: &mut Window,
    cx: &mut App,
) -> gpui::Stateful<gpui::Div> {
    let state = w.use_keyed_state(format!("{id}-hover"), cx, |_, _| {
        (
            false,
            Tween::new(0f32, Instant::now()),
            Tween::new(0f32, Instant::now()),
        )
    });
    let tier = crate::control_clock::policy(w, cx);
    let full = tier > 120;
    let now = Instant::now();
    let (position, color, moving) = state.update(cx, |s, _| {
        let target = if s.0 { 1. } else { 0. };
        let timing = |duration, soft| Timing {
            duration,
            curve: crate::parse_css_easing(if soft {
                "cubic-bezier(.22,1,.36,1)"
            } else {
                "ease"
            }),
            ..Default::default()
        };
        let mix = |a, b, t| a + (b - a) * t;
        let (y, a) = s.1.sample(
            target,
            timing(if full { 0.16 } else { 0. }, !link),
            now,
            mix,
        );
        let (color, b) = s.2.sample(
            target,
            timing(
                if full {
                    0.16
                } else if link && tier == 120 {
                    0.12
                } else {
                    0.
                },
                link && tier == 120,
            ),
            now,
            mix,
        );
        (y, color, a || b)
    });
    if moving {
        w.request_animation_frame();
    }
    let base = if link {
        pal.primary.opacity(0.22)
    } else {
        pal.card_border
    }
    .to_rgb();
    let over = pal.primary.opacity(if link { 0.42 } else { 0.30 }).to_rgb();
    let mix = |a: f32, b: f32| a + (b - a) * color;
    let border = gpui::Rgba {
        r: mix(base.r, over.r),
        g: mix(base.g, over.g),
        b: mix(base.b, over.b),
        a: mix(base.a, over.a),
    };
    let audit_id = id.clone();
    element
        .on_children_prepainted(move |bounds, _, cx| {
            crate::audit::record(audit_id.clone(), bounds, cx);
            if cx.try_global::<crate::audit::NativeUiAudit>().is_some() {
                let a = cx.global_mut::<crate::audit::NativeUiAudit>();
                a.values.insert(
                    audit_id.clone(),
                    serde_json::json!({"position":position,"color":color}).to_string(),
                );
            }
        })
        .id(SharedString::from(id))
        .relative()
        .top(px(-position * if link { 1. } else { 2. }))
        .border_color(border)
        .when(link, |d| d.bg(pal.primary.opacity(0.08 + 0.05 * color)))
        .when(!link, |d| {
            d.shadow(vec![gpui::BoxShadow {
                color: Hsla::from(rgb(0x0f172a)).opacity(0.08 * color),
                offset: gpui::point(px(0.), px(10.)),
                blur_radius: px(24.),
                spread_radius: px(0.),
                inset: false,
            }])
        })
        .on_hover(move |hovered, w, cx| {
            state.update(cx, |s, _| s.0 = *hovered);
            w.refresh();
        })
}

fn symbol(name: &str, side: f32, radius: f32, ink: Hsla, bg: Hsla, icon: f32) -> gpui::Div {
    div()
        .size(px(side))
        .flex_shrink_0()
        .rounded(px(radius))
        .bg(bg)
        .flex()
        .items_center()
        .justify_center()
        .child(prime_icon(name, px(icon), ink))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render(
    kind: UpdatesModalKind,
    pal: &WorkspacePalette,
    state: Entity<UpdatesUiState>,
    close_focus: FocusHandle,
    action_focus: FocusHandle,
    open_support: impl Fn(&mut Window, &mut App) + 'static,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let locale = crate::ActiveLocaleState::current(cx);
    let vp = w.viewport_size();
    let narrow = vp.width.as_f32() <= 640.;
    let (preferred, title, subtitle, icon, tint, close) = match kind {
        UpdatesModalKind::Sponsor => (
            760.,
            crate::l(locale, "赞助作者", "Sponsor the Author"),
            String::new(),
            "heart-fill",
            0xf59e0b,
            crate::l(locale, "关闭赞助窗口", "Close sponsor dialog"),
        ),
        UpdatesModalKind::SponsorList => (
            600.,
            crate::l(locale, "赞助名单", "Sponsors"),
            if locale.is_en() {
                format!(
                    "Thanks to all {} supporters of Twilight Echo",
                    SPONSORS.len()
                )
            } else {
                format!("感谢 {} 位朋友支持 Twilight Echo", SPONSORS.len())
            },
            "users",
            0xf59e0b,
            crate::l(locale, "关闭赞助名单", "Close sponsors list"),
        ),
        UpdatesModalKind::QqGroup => (
            520.,
            crate::l(locale, "TwilightEcho 交流群", "TwilightEcho QQ Group"),
            if locale.is_en() {
                format!("Group ID: {QQ_GROUP_NUMBER}")
            } else {
                format!("群号：{QQ_GROUP_NUMBER}")
            },
            "comments",
            0xf59e0b,
            crate::l(locale, "关闭 Q 群二维码", "Close QQ group QR code"),
        ),
    };
    let width = (vp.width.as_f32() - if narrow { 32. } else { 56. }).min(preferred);
    let pad = if narrow { 18. } else { 24. };
    let accent = Hsla::from(rgb(tint));
    let subtle = if pal.is_dark {
        Hsla::from(rgb(0x121212))
    } else {
        Hsla::from(rgb(0xf6f7f9))
    };
    let token = |key: &str, fallback: Hsla| {
        crate::ActiveThemeState::for_window(w, cx)
            .and_then(|t| t.runtime.css_variables.get(key))
            .and_then(|v| crate::parse_css_color(v))
            .unwrap_or(fallback)
    };
    let subtle = token("--te-subtle-bg", subtle);
    let control_bg = token(
        "--te-settings-search-bg",
        if pal.is_dark {
            rgba(0xffffff0f).into()
        } else {
            rgb(0xeef0f3).into()
        },
    );
    let brand = token("--brand-600", pal.primary);
    let warning = token("--te-warning-500", rgb(0xd97706).into());
    let close_hover = w.use_keyed_state("about-close-hover", cx, |_, _| false);
    let close_ink = if *close_hover.read(cx) {
        pal.fg
    } else {
        pal.fg_muted
    };
    let header = div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(12.))
        .mb(px(18.))
        .child(symbol(icon, 46., 14., accent, accent.opacity(0.14), 18.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(
                    div()
                        .text_size(px(20.))
                        .line_height(px(25.))
                        .font_weight(FontWeight(650.))
                        .text_color(pal.fg)
                        .child(title),
                )
                .when(!subtitle.is_empty(), |e| {
                    e.child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(17.4))
                            .text_color(pal.fg_muted)
                            .child(subtitle),
                    )
                }),
        )
        .child(
            div()
                .on_children_prepainted(|bounds, _, cx| {
                    crate::audit::record("about-dialog-close".into(), bounds, cx)
                })
                .id("about-dialog-close")
                .role(gpui::Role::Button)
                .aria_label(close)
                .track_focus(&close_focus)
                .size(px(36.))
                .rounded_full()
                .border_1()
                .border_color(pal.card_border)
                .bg(control_bg)
                .cursor_pointer()
                .focus_visible(|s| s.border_color(pal.primary))
                .flex()
                .items_center()
                .justify_center()
                .on_hover(move |hovered, w, cx| {
                    close_hover.update(cx, |s, _| *s = *hovered);
                    w.refresh();
                })
                .on_click(move |_, w, cx| {
                    state.update(cx, |s, cx| s.dismiss(w, cx));
                    w.refresh();
                })
                .child(prime_icon("times", px(14.), close_ink)),
        );
    let scroll = w.use_keyed_state("about-project-scroll", cx, |_, _| gpui::ScrollHandle::new());
    let handle = scroll.read(cx).clone();
    let gutter = if handle.max_offset().y > px(0.) {
        10.
    } else {
        0.
    };
    let mut panel = div()
        .id("about-project-dialog-scroll")
        .w(px(width))
        .max_h(vp.height - px(if narrow { 32. } else { 56. }))
        .track_scroll(&handle)
        .overflow_y_scroll()
        .p(px(pad))
        .pr(px(pad + gutter))
        .rounded(px(if narrow { 20. } else { 24. }))
        .border_1()
        .border_color(pal.card_border)
        .bg(pal.card_bg)
        .shadow(vec![gpui::BoxShadow {
            color: rgba(0x0206176b).into(),
            offset: gpui::point(px(0.), px(32.)),
            blur_radius: px(100.),
            spread_radius: px(0.),
            inset: false,
        }])
        .text_color(pal.fg)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .flex()
        .flex_col()
        .child(header);
    match kind {
        UpdatesModalKind::SponsorList => {
            let mut grid = div()
                .w_full()
                .flex_shrink_0()
                .grid()
                .grid_cols(if narrow { 1 } else { 2 })
                .gap(px(10.));
            for (ix, (_, name)) in SPONSORS.iter().enumerate() {
                grid = grid.child(
                    hover_surface(
                        div()
                            .min_w_0()
                            .min_h(px(64.))
                            .rounded(px(15.))
                            .border_1()
                            .border_color(pal.card_border)
                            .bg(linear_gradient(
                                135.,
                                linear_color_stop(pal.card_bg.blend(pal.primary.opacity(0.09)), 0.),
                                linear_color_stop(subtle, 0.58),
                            ))
                            .px(px(13.))
                            .py(px(12.))
                            .flex()
                            .items_center()
                            .gap(px(10.)),
                        format!("about-sponsor-entry-{ix}"),
                        false,
                        pal,
                        w,
                        cx,
                    )
                    .child(
                        div()
                            .size(px(30.))
                            .flex_shrink_0()
                            .bg(pal.primary.opacity(0.12))
                            .rounded(px(10.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(brand)
                            .text_size(px(10.))
                            .font_weight(FontWeight::BOLD)
                            .child(format!("{:02}", ix + 1)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(14.))
                            .line_height(px(20.3))
                            .font_weight(FontWeight(650.))
                            .child(*name),
                    )
                    .child(symbol(
                        "heart-fill",
                        28.,
                        10.,
                        warning,
                        accent.opacity(0.12),
                        13.,
                    )),
                );
            }
            panel = panel.child(grid);
        }
        UpdatesModalKind::QqGroup => {
            let qr = embedded_image("updates-qq-qr", ImageFormat::Png, QQ_GROUP_QR_JPG, w, cx);
            let side = (width - 2. * (pad + 1.) - gutter).min(392.);
            // Shipped .jpg is a 1284×2283 PNG poster. Reserve its intrinsic aspect while decoding.
            let height = (side - 2.) * 2283. / 1284. + 2.;
            panel = panel
                .child(
                    div()
                        .mx_auto()
                        .mt(px(4.))
                        .w(px(side))
                        .flex_shrink_0()
                        .border_1()
                        .border_color(pal.card_border)
                        .rounded(px(18.))
                        .overflow_hidden()
                        .bg(rgb(0xffffff))
                        .h(px(height))
                        .child(
                            img(qr)
                                .size_full()
                                .object_fit(ObjectFit::Contain),
                        ),
                )
                .child(
                    div()
                        .mt(px(14.))
                        .text_center()
                        .text_size(px(12.))
                        .line_height(px(18.6))
                        .text_color(pal.fg_muted)
                        .child(crate::l(
                            locale,
                            "使用手机 QQ 扫描二维码加入群聊",
                            "Scan this QR code with mobile QQ to join the group",
                        )),
                );
        }
        UpdatesModalKind::Sponsor => {
            let alipay =
                embedded_image("updates-alipay-qr", ImageFormat::Jpeg, ALIPAY_QR_JPG, w, cx);
            let wechat =
                embedded_image("updates-wechat-qr", ImageFormat::Png, WECHAT_QR_PNG, w, cx);
            let card_inner = if narrow {
                width - 2. * (pad + 1.) - gutter - 30.
            } else {
                (width - 2. * (pad + 1.) - gutter - 14.) / 2. - 30.
            };
            let mut grid = div()
                .flex_shrink_0()
                .grid()
                .grid_cols(if narrow { 1 } else { 2 })
                .gap(px(14.));
            for (name, desc, icon, tint, source, aspect) in [
                (
                    crate::l(locale, "支付宝", "Alipay"),
                    crate::l(locale, "打开支付宝扫一扫", "Scan with Alipay"),
                    "wallet",
                    0x1677ff,
                    alipay,
                    1260. / 1890.,
                ),
                (
                    crate::l(locale, "微信支付", "WeChat Pay"),
                    crate::l(locale, "打开微信扫一扫", "Scan with WeChat"),
                    "qrcode",
                    0x07c160,
                    wechat,
                    1.,
                ),
            ] {
                let ink = Hsla::from(rgb(tint));
                // Size the image node as well as its white frame. A percentage height
                // on a GPUI image can resolve to its intrinsic size during grid measurement.
                let image_width = card_inner.min(card_inner * 1.25 * aspect);
                let image_height = image_width / aspect;
                grid = grid.child(
                    div()
                        .p(px(14.))
                        .rounded(px(18.))
                        .border_1()
                        .border_color(pal.card_border)
                        .bg(control_bg)
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(10.))
                                .child(symbol(icon, 34., 10., Hsla::white(), ink, 16.))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(3.))
                                        .child(
                                            div()
                                                .text_size(px(13.))
                                                .line_height(px(19.5))
                                                .font_weight(FontWeight(650.))
                                                .child(name),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.))
                                                .line_height(px(16.5))
                                                .text_color(pal.fg_muted)
                                                .child(desc),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .w_full()
                                .h(px(card_inner * 1.25))
                                .rounded(px(14.))
                                .overflow_hidden()
                                .bg(rgb(0xffffff))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    img(source)
                                        .w(px(image_width))
                                        .h(px(image_height))
                                        .object_fit(ObjectFit::Contain),
                                ),
                        ),
                );
            }
            panel = panel
                .child(
                    div()
                        .mb(px(16.))
                        .px(px(14.))
                        .py(px(13.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .rounded(px(14.))
                        .bg(accent.opacity(0.10))
                        .border_1()
                        .border_color(accent.opacity(0.28))
                        .text_size(px(13.))
                        .line_height(px(20.8))
                        .font_weight(FontWeight(550.))
                        .text_color(if pal.is_dark {
                            rgb(0xfde68a)
                        } else {
                            rgb(0xa16207)
                        })
                        .child(prime_icon(
                            "info-circle",
                            px(13.),
                            if pal.is_dark {
                                rgb(0xfde68a)
                            } else {
                                rgb(0xa16207)
                            },
                        ))
                        .child(crate::l(
                            locale,
                            "如需加入赞助名单，请联系作者。",
                            "Contact the author to be added to the sponsor list.",
                        )),
                )
                .child(
                    hover_surface(
                        div()
                            .mb(px(16.))
                            .min_h(px(70.))
                            .px(px(14.))
                            .py(px(12.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .rounded(px(16.))
                            .border_1(),
                        "about-open-afdian".into(),
                        true,
                        pal,
                        w,
                        cx,
                    )
                    .role(gpui::Role::Button)
                    .track_focus(&action_focus)
                    .cursor_pointer()
                    .on_click(move |_, w, cx| open_support(w, cx))
                    .child(symbol(
                        "external-link",
                        42.,
                        14.,
                        brand,
                        pal.primary.opacity(0.14),
                        18.,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(
                                div()
                                    .line_height(px(20.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(crate::l(locale, "前往爱发电", "Visit Afdian")),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .line_height(px(16.5))
                                    .text_color(pal.fg_muted)
                                    .child(crate::l(
                                        locale,
                                        "通过爱发电平台支持作者",
                                        "Support the author on Afdian",
                                    )),
                            ),
                    )
                    .child(prime_icon("angle-right", px(12.), pal.fg_muted)),
                )
                .child(grid);
        }
    }
    panel.into_any_element()
}
