//! Sampling contract shared by Electron MotionTransition and its native surfaces.
use gpui::{Pixels, Point, ScenePaintSnapshot, Window};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample<const N: usize> {
    pub value: [f32; N],
    pub velocity: [f32; N],
}
impl<const N: usize> Sample<N> {
    pub fn rest(value: [f32; N]) -> Self {
        Self {
            value,
            velocity: [0.; N],
        }
    }
}

#[derive(Clone, Debug)]
pub struct Trajectory<const N: usize> {
    duration: f32,
    frames: Vec<Sample<N>>,
}
impl<const N: usize> Trajectory<N> {
    pub fn new(initial: Sample<N>, target: [f32; N], duration_ms: f32) -> Self {
        if duration_ms <= 0. {
            return Self {
                duration: 0.,
                frames: vec![Sample::rest(target)],
            };
        }
        let seconds = duration_ms / 1000.;
        let freq = 8. / seconds;
        let critical = |i: usize, t: f32| {
            let d = initial.value[i] - target[i];
            let tangent = initial.velocity[i] + freq * d;
            let decay = (-freq * t).exp();
            (
                target[i] + (d + tangent * t) * decay,
                (initial.velocity[i] - freq * tangent * t) * decay,
            )
        };
        let end: [_; N] = std::array::from_fn(|i| critical(i, seconds));
        let steps = ((duration_ms / 4.).ceil() as usize).max(2);
        let frames = (0..=steps)
            .map(|k| {
                if k == 0 {
                    return initial;
                }
                if k == steps {
                    return Sample::rest(target);
                }
                let u = k as f32 / steps as f32;
                let uu = u * u;
                let uuu = uu * u;
                let mut s = Sample::rest(target);
                for i in 0..N {
                    let (v, speed) = critical(i, u * seconds);
                    let (last, vs) = end[i];
                    let error = last - target[i];
                    s.value[i] = v - error * (3. * uu - 2. * uuu) - vs * seconds * (uuu - uu);
                    s.velocity[i] =
                        speed - error * (6. * u - 6. * uu) / seconds - vs * (3. * uu - 2. * u);
                }
                s
            })
            .collect();
        Self {
            duration: duration_ms,
            frames,
        }
    }
    pub fn sample(&self, elapsed_ms: f32) -> Sample<N> {
        let last = self.frames.len() - 1;
        if elapsed_ms >= self.duration || last == 0 {
            return self.frames[last];
        }
        let pos = elapsed_ms.max(0.) / self.duration * last as f32;
        let i = (pos as usize).min(last - 1);
        let f = pos - i as f32;
        let (a, b) = (self.frames[i], self.frames[i + 1]);
        Sample {
            value: std::array::from_fn(|j| a.value[j] + f * (b.value[j] - a.value[j])),
            velocity: std::array::from_fn(|j| a.velocity[j] + f * (b.velocity[j] - a.velocity[j])),
        }
    }
}

pub trait WindowMotionExt {
    fn paint_opacity_layer<R>(&mut self, opacity: f32, draw: impl FnOnce(&mut Window) -> R) -> R;
    fn paint_snapshot_with_opacity(
        &mut self,
        snapshot: &ScenePaintSnapshot,
        offset: Point<Pixels>,
        opacity: f32,
    );
}
impl WindowMotionExt for Window {
    fn paint_opacity_layer<R>(&mut self, opacity: f32, draw: impl FnOnce(&mut Window) -> R) -> R {
        if opacity >= 1. {
            return draw(self);
        }
        #[cfg(not(windows))]
        return self.with_element_opacity(Some(opacity.clamp(0., 1.)), draw);
        #[cfg(windows)]
        {
        let [before, after] =
            twilight_gpu_fx::lyric_viewport_mask::GroupOpacitySurface::pair(opacity);
        let bounds = self.content_mask().bounds;
        self.paint_transformed_layer(Point::default(), 1., Point::default(), |w| {
            w.paint_surface(bounds, gpui::WindowsSurfaceSource::Custom(before));
            let result = draw(w);
            w.paint_surface(bounds, gpui::WindowsSurfaceSource::Custom(after));
            result
        })
        }
    }
    fn paint_snapshot_with_opacity(
        &mut self,
        snapshot: &ScenePaintSnapshot,
        offset: Point<Pixels>,
        opacity: f32,
    ) {
        if opacity > 0. {
            self.paint_opacity_layer(opacity, |w| w.paint_snapshot(snapshot, offset));
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reverse_keeps_the_composited_sample_and_lands_at_rest() {
        let enter = Trajectory::new(Sample::rest([16., 0.]), [0., 1.], 240.);
        let mid = enter.sample(43.5);
        assert!(mid.value[0] > 0. && mid.value[0] < 16. && mid.velocity[1] > 0.);
        let leave = Trajectory::new(mid, [-10., 0.], 140.);
        assert_eq!(leave.sample(0.), mid);
        assert_eq!(leave.sample(140.), Sample::rest([-10., 0.]));
        assert_eq!(
            Trajectory::new(mid, [0., 1.], 0.).sample(0.),
            Sample::rest([0., 1.])
        );
    }
}
