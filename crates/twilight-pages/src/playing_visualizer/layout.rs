//! Match the reference's centered 16:9 instrument plate rather than stretching
//! its circles to the player window. The grid wallpaper still fills the client.
#[derive(Clone, Copy, Debug)]
pub(super) struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self {
            x,
            y,
            w: w.max(0.),
            h: h.max(0.),
        }
    }
    pub fn centered(cx: f32, cy: f32, w: f32, h: f32) -> Self {
        Self::new(cx - w * 0.5, cy - h * 0.5, w, h)
    }
    pub fn cx(self) -> f32 {
        self.x + self.w * 0.5
    }
    pub fn cy(self) -> f32 {
        self.y + self.h * 0.5
    }
}
#[derive(Clone, Copy, Debug)]
pub(super) struct Plate {
    pub radar: Rect,
    pub cover: Rect,
    pub transport: [Rect; 3],
    pub controls: Rect,
    pub data: Rect,
}
impl Plate {
    pub fn fit(w: f32, h: f32) -> Self {
        let pw = w.min(h * 16. / 9.).min(1920.);
        let ph = (w * 9. / 16.).min(h).min(1080.);
        let x = (w - pw) * 0.5 + w * 0.05;
        let y = (h - ph) * 0.5 + w * 0.04;
        let height = (ph - w * 0.07).max(0.);
        let lw = (pw - w * 0.1) * 0.37;
        let offset = (w * 0.024).clamp(18., 42.);
        let inner = (lw - (w * 0.016).clamp(12., 28.) - offset).max(0.);
        let d = inner.min(h - 230.).clamp(0., 600.);
        let cx = x + (w * 0.016).clamp(12., 28.) + (inner - offset) * 0.5;
        let small = w <= 900.;
        let main = if small {
            (w * 0.08).clamp(52., 72.)
        } else {
            84.
        };
        let side = if small {
            (w * 0.071).clamp(44., 64.)
        } else {
            74.
        };
        let gap = if small {
            (w * 0.02).clamp(8., 18.)
        } else {
            52.
        };
        let ch = if small { main + 10. } else { 120. };
        let margin = if small {
            (w * 0.0425).clamp(20., 38.)
        } else {
            58.
        };
        let top = y + (height - d - margin - ch) * 0.5 + if small { 0. } else { 28. };
        let radar = Rect::centered(cx, top + d * 0.5, d, d);
        let cover = Rect::centered(cx, radar.cy(), d * 0.66, d * 0.66);
        let controls = Rect::centered(cx, top + d + margin + ch * 0.5, inner.min(430.), ch);
        let pad = gap + (main + side) * 0.5;
        let transport = [
            Rect::centered(cx - pad, controls.cy(), side, side),
            Rect::centered(cx, controls.cy(), main, main),
            Rect::centered(cx + pad, controls.cy(), side, side),
        ];
        Self {
            radar,
            cover,
            transport,
            controls,
            data: Rect::new(x + lw + 20., y, (pw - w * 0.1 - lw - 20.).max(0.), height),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn instrument_and_controls_fit_the_measured_reference() {
        // At 150% DPI the 1325-device-pixel client is 883⅓ logical pixels high.
        let p = Plate::fit(1496., 1325. / 1.5);
        for (a, b) in [
            (p.radar.x, 80.77),
            (p.radar.y, 168.97),
            (p.radar.w, 438.34),
            (p.cover.x, 155.29),
            (p.controls.y, 665.31),
            (p.transport[0].x, 131.95),
            (p.transport[1].w, 84.),
            (p.data.x, 592.96),
            (p.data.w, 828.24),
            (p.data.h, 736.79),
        ] {
            assert!((a - b).abs() < 0.1, "{a} vs {b}")
        }
    }
    #[test]
    fn narrow_plate_preserves_the_circle_and_reduces_the_transport() {
        let p = Plate::fit(760., 650.);
        assert!(p.transport[1].w < 84.);
        assert_eq!(p.cover.w, p.cover.h);
        assert!((p.cover.cx() - p.controls.cx()).abs() < 0.001)
    }
}
