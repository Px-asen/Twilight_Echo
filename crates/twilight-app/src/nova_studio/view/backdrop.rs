//! 背景与壁纸: the window background under Nova's paper, global or per page.

use super::*;
use crate::nova_studio::{effect_of, scope_pair, scope_pair_mut};
use twilight_theme::{AppBackgroundEffect, AppBackgroundKind, AppBackgroundPage};
use twilight_ui::icons::resolve_image_source;

const SCOPES: [(Option<AppBackgroundPage>, &str); 5] = [
    (None, "所有页面"),
    (Some(AppBackgroundPage::Local), "本地音乐"),
    (Some(AppBackgroundPage::Streaming), "在线音乐"),
    (Some(AppBackgroundPage::Settings), "设置"),
    (Some(AppBackgroundPage::Player), "播放页"),
];

/// A wallpaper filling its parent, panned and zoomed like the real backdrop, with the
/// brightness and dimming laid over it.
fn wallpaper(src: &str, fx: &AppBackgroundEffect) -> Div {
    let k = fx.scale.max(1.) as f32;
    let (ox, oy) = ((fx.position_x / 100.) as f32, (fx.position_y / 100.) as f32);
    let shade = if fx.brightness < 100. {
        hex(0x000000).opacity(((100. - fx.brightness) / 100. * 0.9) as f32)
    } else {
        white().opacity(((fx.brightness - 100.) / 100. * 0.7) as f32)
    };
    div()
        .absolute()
        .inset_0()
        .overflow_hidden()
        .child(
            gpui::img(resolve_image_source(src))
                .absolute()
                .w(gpui::relative(k))
                .h(gpui::relative(k))
                .left(gpui::relative(-(k - 1.) * ox))
                .top(gpui::relative(-(k - 1.) * oy))
                .object_fit(gpui::ObjectFit::Cover),
        )
        .child(div().absolute().inset_0().bg(shade))
        .child(div().absolute().inset_0().bg(hex(0x000000).opacity((fx.dim / 100.) as f32)))
}

impl NovaStudio {
    /// Where the scope's picture lives on disk, if it has one.
    fn wallpaper_src(&self, image: &str, cx: &App) -> Option<String> {
        if image.is_empty() {
            return None;
        }
        cx.global::<ActiveThemeState>()
            .native_asset_url(image)
            .filter(|u| !u.starts_with("background://") && !u.starts_with("app-background://"))
            .or_else(|| {
                self.runtime()
                    .and_then(|rt| crate::app_controller::background_assets::pref_path(rt, image))
                    .map(|p| p.to_string_lossy().into_owned())
            })
    }

    pub(super) fn backdrop(&mut self, p: &Pal, compact: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let scope = self.bg_scope;
        let (pair, follows) = scope_pair(&self.bg, scope);
        let pair = pair.clone();
        let fx = effect_of(&pair, p.dark);
        let src = (pair.kind == AppBackgroundKind::Image).then(|| self.wallpaper_src(&pair.image, cx)).flatten();
        let explicit_color = pair.kind == AppBackgroundKind::Color && (pair.customized == Some(true) || (scope.is_some() && !follows));

        // Which background is being edited.
        let scopes = self.segmented(
            "bg-scope",
            p,
            scope,
            &SCOPES,
            Rc::new(|s: &mut NovaStudio, v: Option<AppBackgroundPage>, cx: &mut Context<NovaStudio>| {
                s.bg_scope = v;
                if s.picker == Some(Swatch::Backdrop) {
                    s.picker = None;
                    s.picker_hsl = None;
                }
                s.hex_draft = None;
                cx.notify()
            }),
            cx,
        );
        let mut top = vec![div().w_full().px(px(16.)).py(px(14.)).flex().flex_wrap().gap(px(10.)).child(scopes).into_any_element()];
        if let Some(page) = scope {
            let note = match page {
                AppBackgroundPage::Player => "打开时跟随「所有页面」：那边的纯色不会盖住封面，图片会。关掉后单独给播放页设背景。",
                _ => "打开时这一页和「所有页面」用同一个背景。",
            };
            let follow = self.toggle(
                "bg-follow",
                p,
                follows,
                Rc::new(move |x: &mut Snap, v: bool| {
                    if v {
                        if let Some(o) = x.bg.pages.get_mut(&page) {
                            o.inherit = true;
                        }
                    } else {
                        scope_pair_mut(&mut x.bg, Some(page));
                    }
                }),
                cx,
            );
            top.push(row(p, "跟随所有页面", note, follow).into_any_element());
        }
        if !follows {
            let kinds: &[(AppBackgroundKind, &'static str)] = if scope == Some(AppBackgroundPage::Player) {
                &[(AppBackgroundKind::Theme, "封面"), (AppBackgroundKind::Color, "纯色"), (AppBackgroundKind::Image, "图片")]
            } else {
                &[(AppBackgroundKind::Theme, "无"), (AppBackgroundKind::Color, "纯色"), (AppBackgroundKind::Image, "图片")]
            };
            let current = match pair.kind {
                AppBackgroundKind::Color if !explicit_color => AppBackgroundKind::Theme,
                k => k,
            };
            let kind = self.segmented(
                "bg-kind",
                p,
                current,
                kinds,
                Rc::new(|s: &mut NovaStudio, v: AppBackgroundKind, cx: &mut Context<NovaStudio>| s.set_bg_kind(v, cx)),
                cx,
            );
            top.push(row(p, "背景", "纯色和图片都铺在纸面下面，纸面越透明透出得越多。", kind).into_any_element());
        }

        let mut col = div().w_full().flex().flex_col().gap(px(12.)).child(stack(p, top));

        if !follows && pair.kind == AppBackgroundKind::Image {
            col = col.child(group_label(p, "壁纸")).child(self.wallpaper_card(p, compact, src.as_deref(), &fx, window, cx));
            let set = |f: fn(&mut AppBackgroundEffect, f32)| -> Rc<dyn Fn(&mut Snap, f32)> {
                Rc::new(move |x: &mut Snap, v: f32| NovaStudio::set_effect(x, scope, |e| f(e, v)))
            };
            let pct = |v: f32| format!("{v:.0}%");
            let knobs = vec![
                row(
                    p,
                    "模糊",
                    "把壁纸揉开，文字压在上面更好认。",
                    self.knob("bg-blur", p, fx.blur as f32, (0., 30.), 0., 1., |v| format!("{v:.0}px"), false, set(|e, v| e.blur = v as f64), compact, window, cx),
                )
                .into_any_element(),
                row(
                    p,
                    "亮度",
                    "整张壁纸调亮或调暗。",
                    self.knob("bg-bright", p, fx.brightness as f32, (50., 120.), 100., 1., pct, false, set(|e, v| e.brightness = v as f64), compact, window, cx),
                )
                .into_any_element(),
                row(
                    p,
                    "暗化",
                    "在壁纸上盖一层黑，深色主题下更沉稳。",
                    self.knob("bg-dim", p, fx.dim as f32, (0., 80.), 0., 1., pct, false, set(|e, v| e.dim = v as f64), compact, window, cx),
                )
                .into_any_element(),
                row(
                    p,
                    "缩放",
                    "放大壁纸，配合取景中心只露出想要的部分。",
                    self.knob("bg-scale", p, fx.scale as f32, (1., 3.), 1., 0.05, |v| format!("{v:.2}×"), false, set(|e, v| e.scale = v as f64), compact, window, cx),
                )
                .into_any_element(),
            ];
            col = col.child(stack(p, knobs));
        }

        if !follows && explicit_color {
            let dark = self.editing_dark(cx);
            let tone = self.segmented(
                "bg-tone",
                p,
                dark,
                &[(false, "浅色"), (true, "深色")],
                Rc::new(|s: &mut NovaStudio, v: bool, cx: &mut Context<NovaStudio>| {
                    s.tone = Some(v);
                    s.picker_hsl = None;
                    s.hex_draft = None;
                    cx.notify()
                }),
                cx,
            );
            let rows = vec![
                row(p, "编辑哪一组", "浅色和深色主题各用一种底色。", tone).into_any_element(),
                self.colour_row(Swatch::Backdrop, p, dark, "底色", "铺在纸面下面的颜色。", window, cx),
            ];
            col = col.child(group_label(p, "底色")).child(stack(p, rows));
        }

        // The paper on top.
        let d = NovaLook::default();
        let sheet = self.slider("sheet", p, self.look.sheet, r::SHEET, d.sheet, |v| format!("{:.0}%", v * 100.), false, |l, v| l.sheet = v, compact, window, cx);
        let shows = crate::nova_studio::custom_background(&self.bg);
        let note = if shows && self.look.sheet > 0.97 {
            "纸面现在完全不透明，背景被盖住了。往左拖一些就能透出来。"
        } else {
            "低于 100% 时，页面会透出下面的壁纸或底色。"
        };
        col = col
            .child(group_label(p, "纸面"))
            .child(stack(p, vec![row(p, "纸面不透明度", note, sheet).into_any_element(), self.composite(p, &pair, explicit_color, src.as_deref(), &fx).into_any_element()]));
        col.into_any_element()
    }

    /// The picture, with a ring at the framing centre that can be dragged anywhere on it.
    fn wallpaper_card(&self, p: &Pal, compact: bool, src: Option<&str>, fx: &AppBackgroundEffect, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let scope = self.bg_scope;
        let id = sid("bg-focus");
        let (bounds, dragging) = use_persistent_drag_state(&id, window, cx);
        let (rx, ry) = ((fx.position_x / 100.) as f32, (fx.position_y / 100.) as f32);
        let mut pad = div()
            .id(id)
            .relative()
            .w_full()
            .h(px(if compact { 200. } else { 260. }))
            .rounded(nova::rad(18.))
            .overflow_hidden()
            .bg(p.field);
        match src {
            Some(src) => {
                pad = pad
                    .child(wallpaper(src, fx))
                    .child(div().absolute().left(gpui::relative(rx)).top_0().bottom_0().w(px(1.)).bg(white().opacity(0.45)))
                    .child(div().absolute().top(gpui::relative(ry)).left_0().right_0().h(px(1.)).bg(white().opacity(0.45)))
                    .child(
                        div()
                            .absolute()
                            .left(gpui::relative(rx))
                            .top(gpui::relative(ry))
                            .ml(px(-13.))
                            .mt(px(-13.))
                            .size(px(26.))
                            .rounded_full()
                            .border_2()
                            .border_color(white())
                            .bg(hex(0x000000).opacity(0.18))
                            .shadow(vec![BoxShadow {
                                color: hex(0x000000).opacity(0.35),
                                offset: point(px(0.), px(1.)),
                                blur_radius: px(6.),
                                spread_radius: px(0.),
                                inset: false,
                            }]),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(12.))
                            .bottom(px(10.))
                            .px(px(10.))
                            .py(px(4.))
                            .rounded(nova::rad(10.))
                            .bg(hex(0x000000).opacity(0.45))
                            .child(hei(11.5, FontWeight::MEDIUM).text_color(white()).child(format!("拖动选择取景中心 · {:.0}% , {:.0}%", fx.position_x, fx.position_y))),
                    );
            }
            None => {
                pad = pad.flex().items_center().justify_center().child(
                    hei(13., FontWeight::MEDIUM)
                        .text_color(p.mute)
                        .child(if self.importing { "正在导入图片…" } else { "还没有选图片，或者原图已经被移走了。" }),
                );
            }
        }
        let pad: AnyElement = if src.is_some() {
            let weak = cx.entity().downgrade();
            wire_track_drag(
                pad.cursor_crosshair(),
                bounds,
                dragging,
                Rc::new(move |b: &Bounds<Pixels>, pos: gpui::Point<Pixels>, committed: bool, _: &mut Window, cx: &mut App| {
                    let (w, h) = (b.size.width.as_f32(), b.size.height.as_f32());
                    if w <= 0. || h <= 0. {
                        return;
                    }
                    let x = (((pos.x - b.origin.x).as_f32() / w).clamp(0., 1.) * 100.).round() as f64;
                    let y = (((pos.y - b.origin.y).as_f32() / h).clamp(0., 1.) * 100.).round() as f64;
                    let _ = weak.update(cx, |s, cx| {
                        s.edit_all(
                            committed,
                            |snap| {
                                NovaStudio::set_effect(snap, scope, |e| {
                                    e.position_x = x;
                                    e.position_y = y;
                                })
                            },
                            cx,
                        )
                    });
                }),
            )
            .into_any_element()
        } else {
            pad.into_any_element()
        };
        let change = pill("bg-pick", p, !self.importing)
            .child(prime_icon("upload", px(12.), p.ink))
            .child(if src.is_some() { "更换图片" } else { "选择图片" })
            .when(!self.importing, |d| d.on_click(cx.listener(|s, _: &ClickEvent, _, cx| s.pick_wallpaper(cx))));
        let centre = pill("bg-centre", p, src.is_some() && (fx.position_x != 50. || fx.position_y != 50.))
            .child(prime_icon("compass", px(12.), p.ink))
            .child("取景居中")
            .when(src.is_some(), |d| {
                d.on_click(cx.listener(move |s, _: &ClickEvent, _, cx| {
                    s.edit_all(
                        true,
                        |x| {
                            NovaStudio::set_effect(x, scope, |e| {
                                e.position_x = 50.;
                                e.position_y = 50.;
                            })
                        },
                        cx,
                    )
                }))
            });
        let remove = pill("bg-remove", p, true)
            .child(prime_icon("trash", px(12.), p.ink))
            .child("移除壁纸")
            .on_click(cx.listener(|s, _: &ClickEvent, _, cx| s.remove_wallpaper(cx)));
        card(p)
            .p(px(10.))
            .gap(px(10.))
            .child(pad)
            .child(div().flex().flex_wrap().items_center().gap(px(10.)).child(change).child(centre).child(div().flex_1()).child(remove))
            .into_any_element()
    }

    /// A miniature window: the background, a sidebar and a page printed on the current paper.
    fn composite(&self, p: &Pal, pair: &twilight_theme::AppBackgroundColorPair, explicit_color: bool, src: Option<&str>, fx: &AppBackgroundEffect) -> Div {
        let ground = if explicit_color { parse(if p.dark { &pair.dark } else { &pair.light }).unwrap_or(p.page) } else { p.page };
        let line = |w: f32, o: f32| div().h(px(7.)).w(px(w)).rounded(nova::rad(3.5)).bg(p.ink.opacity(o));
        let page = div()
            .absolute()
            .top(px(16.))
            .bottom_0()
            .left(px(74.))
            .right_0()
            .rounded_tl(nova::rad(14.))
            .bg(nova::paper(p.page))
            .p(px(16.))
            .flex()
            .flex_col()
            .gap(px(9.))
            .child(div().font_family(nova::hei()).text_size(px(nova::title(20.))).font_weight(nova::weight(FontWeight::BOLD)).text_color(p.ink).child("资料库"))
            .child(div().flex().gap(px(10.)).children((0..4).map(|i| div().size(px(46.)).rounded(nova::rad(10.)).bg(mix(p.accent, p.page, 0.15 + i as f32 * 0.18)))))
            .child(line(180., 0.22))
            .child(line(140., 0.14))
            .child(line(160., 0.14));
        let side = div()
            .absolute()
            .top(px(16.))
            .left(px(12.))
            .w(px(50.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(puck_in(self.look.puck, self.look.radius, self.look.halftone, p.ink, p.page, p.accent, 50., 14., ""))
            .children((0..3).map(|_| div().h(px(6.)).w(px(34.)).ml(px(6.)).rounded(nova::rad(3.)).bg(p.ink.opacity(0.3))));
        let mut el = div().relative().mx(px(16.)).mb(px(14.)).h(px(176.)).rounded(nova::rad(16.)).overflow_hidden().bg(ground).border_1().border_color(p.hair);
        if let Some(src) = src {
            el = el.child(wallpaper(src, fx));
        }
        el.child(side).child(page)
    }
}
