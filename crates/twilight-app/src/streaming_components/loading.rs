//! The library loading page. Geometry and motion use the Vue-scoped stylesheet;
//! rotating illustrations are paint-only, leaving assistive/status semantics at rest.
use super::{css, motion_document};
use gpui::{prelude::*, *};
use std::sync::Arc;
use twilight_theme::native_style::{Element as Semantic, PseudoElement};
use twilight_ui::{css_motion, native_style_scope::current};
const C: &str = "data-v-te-streaming-loading-stage";
#[derive(IntoElement)]
pub(crate) struct Stage {
    pub policy: u32,
    pub provider: String,
}
#[derive(IntoElement)]
struct Node {
    id: String,
    node: Semantic,
    prior: Vec<Semantic>,
    content: Div,
    policy: u32,
    paint: bool,
}
impl Node {
    fn new(id: &str, tag: &str, classes: &[&str], content: Div, policy: u32) -> Self {
        Self {
            id: id.into(),
            node: css::semantic(C, tag, classes),
            prior: vec![],
            content,
            policy,
            paint: true,
        }
    }
    fn prior(mut self, n: usize) -> Self {
        self.prior = vec![self.node.clone(); n];
        self
    }
}
impl RenderOnce for Node {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let doc = motion_document(w, cx);
        let nested = doc
            .with_preceding_siblings(&self.prior)
            .descendant(self.node.clone());
        let style = nested.current_style();
        let frame = css_motion::timeline(
            SharedString::from(self.id),
            &style.animations,
            self.policy,
            w,
            cx,
        );
        let scope = css::node(self.content, self.node)
            .preceding_siblings(self.prior)
            .paint_self(self.paint);
        let scope = if current(w, cx).is_some() {
            scope
        } else {
            scope.document(doc)
        };
        css_motion::decoration(
            scope,
            frame.with_base_transform(
                style
                    .properties
                    .get("transform")
                    .and_then(|s| twilight_theme::native_style::keyframes::Transform::parse(s)),
            ),
        )
    }
}
fn rgb_hex(c: Hsla) -> String {
    let c: Rgba = c.into();
    format!(
        "#{:02x}{:02x}{:02x}",
        (c.r * 255.).round() as u8,
        (c.g * 255.).round() as u8,
        (c.b * 255.).round() as u8
    )
}
fn sprite_svg(kind: &str, accent: &str, cyan: &str, ink: &str, paper: &str) -> String {
    let body = match kind {
        "orbit" => format!(
            r##"<circle cx="96" cy="96" r="83.5" fill="none" stroke="{ink}" stroke-opacity=".14" stroke-dasharray="3 3"/><circle cx="96" cy="12" r="6.5" fill="{accent}" fill-opacity=".18"/><circle cx="96" cy="12" r="4.5" fill="{accent}"/>"##
        ),
        _ => {
            let mut rings =
                format!(r##"<circle cx="96" cy="96" r="61" fill="{ink}" fill-opacity=".76"/>"##);
            for i in 0..12 {
                let r = 5. * i as f32 + 1.25;
                rings.push_str(&format!(r##"<circle cx="96" cy="96" r="{r}" fill="none" stroke="{ink}" stroke-opacity=".6" stroke-width="2.5"/>"##));
            }
            let mut sheen = String::new();
            const ANGLES: [(f32, f32); 7] = [
                (0., 0.),
                (40., 0.26),
                (88., 0.),
                (180., 0.),
                (220., 0.16),
                (268., 0.),
                (360., 0.),
            ];
            for wedge in 0..180 {
                let a = wedge as f32 * 2.;
                let b = a + 2.1;
                let [(start, l), (end, r)] = ANGLES
                    .windows(2)
                    .find(|p| a >= p[0].0 && a < p[1].0)
                    .unwrap()
                else {
                    unreachable!()
                };
                let opacity = l + (r - l) * (a + 1. - start) / (end - start);
                if opacity > 0. {
                    let point = |deg: f32| {
                        (
                            96. + 61. * deg.to_radians().sin(),
                            96. - 61. * deg.to_radians().cos(),
                        )
                    };
                    let (x, y) = point(a);
                    let (i, j) = point(b);
                    sheen.push_str(&format!(r##"<path d="M96 96L{x} {y}L{i} {j}Z" fill="{paper}" opacity="{opacity}"/>"##));
                }
            }
            format!(
                r##"<defs><filter id="shade" x="-60%" y="-60%" width="220%" height="220%"><feGaussianBlur stdDeviation="16"/></filter><linearGradient id="label"><stop stop-color="{accent}"/><stop offset=".54" stop-color="{accent}"/><stop offset="1" stop-color="{cyan}"/></linearGradient></defs><circle cx="96" cy="114" r="61" fill="{ink}" opacity=".26" filter="url(#shade)"/>{rings}<circle cx="96" cy="96" r="29" fill="url(#label)" stroke="{paper}" stroke-opacity=".24" stroke-width="3"/><g transform="translate(83.2 83.2) scale(.4)"><path d="M8 36v-5a24 24 0 0 1 48 0v5 M9 33h7v20h-3a5 5 0 0 1-5-5V37a4 4 0 0 1 1-4zm46 0h-7v20h3a5 5 0 0 0 5-5V37a4 4 0 0 0-1-4z" fill="none" stroke="{paper}" stroke-width="4" stroke-linecap="round" stroke-linejoin="round"/></g>{sheen}"##
            )
        }
    };
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="384" height="384" viewBox="-32 -32 256 256">{body}</svg>"#
    )
}
#[derive(IntoElement)]
struct Spin {
    kind: &'static str,
    policy: u32,
}
impl RenderOnce for Spin {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = twilight_ui::ActiveThemeState::for_window(w, cx)
            .cloned()
            .unwrap_or_default();
        let scope = motion_document(w, cx);
        let style = scope.current_style();
        let color = |key: &str, fallback: Hsla| {
            style
                .variables
                .get(key)
                .and_then(|v| twilight_ui::parse_css_color(v))
                .unwrap_or(fallback)
        };
        let (a, c, i, p) = (
            rgb_hex(color("--te-primary-500", theme.palette.primary)),
            rgb_hex(color("--te-accent-cyan", theme.palette.primary)),
            rgb_hex(color("--tls-ink", theme.palette.fg)),
            rgb_hex(color("--te-card-bg", theme.palette.card_bg)),
        );
        let frame = css_motion::timeline(
            SharedString::from(format!("tls-spin-{}", self.kind)),
            &style.animations,
            self.policy,
            w,
            cx,
        );
        let source = ImageSource::Image(Arc::new(Image::from_bytes(
            ImageFormat::Svg,
            sprite_svg(self.kind, &a, &c, &i, &p).into_bytes(),
        )));
        let original = if self.kind == "orbit" { 168. } else { 122. };
        #[cfg(windows)]
        {
            let cache = w
                .use_keyed_state(
                    SharedString::from(format!("tls-texture-{}", self.kind)),
                    cx,
                    |_, _| twilight_gpu_fx::cover_mipmap::CoverMipmapCache::default(),
                )
                .read(cx)
                .clone();
            let image = source.use_data(None, w, cx).and_then(Result::ok);
            canvas(
                |_, _, _| (),
                move |b, _, w, cx| {
                    let Some(image) = image else { return };
                    let side = b.size.width.as_f32() * 256. / original;
                    let angle = frame
                        .sample([original, original])
                        .transform
                        .map_or(0., |v| v[4]);
                    let clip = w.content_mask().bounds;
                    super::legacy_collage::paint_cover(
                        &image,
                        0,
                        cache,
                        clip,
                        b.center(),
                        side,
                        0.,
                        angle,
                        1.,
                        w,
                    );
                    if cx
                        .try_global::<twilight_ui::audit::NativeUiAudit>()
                        .is_some()
                    {
                        cx.global_mut::<twilight_ui::audit::NativeUiAudit>()
                            .values
                            .insert(
                                format!("tls-spin-{}", self.kind),
                                serde_json::json!([angle, original]).to_string(),
                            );
                    }
                },
            )
            .absolute()
            .inset_0()
            .into_any_element()
        }
        #[cfg(not(windows))]
        {
            img(source).size_full().into_any_element()
        }
    }
}
#[derive(IntoElement)]
struct Bar {
    ix: usize,
    policy: u32,
}
impl RenderOnce for Bar {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let style = motion_document(w, cx).current_style();
        let f = css_motion::timeline(
            ("loading-eq", self.ix),
            &style.animations,
            self.policy,
            w,
            cx,
        );
        let colors: Vec<_> = ["--te-primary-400", "--te-primary-500"]
            .iter()
            .map(|k| {
                style
                    .variables
                    .get(*k)
                    .and_then(|s| twilight_ui::parse_css_color(s))
                    .unwrap_or_else(|| rgb(0x4475ad).into())
            })
            .collect();
        canvas(
            |_, _, _| (),
            move |b, _, w, _| {
                let p = f.sample([b.size.width.as_f32(), b.size.height.as_f32()]);
                let scale = p.transform.map_or(1., |t| t[3]);
                let h = b.size.height * scale;
                w.paint_quad(
                    fill(
                        Bounds::new(point(b.left(), b.bottom() - h), size(b.size.width, h)),
                        linear_gradient(
                            180.,
                            linear_color_stop(colors[0], 0.),
                            linear_color_stop(colors[1], 1.),
                        ),
                    )
                    .corner_radii(px(2.)),
                );
            },
        )
        .absolute()
        .inset_0()
    }
}
#[derive(IntoElement)]
struct SoftOrb {
    side: f32,
}
impl RenderOnce for SoftOrb {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let style = motion_document(w, cx).current_style();
        let ink = style
            .properties
            .get("background-color")
            .and_then(|s| twilight_ui::parse_css_color(s))
            .unwrap_or_else(|| rgb(0x2463d4).opacity(0.16).into());
        let blur = style
            .properties
            .get("filter")
            .and_then(|s| {
                s.strip_prefix("blur(")?
                    .strip_suffix("px)")?
                    .parse::<f32>()
                    .ok()
            })
            .unwrap_or(56.);
        let padding = (3. * blur).ceil();
        let extent = self.side + 2. * padding;
        let mid = extent / 2.;
        let xml = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{extent}" height="{extent}" viewBox="0 0 {extent} {extent}"><defs><filter id="fog" filterUnits="userSpaceOnUse" x="0" y="0" width="{extent}" height="{extent}"><feGaussianBlur stdDeviation="{blur}"/></filter></defs><circle cx="{mid}" cy="{mid}" r="{}" fill="{}" fill-opacity="{}" filter="url(#fog)"/></svg>"##,
            self.side / 2.,
            rgb_hex(ink),
            ink.a
        );
        let src = ImageSource::Image(Arc::new(Image::from_bytes(
            ImageFormat::Svg,
            xml.into_bytes(),
        )));
        let image = src.use_data(None, w, cx).and_then(Result::ok);
        canvas(
            |_, _, _| (),
            move |b, _, w, _| {
                if let Some(im) = image {
                    let scale = b.size.width.as_f32() / self.side;
                    let pad = px(padding * scale);
                    let r = Bounds::new(
                        b.origin - point(pad, pad),
                        b.size + size(pad * 2., pad * 2.),
                    );
                    let _ = w.paint_image(r, r, Corners::default(), im, 0, false);
                }
            },
        )
        .absolute()
        .inset_0()
    }
}
impl RenderOnce for Stage {
    fn render(self, w: &mut Window, _: &mut App) -> impl IntoElement {
        let tier = self.policy;
        let n = |id: &str, tag: &str, classes: &[&str], div: Div| {
            Node::new(id, tag, classes, div, tier)
        };
        let mut eq = div()
            .absolute()
            .bottom(px(-18.))
            .h(px(18.))
            .flex()
            .items_end();
        for i in 0..5 {
            let el = css::semantic(C, "i", &[]);
            eq = eq.child(
                css::node(
                    div()
                        .relative()
                        .w(px(4.))
                        .h(relative([0.46, 0.90, 0.64, 1., 0.52][i]))
                        .child(Bar {
                            ix: i,
                            policy: tier,
                        }),
                    el.clone(),
                )
                .preceding_siblings(vec![el; i])
                .paint_self(false),
            )
        }
        let mut emblem = div()
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .size(px(168.));
        emblem = emblem.child(n(
            "tls-halo",
            "span",
            &["tls-halo"],
            div().absolute().inset(px(10.)),
        ));
        for (kind, diameter) in [("orbit", 168.), ("disc", 122.)] {
            let class = format!("tls-{kind}");
            let el = css::semantic(C, "span", &[&class]);
            emblem = emblem.child(
                css::node(
                    div()
                        .absolute()
                        .size(px(diameter))
                        .child(Spin { kind, policy: tier }),
                    el,
                )
                .paint_self(false),
            );
        }
        emblem = emblem.child(n("tls-eq", "span", &["tls-eq"], eq));
        let mut dots = div().flex().items_center();
        for i in 0..3 {
            dots = dots.child(n(&format!("tls-dot-{i}"), "i", &[], div().size(px(3.5))).prior(i))
        }
        let hint = format!(
            "正在同步 {} 的歌单与收藏",
            if self.provider.is_empty() {
                "在线音源"
            } else {
                &self.provider
            }
        );
        let mut ghost = div()
            .grid()
            .grid_cols(3)
            .w_full()
            .max_w(px(520.))
            .justify_center();
        for i in 0..3 {
            let node = css::semantic(C, "span", &["tls-ghost-card"]);
            let pseudo = Semantic::pseudo(PseudoElement::After);
            let beam = Node {
                id: format!("tls-ghost-beam-{i}"),
                node: pseudo,
                prior: vec![],
                content: div().absolute().inset_0(),
                policy: tier,
                paint: true,
            };
            ghost = ghost.child(
                css::node(
                    div()
                        .relative()
                        .w_full()
                        .h(px(64.))
                        .overflow_hidden()
                        .child(beam),
                    node.clone(),
                )
                .preceding_siblings(vec![node; i]),
            );
        }
        let root = div()
            .w_full()
            .relative()
            .min_h(px(
                (w.viewport_size().height.as_f32() * 0.58).clamp(420., 560.)
            ))
            .overflow_hidden()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .child({
                let mut a = n(
                    "tls-orb-a",
                    "div",
                    &["tls-orb", "tls-orb-a"],
                    div()
                        .absolute()
                        .size(px(360.))
                        .left(px(-100.))
                        .top(px(-140.))
                        .child(SoftOrb { side: 360. }),
                );
                a.paint = false;
                a
            })
            .child({
                let mut b = n(
                    "tls-orb-b",
                    "div",
                    &["tls-orb", "tls-orb-b"],
                    div()
                        .absolute()
                        .size(px(320.))
                        .right(px(-90.))
                        .bottom(px(-120.))
                        .child(SoftOrb { side: 320. }),
                );
                b.paint = false;
                b
            })
            .child(n("tls-emblem", "div", &["tls-emblem"], emblem))
            .child({
                let mut title = n(
                    "tls-title",
                    "h2",
                    &["tls-title"],
                    div()
                        .line_height(px((w.viewport_size().width.as_f32() * 0.028)
                            .clamp(24., 32.)
                            * 1.18))
                        .child(twilight_pages::css_wrapping_label(
                            "stream-library-loading-title",
                            "正在加载音乐库",
                        )),
                );
                title.node = title.node.baseline("line-height", "1.18");
                title
            })
            .child(n(
                "tls-hint",
                "p",
                &["tls-hint"],
                div().flex().items_center().child(hint).child(n(
                    "tls-dots",
                    "span",
                    &["tls-dots"],
                    dots,
                )),
            ))
            .child(n(
                "tls-progress",
                "div",
                &["tls-progress"],
                div().w(px(300.)).relative().child(n(
                    "tls-progress-beam",
                    "span",
                    &["tls-progress-beam"],
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .bottom_0()
                        .w(relative(0.38)),
                )),
            ))
            .child(n("tls-ghost", "div", &["tls-ghost"], ghost));
        n("tls-stage", "div", &["tls-stage"], root)
    }
}
