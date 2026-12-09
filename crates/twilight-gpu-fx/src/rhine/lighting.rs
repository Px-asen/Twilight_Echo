//! Original Rhine 0.2.9 light laboratory values and critically damped ribbon.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Lighting {
    pub mode: String,
    pub strength: f32,
    pub day_gain: f32,
    pub width: f32,
    pub offset: f32,
    pub fill: f32,
    pub transition_duration: f32,
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}
impl Default for Lighting {
    fn default() -> Self {
        Self {
            mode: "guided".into(),
            strength: 1.3,
            day_gain: 11.,
            width: 1.35,
            offset: 0.3,
            fill: 1.,
            transition_duration: 1.1,
            extra: Default::default(),
        }
    }
}
impl Lighting {
    pub fn baseline() -> Self {
        Self {
            mode: "baseline".into(),
            strength: 1.,
            width: 1.,
            offset: 0.,
            transition_duration: 1.2,
            ..Default::default()
        }
    }
    pub fn normalize(&mut self) {
        if !matches!(
            self.mode.as_str(),
            "baseline" | "area" | "guided" | "hybrid"
        ) {
            self.mode = "guided".into();
        }
        let defaults = Self::default();
        for (value, fallback, min, max) in [
            (&mut self.strength, defaults.strength, 0., 2.),
            (&mut self.day_gain, 11., 0., 20.),
            (&mut self.width, 1.35, 0.6, 2.5),
            (&mut self.offset, 0.3, -6., 6.),
            (&mut self.fill, 1., 0., 1.),
            (&mut self.transition_duration, 1.1, 0.4, 2.4),
        ] {
            *value = if value.is_finite() {
                (*value).clamp(min, max)
            } else {
                fallback
            };
        }
    }
    pub fn mode_index(&self) -> f32 {
        match self.mode.as_str() {
            "area" => 1.,
            "guided" => 2.,
            "hybrid" => 3.,
            _ => 0.,
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct RibbonMotion {
    pub value: f32,
    velocity: f32,
}
impl RibbonMotion {
    pub fn step(&mut self, target: f32, dt: f32, duration: f32, snap: bool) {
        if snap {
            self.value = target;
            self.velocity = 0.;
            return;
        }
        let from = self.value;
        let delta = target - from;
        if delta == 0. {
            self.velocity = 0.;
            return;
        }
        let rate = 4.7438645 / duration;
        let sign = delta.signum();
        let velocity = (self.velocity * sign).max(0.).min(rate * delta.abs()) * sign;
        let impulse = velocity - rate * delta;
        let decay = (-rate * dt.max(0.)).exp();
        let candidate = target + (-delta + impulse * dt) * decay;
        self.value = candidate.clamp(from.min(target), from.max(target));
        self.velocity = if self.value == target || self.value != candidate {
            0.
        } else {
            (velocity - rate * impulse * dt) * decay
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn source_ranges_and_unknown_preferences_survive() {
        let mut value:Lighting=serde_json::from_value(serde_json::json!({"mode":"hybrid","strength":9,"dayGain":-4,"width":0,"offset":99,"fill":2,"transitionDuration":9,"row":{"mode":"baseline"}})).unwrap();
        value.normalize();
        assert_eq!(
            (
                value.strength,
                value.day_gain,
                value.width,
                value.offset,
                value.fill,
                value.transition_duration
            ),
            (2., 0., 0.6, 6., 1., 2.4)
        );
        assert_eq!(
            serde_json::to_value(value).unwrap()["row"]["mode"],
            "baseline"
        );
    }
    #[test]
    fn ribbon_retargets_without_overshoot_and_duration_changes_speed() {
        let mut fast = RibbonMotion::default();
        let mut slow = RibbonMotion::default();
        fast.step(5., 0.2, 0.4, false);
        slow.step(5., 0.2, 2.4, false);
        assert!(fast.value > slow.value && fast.value < 5.);
        let before = fast.value;
        fast.step(-1., 0.1, 1.1, false);
        assert!(fast.value < before && fast.value >= -1.);
        fast.step(8., 0.1, 1.1, true);
        assert_eq!(fast.value, 8.);
    }
}
