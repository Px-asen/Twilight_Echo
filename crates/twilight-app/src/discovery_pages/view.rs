use super::*;
use chrono::{Datelike, Local, Timelike};
use gpui::{
    AnyElement, App, ClickEvent, Div, FontWeight, Hsla, ObjectFit, Render, SharedString, Window,
    div, img, linear_color_stop, linear_gradient, px, rgb, rgba,
};
use twilight_ui::{ActiveThemeState, BohrPalette, icons::prime_icon};
mod charts;
mod discover;
mod echo;
mod echo_discover;
mod echo_hero;
mod echo_stations;
mod home;
pub(crate) mod flow_section;
mod legacy_hero;
pub(crate) mod legacy_stations;
mod source_switcher;
pub(super) use source_switcher::SourceSwitcher;
fn row() -> Div {
    div().flex().items_center().min_w_0()
}
fn col() -> Div {
    div().flex().flex_col().min_w_0()
}
fn time_greeting(hour: u32) -> &'static str {
    match hour {
        5..11 => "早上好",
        11..14 => "中午好",
        14..18 => "下午好",
        18..22 => "晚上好",
        _ => "夜深了",
    }
}
fn greeting_hour() -> u32 {
    if std::env::var_os("TWILIGHT_GPUI_PROFILE").is_some()
        && let Ok(value) = std::env::var("TWILIGHT_GPUI_VISUAL_DATE")
        && let Ok(clock) = chrono::DateTime::parse_from_rfc3339(&value)
    {
        return clock.hour();
    }
    Local::now().hour()
}
#[cfg(test)]
#[test]
fn streaming_greeting_uses_original_boundaries() {
    for (hour, expected) in [
        (0, "夜深了"), (4, "夜深了"), (5, "早上好"), (10, "早上好"),
        (11, "中午好"), (13, "中午好"), (14, "下午好"), (17, "下午好"),
        (18, "晚上好"), (21, "晚上好"), (22, "夜深了"), (23, "夜深了"),
    ] {
        assert_eq!(time_greeting(hour), expected, "hour={hour}");
    }
}
fn txt(label: impl Into<String>, size: f32, fg: Hsla, bold: bool) -> Div {
    div()
        .text_size(px(size))
        .text_color(fg)
        .when(bold, |d| d.font_weight(FontWeight::BOLD))
        .child(label.into())
}
fn string(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().into()
}
fn id(v: &Value) -> String {
    v["id"]
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| v["id"].to_string())
}
fn audit(key: &str, el: impl IntoElement) -> Div {
    let key = key.to_owned();
    div()
        .on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(key.clone(), b, cx))
        .child(el)
}
type Listener = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
fn action(
    id: impl Into<String>,
    text: impl Into<String>,
    icon: &str,
    on: bool,
    p: &BohrPalette,
    act: Listener,
) -> AnyElement {
    let id = id.into();
    let neutral = id.starts_with("disc-sort-")
        || id.starts_with("disc-tag-")
        || id.starts_with("disc-atlas-tag-")
        || id == "disc-hq";
    let segmented = id.starts_with("disc-sort-");
    let ghost = id == "disc-view-all" || id == "disc-open-discover";
    let active_bg = if neutral { p.fg } else { p.primary };
    let fg = if on {
        if neutral { p.card_bg } else { p.on_accent }
    } else {
        p.fg
    };
    let b = row()
        .id(SharedString::from(id.clone()))
        .focusable()
        .tab_index(0)
        .focus_visible(|b| b.border_2())
        .justify_center()
        .flex_shrink_0()
        .gap(px(7.))
        .h(px(if segmented {
            28.
        } else if id.starts_with("disc-tag-") {
            32.
        } else {
            36.
        }))
        .px(px(14.))
        .rounded_full()
        .border_1()
        .border_color(if segmented || ghost {
            rgba(0).into()
        } else if on {
            active_bg
        } else {
            p.card_border
        })
        .bg(if ghost || segmented && !on {
            rgba(0).into()
        } else if on {
            active_bg
        } else {
            p.card_bg
        })
        .text_size(px(13.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(fg)
        .cursor_pointer()
        .hover(|d| d.opacity(0.8))
        .on_click(move |event, w, cx| {
            cx.stop_propagation();
            act(event, w, cx)
        })
        .when(!icon.is_empty(), |d| d.child(prime_icon(icon, px(14.), fg)))
        .child(text.into());
    audit(&id, b).into_any_element()
}
fn status(title: &str, msg: &str, p: &BohrPalette) -> Div {
    col()
        .w_full()
        .min_h(px(215.))
        .items_center()
        .justify_center()
        .gap(px(10.))
        .child(prime_icon("headphones", px(28.), p.fg_muted))
        .child(txt(title, 20., p.fg, true))
        .when(!msg.is_empty(), |d| {
            d.child(txt(msg, 14., p.fg_muted, false))
        })
}
fn display_cover(s:&Pages,card:&Value)->Option<String>{s.rt.as_deref().and_then(|rt| {
        let resolver = crate::library_projection::CoverResolver::new(rt);
        let origin = resolver.provider_reference(
            card,
            &[
                "coverSmallSource",
                "coverSmall",
                "coverSource",
                "cover",
                "coverUrl",
            ],
        )?;
        resolver.display(&origin, twilight_core::ArtworkSize::Grid)
    })}
/// The card's cover for anything larger than a row, where the provider's thumbnail would blur.
fn large_cover(s: &Pages, card: &Value, size: twilight_core::ArtworkSize) -> Option<String> {
    crate::library_projection::CoverResolver::new(s.rt.as_deref()?).picture(card, size)
}
/// `large_cover` in the size a square `side` wide takes up on this window's screen.
fn cover_for(s: &Pages, card: &Value, side: f32, w: &Window) -> Option<String> {
    use twilight_core::ArtworkSize::{Full, Grid};
    large_cover(s, card, if side * w.scale_factor() <= 256. { Grid } else { Full })
}
fn artwork(s: &Pages, card: &Value, p: &BohrPalette, icon: &str, radius: f32) -> Div {
    let uri=display_cover(s,card);
    row()
        .relative()
        .size_full()
        .justify_center()
        .overflow_hidden()
        .bg(p.primary_soft)
        .child(prime_icon(icon, px(25.), p.primary))
        .when_some(uri, |d, u| {
            d.child(
                div().absolute().inset_0().child(
                    img(twilight_ui::resolve_image_source(&u))
                        .rounded(px(radius))
                        .size_full()
                        .object_fit(ObjectFit::Cover),
                ),
            )
        })
}
fn cover(s: &Pages, v: &Value, sz: f32, r: f32, p: &BohrPalette, icon: &str) -> Div {
    div()
        .size(px(sz))
        .flex_shrink_0()
        .overflow_hidden()
        .rounded(px(r))
        .child(artwork(s, v, p, icon, r))
}
fn count(n: u64) -> String {
    if n >= 100000000 {
        format!("{:.1} 亿", n as f64 / 1e8)
    } else if n >= 10000 {
        format!("{} 万", (n as f64 / 1e4).round() as u64)
    } else {
        n.to_string()
    }
}
fn pager_num(n: usize) -> String {
    let d = n.to_string();
    let mut o = String::new();
    for (i, c) in d.chars().enumerate() {
        if i > 0 && (d.len() - i).is_multiple_of(3) {
            o.push(',')
        }
        o.push(c)
    }
    o
}
fn name(s: &Pages) -> &str {
    s.scope
        .as_ref()
        .and_then(|c| c.active.as_ref())
        .map(|p| p.name.as_str())
        .unwrap_or_default()
}
fn sec_card(s: &Pages, v: &Value, w: f32, p: &BohrPalette, cx: &mut Context<Pages>) -> AnyElement {
    let key = format!("disc-card-{}", id(v));
    let card = v.clone();
    let plays = v["playCount"].as_u64().unwrap_or_default();
    let mut meta = format!("{} 首", v["trackCount"].as_u64().unwrap_or_default());
    if let Some(creator) = v["creatorName"].as_str().filter(|s| !s.is_empty()) {
        meta = format!("{meta} · {creator}")
    }
    let b = col()
        .id(SharedString::from(key.clone()))
        .focusable()
        .tab_index(0)
        .focus_visible(|b| b.border_2())
        .w(px(w))
        .flex_shrink_0()
        .gap(px(6.))
        .cursor_pointer()
        .hover(|s| s.opacity(0.88))
        .on_click(cx.listener(move |s, _, _, cx| s.show_detail(card.clone(), None, cx)))
        .child(
            div()
                .relative()
                .child(cover(s, v, w, 12., p, "list"))
                .when(plays > 0, |d| {
                    d.child(
                        row()
                            .absolute()
                            .bottom(px(7.))
                            .left(px(8.))
                            .gap(px(4.))
                            .px(px(7.))
                            .py(px(3.))
                            .rounded_full()
                            .bg(rgba(0x151515a0))
                            .child(prime_icon("headphones", px(10.), rgb(0xffffff)))
                            .child(txt(count(plays), 10., rgb(0xffffff).into(), true)),
                    )
                }),
        )
        .child(txt(string(v, "name"), 14., p.fg, true).truncate())
        .child(txt(meta, 12., p.fg_muted, false).truncate());
    audit(&key, b).into_any_element()
}
impl Render for Pages {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(detail) = self.detail.clone() {
            // A nested artist/album route belongs to Library. This host owns only the
            // tab-to-detail path, so the first detail is never animated twice.
            return crate::streaming_components::panel_motion::panel("streaming-discovery-motion",self.detail_key.clone(),1,
                div().size_full().child(detail).into_any_element(),self.shell.as_ref(),w,cx);
        }
        if self.echo_on(cx) {
            return self.echo_render(w, cx);
        }
        let p =cx.global::<ActiveThemeState>().palette.clone();
        let vw = w.viewport_size().width.as_f32();
        let gutter = if vw <= 900. {
            // The original scroll viewport starts 4 px in; narrow headers
            // and their bodies then share --te-page-gutter.
            (vw * 0.03).clamp(16., 32.)
        } else {
            (vw * 0.06).clamp(36., 84.)
        };
        let width = if self.body_width > 0. {
            self.body_width
        } else {
            (vw - 2. * gutter - 78.).max(200.)
        };
        self.request_hero(width,p.is_dark,p.card_bg,twilight_ui::cover_sampling::projected_cover_enabled(w),cx);
        // The original stacks the switcher for a narrow window or a narrow
        // streaming container (e.g. when the queue drawer is open).
        let narrow = vw <= 900. || width + 2. * gutter + 10. <= 900.;
        let desktop_home = self.kind == Some(DiscoveryKind::Home) && !narrow;
        let mut body = col()
            .w_full()
            .max_w(px(1320.))
            .mx_auto()
            .pt(px(if desktop_home { 16. } else { 13. }))
            .pb(px(105.))
            .gap(px(if self.kind == Some(DiscoveryKind::Discover) {
                9.
            } else if desktop_home {
                14.
            } else {
                17.
            }))
            .child(self.mast(vw, narrow, &p, w, cx));
        let no_source = self.scope.as_ref().is_none_or(|s| s.active.is_none());
        let panel = if no_source || self.kind == Some(DiscoveryKind::Home) && !self.error.is_empty() {
            let (title, msg) = if !self.error.is_empty() {
                ("加载遇到了一点问题", self.error.as_str())
            } else if self.loading {
                ("正在加载…", "")
            } else {
                (
                    "暂无可用音源",
                    if self.kind == Some(DiscoveryKind::Discover) {
                        "尚未启用提供发现歌单的音源"
                    } else {
                        "尚未启用提供推荐主页的音源"
                    },
                )
            };
            status(title, msg, &p).when(!self.loading, |d| {
                d.child(action(
                    "disc-retry",
                    "重试",
                    "refresh",
                    false,
                    &p,
                    Box::new(cx.listener(|s, _, _, cx| s.load(None, true, cx))),
                ))
            })
        } else if self.kind == Some(DiscoveryKind::Discover) {
            self.discover(width, vw, &p, cx)
        } else {
            self.home_view(width,vw,&p,cx)
        };
        body=body.child(crate::streaming_components::panel_motion::panel("streaming-discovery-motion",None,0,
            panel.into_any_element(),self.shell.as_ref(),w,cx));
        let this = cx.weak_entity();
        let mut surface = div()
            .size_full()
            .id("discovery-scroll")
            .track_scroll(&self.scroll)
            .overflow_y_scroll()
            .pl(px(gutter))
            .pr(px(gutter + 10.))
            .child(
                div()
                    .w_full()
                    .on_children_prepainted(move |b, _, cx| {
                        if let Some(b) = b.first() {
                            let size = b.size.width.as_f32();
                            let _ = this.update(cx, |s, cx| {
                                if (s.body_width - size).abs() > 0.51 {
                                    s.body_width = size;
                                    cx.notify()
                                }
                            });
                        }
                    })
                    .child(body),
            );
        // Preserve CSS vw gutters in logical coordinates. Snapping each gutter here
        // can move the rotated cover into an adjacent device pixel after compositing.
        surface.style().preserve_fractional_padding=Some(true);
        div()
            .relative()
            .size_full()
            .child(surface)
            .when(self.ranks.open(), |d| d.child(self.chart_dialog(&p, w, cx)))
            .into_any_element()
    }
}
impl Pages {
    fn mast(&mut self, vw: f32, narrow: bool, p: &BohrPalette, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let home = self.kind == Some(DiscoveryKind::Home);
        let scope = self.scope.as_ref();
        let active = scope.and_then(|s| s.active.as_ref());
        let ext = active.is_some_and(|p| p.id != "ncm");
        let title = if home {
            "主页"
        } else if ext {
            name(self)
        } else {
            "发现歌单"
        };
        let sub = if home {
            time_greeting(greeting_hour())
        } else if ext && scope.is_some_and(|c| c.logged_in) {
            "已登录账号的音乐库"
        } else if ext {
            "登录后展示全部音乐库"
        } else {
            ""
        };
        let title_size = (vw * 0.022).clamp(20., 26.);
        let mast = if narrow {
            // Keep the content section in place as the header aligns with
            // Chromium's titlebar clearance and 10px top / 14px bottom CSS.
            col().items_start().pt(px(13.)).pb(px(11.)).gap(px(12.))
        } else if home {
            row().min_h(px(72.)).pt(px(10.)).pb(px(14.)).justify_between().gap(px(18.))
        } else {
            row().h(px(76.)).justify_between().gap(px(10.))
        };
        let subtitle_size = p.font_size_body.as_f32() * (12. / 14.);
        let line=|d:Div,h:f32| {
            let mut d=d.line_height(px(h));
            // The Home mast consists of two single-line labels. Chromium retains
            // the fractional line boxes before positioning the hero below them.
            if home { d=d.h(px(h)).flex_shrink_0();d.style().preserve_fractional_size=Some(true); }
            d
        };
        let mast = mast
            .border_b_1()
            .border_color(p.card_border)
            .child(
                audit("disc-mast-copy", col()
                    .id("disc-mast-copy")
                    .gap(px(4.))
                    .child(line(txt(title, title_size, p.fg, true),title_size * 1.15).truncate())
                    .when(!sub.is_empty(), |d| {
                        d.child(line(txt(sub, subtitle_size, p.fg_muted, false),subtitle_size * 1.4))
                    })).flex_1().min_w_0(),
            );
        if let Some((scope, active)) = scope.zip(active) {
            mast.child(self.sources.render(scope, active, p, w, cx))
        } else {
            mast
        }
    }
}
