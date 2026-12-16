//! Direct Rust port of `apple-like-waves/web/packages/canvas/src/geometry.ts`.

/// Frame of one capsule bar inside the visualizer bounds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CapsuleRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub corner_radius: f64,
}

/// Geometric metrics for laying out and rendering capsule bars.
#[derive(Debug, Clone, Copy)]
pub struct CapsuleMetrics {
    pub bar_width: f64,
    pub spacing: f64,
    pub min_height: f64,
    pub max_bar_height: f64,
    pub origin_x: f64,
    pub center_y: f64,
    pub corner_radius: f64,
    pub width_expansion: f64,
}

impl CapsuleMetrics {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        bar_width: f64,
        spacing: f64,
        min_height: f64,
        max_bar_height: f64,
        origin_x: f64,
        center_y: f64,
        corner_radius: f64,
        width_expansion: f64,
    ) -> Self {
        Self {
            bar_width,
            spacing,
            min_height,
            max_bar_height,
            origin_x,
            center_y,
            corner_radius,
            width_expansion,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn centered(
        bounds_width: f64,
        bounds_height: f64,
        count: usize,
        capsule_width: f64,
        capsule_spacing: f64,
        max_height_ratio: f64,
        width_expansion: f64,
    ) -> Self {
        let n = count.max(1) as f64;
        let total_width = n * capsule_width + (n - 1.0).max(0.0) * capsule_spacing;
        Self::new(
            capsule_width,
            capsule_spacing,
            capsule_width,
            bounds_height * max_height_ratio,
            (bounds_width - total_width) * 0.5,
            bounds_height * 0.5,
            capsule_width * 0.5,
            width_expansion,
        )
    }

    pub fn frame(&self, index: usize, normalized_height: f64) -> CapsuleRect {
        let value = normalized_height.clamp(0.0, 1.0);
        let height = self.min_height + (self.max_bar_height - self.min_height) * value;
        let width = self.bar_width * (1.0 + self.width_expansion * value);
        let center_x =
            self.origin_x + index as f64 * (self.bar_width + self.spacing) + self.bar_width * 0.5;
        CapsuleRect {
            x: center_x - width * 0.5,
            y: self.center_y - height * 0.5,
            width,
            height,
            corner_radius: width * 0.5,
        }
    }
}
