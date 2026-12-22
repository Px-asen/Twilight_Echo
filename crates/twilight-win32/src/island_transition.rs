use std::time::{Duration, Instant};

pub const DYNAMIC_ISLAND_SHAPE_TRANSITION_MS: f64 = 520.0;

/// Tracks the 520ms square-region transition guard while Dynamic Island expands so the OS's binary
/// corner mask never clips the antialiased GPU curve mid-animation.
#[derive(Debug, Default)]
pub struct DynamicIslandShapeTransition {
    expanded: bool,
    square_until: Option<Instant>,
}

impl DynamicIslandShapeTransition {
    pub fn set_expanded(&mut self, expanded: bool, motion_scale: f64) -> bool {
        self.expanded = expanded;
        let ms = (DYNAMIC_ISLAND_SHAPE_TRANSITION_MS * motion_scale.max(0.0)).round() as u64;
        if expanded && ms > 0 {
            self.square_until = Some(Instant::now() + Duration::from_millis(ms));
            true
        } else {
            self.square_until = None;
            false
        }
    }

    pub fn should_use_square_corners(&mut self) -> bool {
        if !self.expanded {
            self.square_until = None;
            return false;
        }
        if let Some(deadline) = self.square_until {
            if Instant::now() < deadline {
                return true;
            }
            self.square_until = None;
        }
        false
    }
}
