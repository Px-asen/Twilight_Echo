//! Station tiles from StreamingHome.vue. ProviderMusicHome has a different
//! feature-list component and must not receive these radios or their hover lift.
use super::flow_section::Controls;
use super::*;
use crate::streaming_components::{css, motion_document, station_artwork::Stack};
use gpui::{IntoElement, RenderOnce};
use std::time::Instant;
use twilight_theme::native_style::{Element as Semantic, PseudoElement};
#[path = "station_paint.rs"]
mod station_paint;
use station_paint::Paint;
#[cfg(feature = "visual-tests")]
pub(crate) struct Capture(pub u64);
#[cfg(feature = "visual-tests")]
impl gpui::Global for Capture {}
const C: &str = "data-v-te-streaming-home";
impl Pages {
    pub(super) fn legacy_station_indices(&self, main: usize) -> Vec<(usize, bool)> {
        let all = &self.home.sections;
        let secondary: Vec<_> = (0..all.len()).filter(|n| *n != main).take(2).collect();
        let fm = all
            .iter()
            .position(|v| v.definition.id == "fm")
            .or_else(|| secondary.first().copied());
        let radar = all
            .iter()
            .position(|v| v.definition.id == "radar")
            .or_else(|| secondary.iter().copied().find(|n| Some(*n) != fm));
        fm.into_iter()
            .map(|n| (n, false))
            .chain(radar.into_iter().map(|n| (n, true)))
            .collect()
    }
    pub(super) fn legacy_stations(
        &self,
        stations: Vec<(usize, bool)>,
        width: f32,
        viewport: f32,
        controls: &Controls,
        p: &BohrPalette,
        cx: &mut Context<Self>,
    ) -> Div {
        let compact = viewport <= 640.;
        let single = viewport <= 880.;
        let mut pair = if single { col() } else { row().items_stretch() };
        pair = pair.gap(px(20.)).w_full();
        for (ix, radar) in stations {
            let sec = &self.home.sections[ix];
            let mut seen = std::collections::HashSet::new();
            let urls = sec
                .tracks
                .iter()
                .filter(|r| {
                    r["cover"]
                        .as_str()
                        .is_some_and(|s| !s.is_empty() && seen.insert(s.to_owned()))
                })
                .filter_map(|track| display_cover(self, track))
                .take(3)
                .collect();
            pair = pair.child(Card {
                ix,
                radar,
                urls,
                compact,
                width: if single { width } else { (width - 20.) / 2. },
                name: sec.definition.title.clone(),
                sub: if self.station_pending.as_deref() == Some(sec.definition.id.as_str()) {
                    "正在准备播放…".into()
                } else {
                    format!(
                        "{} · {}",
                        name(self),
                        if radar {
                            "发现更多好音乐"
                        } else {
                            "为你持续推荐"
                        }
                    )
                },
                disabled: self.station_pending.is_some(),
                personalized: matches!(sec.definition.id.as_str(), "fm" | "radar"),
                can_play: !sec.tracks.is_empty(),
                owner: cx.entity().downgrade(),
                controls: controls.clone(),
                paper: p.card_bg,
                dark: p.is_dark,
                ink: p.neutral_900,
                primary: p.primary,
                policy: self
                    .shell
                    .as_ref()
                    .and_then(|s| s.upgrade())
                    .map(|s| s.read(cx).model.bar_motion_ms)
                    .unwrap_or(280),
            });
        }
        pair
    }
}
#[derive(IntoElement)]
struct Card {
    ix: usize,
    radar: bool,
    urls: Vec<String>,
    compact: bool,
    width: f32,
    name: String,
    sub: String,
    disabled: bool,
    personalized: bool,
    can_play: bool,
    owner: gpui::WeakEntity<Pages>,
    controls: Controls,
    paper: Hsla,
    dark: bool,
    ink: Hsla,
    primary: Hsla,
    policy: u32,
}
struct Hover {
    from: f32,
    from_ink: f32,
    goal: bool,
    since: Instant,
    duration: f32,
    ink_duration: f32,
    curve: [f64; 4],
    paint: Option<Paint>,
}
impl Hover {
    fn ink(&self, now: Instant) -> f32 {
        let t = if self.ink_duration <= 0. {
            1.
        } else {
            (now.duration_since(self.since).as_secs_f32() * 1000. / self.ink_duration).min(1.)
        };
        let t = twilight_gpu_fx::lyric_fx::cubic_bezier(0.25, 0.1, 0.25, 1., t as f64) as f32;
        self.from_ink + (u8::from(self.goal) as f32 - self.from_ink) * t
    }
    fn value(&self, now: Instant) -> f32 {
        let progress = if self.duration <= 0. {
            1.
        } else {
            (now.duration_since(self.since).as_secs_f32() * 1000. / self.duration).min(1.)
        };
        let [a, b, c, d] = self.curve;
        let t = twilight_gpu_fx::lyric_fx::cubic_bezier(a, b, c, d, progress as f64) as f32;
        self.from + (u8::from(self.goal) as f32 - self.from) * t
    }
}
impl RenderOnce for Card {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme =
            ActiveThemeState::for_window(w, cx).unwrap_or_else(|| ActiveThemeState::global(cx));
        let env = &theme.runtime.css_variables;
        let ms = |key: &str, fallback| {
            env.get(key)
                .and_then(|s| s.trim_end_matches("ms").parse::<f32>().ok())
                .unwrap_or(fallback)
        };
        let (arrive, leave) = if self.policy > 120 {
            (
                ms("--te-motion-settle", 500.),
                ms("--te-motion-return", 220.),
            )
        } else {
            (0., 0.)
        };
        let ink_leave = if self.policy > 120 {
            ms("--te-motion-hover", 120.)
        } else {
            0.
        };
        let curve = env
            .get("--te-ease-out-quint")
            .and_then(|s| {
                s.strip_prefix("cubic-bezier(")?
                    .strip_suffix(')')?
                    .split(',')
                    .map(|v| v.trim().parse::<f64>().ok())
                    .collect::<Option<Vec<_>>>()?
                    .try_into()
                    .ok()
            })
            .unwrap_or([0.22, 1., 0.36, 1.]);
        let cyan = theme
            .tokens
            .color_opt("--te-accent-cyan")
            .unwrap_or_else(|| rgb(0x22d3ee).into());

        let key = SharedString::from(format!("legacy-station-hover-{}-{}", self.ix, self.radar));
        let hover = w.use_keyed_state(key, cx, |_, _| Hover {
            from: 0.,
            from_ink: 0.,
            goal: false,
            since: Instant::now(),
            duration: 0.,
            ink_duration: 0.,
            curve,
            paint: None,
        });
        let now = Instant::now();
        let st = hover.read(cx);
        #[cfg(feature = "visual-tests")]
        let now = cx
            .try_global::<Capture>()
            .filter(|_| st.goal)
            .map_or(now, |c| st.since + std::time::Duration::from_millis(c.0));
        let on = st.goal;
        let t = if self.policy <= 120 {
            u8::from(on) as f32
        } else {
            st.value(now)
        };
        let ink_t = if self.policy <= 120 {
            u8::from(on) as f32
        } else {
            st.ink(now)
        };
        let paint = st
            .paint
            .clone()
            .filter(|_| (t > 0. && t < 1.) || (ink_t > 0. && ink_t < 1.));
        if self.policy > 120
            && ((t - u8::from(on) as f32).abs() > 0.0001
                || (ink_t - u8::from(on) as f32).abs() > 0.0001)
        {
            w.request_animation_frame()
        }
        let doc = motion_document(w, cx)
            .descendant(css::semantic(C, "div", &["home-view"]))
            .descendant(css::semantic(C, "div", &["home-flow"]))
            .descendant(css::semantic(C, "section", &["duo"]));
        let ix = self.ix;
        let disabled = self.disabled;
        let mut sem = css::semantic(
            C,
            "button",
            &["duo-card", if self.radar { "duo-radar" } else { "duo-fm" }],
        );
        sem.state.hover = on;
        sem.state.disabled = disabled;
        let (doc_for_event, sem_for_event) = (doc.clone(), sem.clone());
        let (paper, ink) = (self.paper, self.ink);
        let arrow = paint.as_ref().map(|p| p.arrow(ink_t));
        if cx
            .try_global::<twilight_ui::audit::NativeUiAudit>()
            .is_some()
        {
            let arr = |c: Hsla| {
                let p = c.to_rgb();
                [p.r, p.g, p.b, p.a].map(|f| (f * 255.).round() as u8)
            };
            let (bg, fg) = arrow.unwrap_or(if on {
                (ink, paper)
            } else {
                (paper.opacity(0.72), ink)
            });
            cx.global_mut::<twilight_ui::audit::NativeUiAudit>()
                .values
                .insert(
                format!("station-arrow-{}", self.ix),
                serde_json::json!({"geometry":t,"colorProgress":ink_t,"bg":arr(bg),"fg":arr(fg)})
                    .to_string(),
            );
        }
        let hover_state = hover.clone();
        let owner = self.owner;
        let station = self.personalized;
        let can_play = self.can_play;
        let role_id = format!("disc-station-{ix}");
        // Overflow masks in GPUI inset the border *before* inserting a hitbox.
        // Keep the actual button outside its clipped paint subtree, as in CSS:
        // the one-pixel rim exposed during the lift is part of the button too.
        let focus_color = self.primary;
        let target = div()
            .relative()
            .w(px(self.width))
            .flex_shrink_0()
            .rounded(px(22.))
            .id(SharedString::from(role_id.clone()))
            .role(gpui::Role::Button)
            .aria_label(self.name.clone())
            .aria_disabled(disabled)
            .when(!disabled, |d| {
                d.focusable()
                    .tab_index(0)
                    .cursor_pointer()
                    .focus_visible(move |d| {
                        d.shadow(vec![gpui::BoxShadow {
                            inset: false,
                            offset: gpui::Point::default(),
                            blur_radius: px(0.),
                            spread_radius: px(2.),
                            color: focus_color,
                        }])
                    })
                    .on_click(move |_, _, cx| {
                        if station || can_play {
                            let _ = owner.update(cx, |s, cx| s.play(ix, 0, station, cx));
                        }
                    })
            })
            .on_hover(move |new, w, cx| {
                hover_state.update(cx, |s, cx| {
                    if s.goal != *new {
                        let now = Instant::now();
                        s.from = s.value(now);
                        s.from_ink = s.ink(now);
                        s.paint = Some(Paint::resolve(&doc_for_event, &sem_for_event, paper, ink));
                        s.goal = *new;
                        s.since = now;
                        s.ink_duration = if *new { arrive } else { ink_leave };
                        s.duration = if *new { arrive } else { leave };
                        s.curve = curve;
                        cx.notify()
                    }
                });
                w.refresh();
            });
        let button = row()
            .relative()
            .w(px(self.width))
            .flex_shrink_0()
            .min_w_0()
            .h(px(if self.compact { 94. } else { 114. }))
            .items_center()
            .gap(px(if self.compact { 14. } else { 18. }))
            .px(px(if self.compact { 16. } else { 22. }))
            .py(px(if self.compact { 16. } else { 20. }))
            .border_1()
            .rounded(px(22.))
            .bg(self.paper)
            .overflow_hidden()
            .child(css::node(
                div().absolute().inset_0().rounded(px(22.)),
                Semantic::pseudo(PseudoElement::Before),
            ))
            .child(Stack {
                id: ix,
                urls: self.urls,
                compact: self.compact,
                hover: t,
                paper: self.paper,
                ink: self.ink,
                primary: self.primary,
                cyan,
                dark: self.dark,
                radar: self.radar,
            })
            .child(css::surface(
                col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(4.))
                    .child(css::text(C, "span", &["duo-name"], self.name))
                    .child(css::text(C, "span", &["duo-sub"], self.sub).truncate()),
                C,
                "span",
                &["duo-copy"],
            ))
            .child(twilight_ui::css_motion::translated_target(
                css::surface(
                    row()
                        .size(px(38.))
                        .justify_center()
                        .rounded_full()
                        .border_1()
                        .flex_shrink_0()
                        .child(prime_icon(
                            "arrow-right",
                            px(13.),
                            arrow
                                .map(|v| v.1)
                                .unwrap_or(if on { self.paper } else { self.ink }),
                        )),
                    C,
                    "span",
                    &["duo-arrow"],
                )
                .resolve_style(move |e, s, w, _| {
                    let e = css::extra(e, s, w);
                    if let Some((bg, fg)) = arrow {
                        e.bg(bg).text_color(fg)
                    } else {
                        e
                    }
                }),
                gpui::point(px(4. * t), px(0.)),
                1.,
            ));
        let card = css::node(button, sem)
            .document(doc)
            .resolve_style(move |e, s, w, _| {
                let mut e = css::extra(e, s, w);
                if let Some(p) = paint {
                    e = e.border_color(p.border(ink_t));
                    if let Some(v) = p.shadows(t) {
                        e = e.shadow(v);
                    }
                }
                e
            });
        twilight_ui::css_motion::translated_target(
            self.controls.target(role_id, target.child(card)),
            gpui::point(px(0.), px(-3. * t)),
            1.,
        )
    }
}
