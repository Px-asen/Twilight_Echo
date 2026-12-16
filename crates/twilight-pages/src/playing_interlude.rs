//! The lyric timeline owns whether an interlude exists. The three span animations
//! share its mount time, not the audio clock (CSS continues while paused).
use super::css;
use gpui::{prelude::*, *};
use std::{cell::Cell, rc::Rc, sync::LazyLock, time::Instant};
use twilight_theme::native_style::{ElementTree, NativeStylesheet, keyframes::Effect};

static PULSE: LazyLock<[Effect; 3]> = LazyLock::new(|| {
    let sheet = NativeStylesheet::parse_cached("").expect("bundled PlayingMusic.css");
    let mut tree = ElementTree::default();
    let dots = tree.push(css::semantic("div", &["lyric-interlude-dots"]), None);
    let ids: [usize; 3] =
        std::array::from_fn(|_| tree.push(css::semantic("span", &[]), Some(dots)));
    tree.index_children(dots);
    ids.map(|i| {
        sheet
            .compute(&tree, i, &Default::default())
            .animations
            .into_iter()
            .find(|e| e.name.starts_with("lyric-interlude-pulse"))
            .expect("bundled interlude pulse")
    })
});
pub struct InterludeSample(pub f32);
impl Global for InterludeSample {}
#[derive(IntoElement)]
pub(super) struct Dots {
    pub top: f32,
    pub playing_motion: bool,
}
impl RenderOnce for Dots {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let started = w
            .use_keyed_state("playing-interlude-pulse", cx, |_, _| {
                Rc::new(Cell::new(None::<Instant>))
            })
            .read(cx)
            .clone();
        let elapsed = if self.playing_motion {
            let now = Instant::now();
            let t = started.get().unwrap_or(now);
            started.set(Some(t));
            if w.is_visible() {
                w.request_animation_frame()
            }
            cx.try_global::<InterludeSample>()
                .map_or_else(|| now.duration_since(t).as_secs_f32() * 1000., |s| s.0)
        } else {
            started.set(None);
            0.
        };
        let theme = twilight_ui::ActiveThemeState::for_window(w, cx).map(|t| t.playback_theme());
        let parent = twilight_ui::native_style_scope::current(w, cx)
            .map(|v| v.compute(css::semantic("div", &["lyric-interlude-dots"])));
        let ink = parent
            .as_ref()
            .and_then(|p| p.variables.get("--te-playback-lyric-active-text"))
            .and_then(|v| twilight_ui::parse_css_color(v))
            .or_else(|| theme.and_then(|t| t.tokens.color_opt("--te-playback-lyric-active-text")))
            .unwrap_or(Hsla::white());
        let gap = 0.35
            * parent.as_ref().map_or_else(
                || w.text_style().font_size.to_pixels(w.rem_size()).as_f32(),
                |p| p.font_px,
            );
        let diameter = (w.viewport_size().height.as_f32() * 0.008).clamp(6., 12.);
        let full = self.playing_motion;
        canvas(
            |_, _, _| (),
            move |bounds, _, w, cx| {
                let mid = bounds.center().x;
                let audited = cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some();
                let mut report = Vec::new();
                for (i, effect) in PULSE.iter().enumerate() {
                    let pose = if full {
                        let viewport = w.viewport_size();
                        effect.sample(elapsed, [diameter; 2], [viewport.width.as_f32(), viewport.height.as_f32()])
                    } else {
                        Default::default()
                    };
                    let [_, _, scale, _, _] = pose.transform.unwrap_or([0., 0., 1., 1., 0.]);
                    let alpha = pose.opacity.unwrap_or(0.5);
                    let d = px(diameter * scale);
                    let center = point(mid + px((i as f32 - 1.) * (diameter + gap)), bounds.top() + px(diameter * 0.5));
                    let b = Bounds::centered_at(center, size(d, d));
                    w.paint_quad(fill(b, ink.opacity(alpha)).corner_radii(d * 0.5));
                    if audited {
                        report.push(serde_json::json!({"x": b.left().as_f32(), "y": b.top().as_f32(), "size": d.as_f32(), "alpha": alpha}));
                    }
                }
                if audited {
                    cx.global_mut::<twilight_ui::audit::NativeUiAudit>()
                        .values.insert("pm-interlude".into(), serde_json::to_string(&report).unwrap());
                }
            }
        ).absolute().left_0().right_0().top(px(self.top)).h(px(diameter))
    }
}
