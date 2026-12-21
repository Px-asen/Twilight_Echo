//! Vue's simultaneous keyed mini artwork and background transitions. Keep every
//! still-visible leaving source in paint order; playback state always advances.
use super::*;
use gpui::App;
use twilight_model::MotionPreference as Mode;
use twilight_ui::CubicBezier;
use twilight_ui::surface_motion::WindowMotionExt as _;

#[derive(Clone, Eq, PartialEq)]
pub(super) struct Key(pub String, pub Option<Arc<str>>);
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Kind {
    Art,
    Backdrop,
}
#[derive(Clone, Copy)]
enum Phase {
    Still,
    In(f64),
    Out { since: f64, alpha: f32, scale: f32 },
}
struct Entry<T> {
    key: Key,
    value: T,
    phase: Phase,
}
pub(super) struct Switch<T> {
    entries: Vec<Entry<T>>,
}
impl<T> Default for Switch<T> {
    fn default() -> Self {
        Self { entries: vec![] }
    }
}
const EASE: CubicBezier = CubicBezier {
    x1: 0.25,
    y1: 0.1,
    x2: 0.25,
    y2: 1.,
};
const OUT: CubicBezier = CubicBezier {
    x1: 0.22,
    y1: 1.,
    x2: 0.36,
    y2: 1.,
};
const STRONG: CubicBezier = CubicBezier {
    x1: 0.23,
    y1: 1.,
    x2: 0.32,
    y2: 1.,
};
#[derive(Clone)]
pub(super) struct Frame<T> {
    pub key: Key,
    pub data: T,
    pub alpha: f32,
    pub scale: f32,
}
fn measure(p: Phase, t: f64, kind: Kind, mode: Mode) -> (f32, f32, bool) {
    let (duration, curve) = if mode == Mode::Reduced {
        (120., STRONG)
    } else if kind == Kind::Art {
        (420., EASE)
    } else {
        (400., OUT)
    };
    let zoom = mode == Mode::Full && kind == Kind::Art;
    match p {
        Phase::Still => (1., 1., true),
        Phase::In(start) => {
            let ms = (t - start).max(0.) as f32;
            (
                curve.sample(ms / duration),
                if zoom {
                    1. + 0.06 * (1. - OUT.sample(ms / 520.))
                } else {
                    1.
                },
                ms >= if zoom { 520. } else { duration },
            )
        }
        Phase::Out {
            since,
            alpha,
            scale,
        } => {
            let ms = (t - since).max(0.) as f32;
            let d = (duration * alpha).max(1.);
            (
                alpha * (1. - curve.sample(ms / d)),
                if zoom {
                    1. + (scale - 1.) * (1. - OUT.sample(ms / 520.))
                } else {
                    1.
                },
                ms >= d,
            )
        }
    }
}
impl<T: Clone> Switch<T> {
    pub fn key(&self, id: &str, url: Option<&str>) -> Key {
        self.entries
            .last()
            .filter(|e| e.key.0 == id && e.key.1.as_deref() == url)
            .map(|e| e.key.clone())
            .unwrap_or_else(|| Key(id.into(), url.map(Arc::from)))
    }
    pub fn value(&self, key: &Key) -> Option<T> {
        self.entries
            .last()
            .filter(|e| e.key == *key)
            .map(|e| e.value.clone())
    }
    pub fn update(
        &mut self,
        key: Key,
        value: T,
        t: f64,
        kind: Kind,
        mode: Mode,
    ) -> (Vec<Frame<T>>, bool) {
        if self.entries.is_empty() || mode == Mode::Off {
            self.entries.clear();
            self.entries.push(Entry {
                key,
                value,
                phase: Phase::Still,
            });
        } else if self.entries.last().is_some_and(|e| e.key == key) {
            self.entries.last_mut().unwrap().value = value;
        } else {
            if let Some(e) = self.entries.last_mut() {
                let (a, s, _) = measure(e.phase, t, kind, mode);
                e.phase = Phase::Out {
                    since: t,
                    alpha: a,
                    scale: s,
                };
            }
            self.entries.retain(|e| e.key != key);
            self.entries.push(Entry {
                key,
                value,
                phase: Phase::In(t),
            });
        }
        let mut active = false;
        self.entries.retain_mut(|e| {
            let (_, _, done) = measure(e.phase, t, kind, mode);
            if done {
                if matches!(e.phase, Phase::Out { .. }) {
                    return false;
                }
                e.phase = Phase::Still;
            } else {
                active = true;
            }
            true
        });
        (
            self.entries
                .iter()
                .map(|e| {
                    let (alpha, scale, _) = measure(e.phase, t, kind, mode);
                    Frame {
                        key: e.key.clone(),
                        data: e.value.clone(),
                        alpha,
                        scale,
                    }
                })
                .collect(),
            active,
        )
    }
}
pub(super) fn artwork(
    frames: Vec<Frame<Option<gpui::ImageSource>>>,
    edge: f32,
    radius: f32,
    profile: &MiniPlayerThemeProfile,
    dark: bool,
    porcelain: bool,
) -> Div {
    let (a, b) = if porcelain {
        (0xe9e5ff, 0xdce7ff)
    } else {
        (0x26343b, 0x10171d)
    };
    let mut wrapper =
        editor::art_frame(edge, radius, profile)
            .relative()
            .bg(gpui::linear_gradient(
                145.,
                gpui::linear_color_stop(gpui::rgb(a), 0.),
                gpui::linear_color_stop(gpui::rgb(b), 1.),
            ));
    for f in frames {
        let src = f.data;
        let fallback = editor::art_fallback(dark);

        wrapper = wrapper.child(
            gpui::canvas(
                move |_, w, cx| {
                    let data = match src.as_ref().and_then(|s| s.use_data(None, w, cx)) {
                        Some(Ok(im)) => Some(im),
                        None if src.is_some() => None,
                        _ => gpui::ImageSource::Image(fallback.clone())
                            .use_data(None, w, cx)
                            .and_then(Result::ok),
                    }?;
                    if data.frame_count() == 0 {
                        return None;
                    }
                    let holder = w.use_keyed_state(
                        SharedString::from(format!("mini-art-frames-{:?}", data.id)),
                        cx,
                        |_, _| {
                            std::cell::RefCell::new(
                                twilight_ui::cover_sampling::CoverAnimation::default(),
                            )
                        },
                    );
                    let ix = holder.read(cx).borrow_mut().frame(&data, w, cx);
                    Some((data, ix))
                },
                move |b, data, w, _| {
                    if let Some((im, ix)) = data {
                        let expanded = gpui::Bounds::centered_at(
                            b.center(),
                            gpui::size(b.size.width * f.scale, b.size.height * f.scale),
                        );
                        let fit = gpui::ObjectFit::Cover.get_bounds(expanded, im.size(ix));
                        w.paint_opacity_layer(f.alpha, |w| {
                            let _ = w.paint_image_subpixel(b, fit, px(radius).into(), im, ix, false);
                        });
                    }
                },
            )
            .absolute()
            .inset_0()
            .size_full(),
        );
    }
    wrapper
}
#[cfg(feature = "visual-tests")]
pub(super) fn record<T>(label: &str, layers: &[Frame<T>], moving: bool, cx: &mut App) {
    if cx
        .try_global::<twilight_ui::audit::NativeUiAudit>()
        .is_some()
    {
        cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert(label.into(),serde_json::json!({"moving":moving,"layers":layers.iter().map(|v|serde_json::json!({"id":v.key.0,"cover":v.key.1.is_some(),"alpha":v.alpha,"zoom":v.scale})).collect::<Vec<_>>()}).to_string());
    }
}
