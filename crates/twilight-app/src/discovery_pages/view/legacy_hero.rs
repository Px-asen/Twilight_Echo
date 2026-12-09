//! The plain StreamingHome hero is content-sized. Its stage shares the remaining
//! width with the text column; the rotating sleeves never determine its height.
use super::*;
use crate::streaming_components::{css, motion_document};
use gpui::relative;
const C: &str = "data-v-te-streaming-home";
fn box_(d: Div, tag: &str, class: &str) -> AnyElement {
    css::surface(d, C, tag, &[class]).into_any_element()
}
fn label(key: &'static str, tag: &str, class: &str, v: impl Into<SharedString>) -> AnyElement {
    box_(
        div()
            .min_w_0()
            .child(twilight_pages::css_wrapping_label(key, v)),
        tag,
        class,
    )
}
#[derive(IntoElement)]
struct Doc {
    body: AnyElement,
}
impl RenderOnce for Doc {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        css::node(
            div().w_full().child(self.body),
            css::semantic(C, "div", &["home-view"]),
        )
        .paint_self(false)
        .document(motion_document(w, cx))
    }
}
impl Pages {
    pub(super) fn legacy_hero(
        &self,
        main: usize,
        width: f32,
        viewport: f32,
        controls: &super::flow_section::Controls,
        p: &BohrPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let s = &self.home.sections[main];
        let c = self.scope.as_ref().unwrap();
        let provider = c.active.as_ref().unwrap();
        let mut now = Local::now().date_naive();
        if std::env::var_os("TWILIGHT_GPUI_PROFILE").is_some()
            && let Ok(v) = std::env::var("TWILIGHT_GPUI_VISUAL_DATE")
            && let Ok(d) = chrono::DateTime::parse_from_rfc3339(&v)
        {
            now = d.date_naive()
        }
        let daily = s.definition.id == "daily";
        let day = if daily {
            now.day().to_string()
        } else {
            "荐".into()
        };
        let weekday = ["一", "二", "三", "四", "五", "六", "日"]
            [now.weekday().num_days_from_monday() as usize];
        let kicker = box_(
            row()
                .child(box_(
                    row().min_w(px(46.)).h(px(46.)).justify_center().child(day),
                    "span",
                    "hero-kicker-day",
                ))
                .child(box_(
                    col()
                        .child(css::text(
                            C,
                            "strong",
                            &[],
                            format!("{}月{}日 · 周{}", now.month(), now.day(), weekday),
                        ))
                        .child(css::text(
                            C,
                            "small",
                            &[],
                            if daily {
                                "每日 06:00 焕新"
                            } else {
                                "个性化内容持续更新"
                            },
                        )),
                    "span",
                    "hero-kicker-meta",
                )),
            "p",
            "hero-kicker",
        );
        let title = s.definition.title.clone();
        let title_en = if daily { "DAILY MIX" } else { "MADE FOR YOU" };
        let locked = s.definition.requires_login == Some(true) && !c.logged_in;
        let play = cx.listener(move |s: &mut Pages, _: &ClickEvent, _, cx| {
            if locked {
                s.login()
            } else if s.home.sections[main].tracks.is_empty() {
                s.section(main, cx)
            } else {
                s.play(main, 0, false, cx)
            }
        });
        let open = cx.listener(move |s: &mut Pages, _: &ClickEvent, _, cx| s.section(main, cx));
        let button =
            |id: &str, class: &str, label: &str, glyph: &str, left: bool, click: Listener| {
                let fg = if left { p.card_bg } else { p.fg };
                let mut d = row()
                    .id(SharedString::from(id.to_owned()))
                    .role(gpui::Role::Button)
                    .aria_label(label.to_owned())
                    .focusable()
                    .tab_stop(true)
                    .justify_center()
                    .h(px(46.))
                    .gap(px(8.))
                    .px(px(20.))
                    .rounded_full()
                    .cursor_pointer()
                    .when(left, |d| d.bg(p.fg))
                    .on_click(click);
                if left {
                    d = d.child(prime_icon(glyph, px(12.), fg))
                }
                d = d.child(label.to_owned());
                if !left {
                    d = d.child(prime_icon(glyph, px(12.), fg))
                }
                controls.target(id, audit(id, css::surface(d, C, "button", &[class])))
            };
        let mut actions = row().child(button(
            "disc-hero-play",
            "hero-play",
            if locked {
                "登录查看每日推荐"
            } else {
                "播放全部"
            },
            if locked { "user" } else { "play" },
            true,
            Box::new(play),
        ));
        if !locked {
            actions = actions.child(button(
                "disc-hero-open",
                "hero-open",
                "查看全部",
                "arrow-right",
                false,
                Box::new(open),
            ))
        }
        let copy = box_(
            col()
                .w(relative(0.52))
                .p(px((viewport * 0.036).clamp(28., 48.)))
                .min_w_0()
                .items_start()
                .justify_center()
                .child(kicker)
                .child(label(
                    "stream-legacy-title",
                    "h1",
                    "hero-title",
                    title.clone(),
                ))
                .child(label(
                    "stream-legacy-title-en",
                    "p",
                    "hero-title-en",
                    title_en,
                ))
                .child(label(
                    "stream-legacy-desc",
                    "p",
                    "hero-desc",
                    format!(
                        "来自 {} 的个性化内容，随你的收听偏好持续更新。",
                        provider.name
                    ),
                ))
                .child(box_(actions, "div", "hero-actions")),
            "div",
            "hero-copy",
        );
        let mut art = div()
            .relative()
            .w(relative(0.48))
            .min_w_0()
            .overflow_hidden()
            .id("legacy-stage-open")
            .role(gpui::Role::Button)
            .aria_label(format!("打开{title}"))
            .focusable()
            .tab_stop(true)
            .cursor_pointer()
            .on_hover(cx.listener(|s, hovered, _, cx| s.hover_collage(*hovered, cx)))
            .on_click(cx.listener(move |s, _, _, cx| s.section(main, cx)));
        #[cfg(windows)]
        if let Some(collage) = self.hero.collage.clone() {
            art = art.child(div().absolute().inset_0().child(collage));
        }
        if s.tracks
            .iter()
            .take(24)
            .all(|v| v["cover"].is_null() && v["coverSource"].is_null())
        {
            art = art.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .justify_center()
                    .items_center()
                    .child(prime_icon("calendar", px(40.), p.primary)),
            )
        }
        let inner = box_(
            row()
                .items_stretch()
                .min_h(px((viewport * 0.3).clamp(280., 340.)))
                .child(copy)
                .when(width > 480., |d| {
                    d.child(controls.target("legacy-stage-open",css::surface(art, C, "button", &["hero-stage"])))
                }),
            "div",
            "hero-inner",
        );
        let mut hero = col()
            .relative()
            .w_full()
            .overflow_hidden()
            .rounded(px(22.))
            .border_1()
            .border_color(p.card_border)
            .bg(p.card_bg);
        if let Some(b) = self.hero.image.clone() {
            hero = hero.child(
                div().absolute().inset_0().child(
                    img(b)
                        .size_full()
                        .rounded(px(22.))
                        .object_fit(ObjectFit::Fill),
                ),
            )
        }
        let owner = cx.weak_entity();
        Doc {
            body: div()
                .w_full()
                .on_children_prepainted(move |b, _, cx| {
                    if let Some(b) = b.first() {
                        let h = b.size.height.as_f32().round() as u16;
                        if h > 0 {
                            let _ = owner.update(cx, |s, cx| {
                                if s.hero.measured != Some(h) {
                                    s.hero.measured = Some(h);
                                    cx.notify();
                                }
                            });
                        }
                    }
                })
                .child(box_(hero.child(inner), "section", "hero"))
                .into_any_element(),
        }
        .into_any_element()
    }
}
