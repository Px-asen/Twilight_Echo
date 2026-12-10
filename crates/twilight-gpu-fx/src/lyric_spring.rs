//! Closed-form analytic second-order damped spring solver for AMLL lyric motion
//! (exact port of `src/renderer/src/utils/lyricSpring.ts`).
//!
//! Preserves momentum seamlessly across mid-flight retargets and maintains non-resetting
//! cascade delay queues for staggered per-line departures.

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LyricSpringParams {
    pub mass: f64,
    pub damping: f64,
    pub stiffness: f64,
    pub soft: bool,
}

impl Default for LyricSpringParams {
    fn default() -> Self {
        Self {
            mass: 1.0,
            damping: 10.0,
            stiffness: 100.0,
            soft: false,
        }
    }
}

/// Vertical travel is visibly underdamped (`zeta ~= 0.72`) so lines overshoot slightly and settle.
pub const LYRIC_POS_Y_SPRING: LyricSpringParams = LyricSpringParams {
    mass: 0.9,
    damping: 13.0,
    stiffness: 90.0,
    soft: false,
};

/// Scale travels slower (`omega0 ~= 7.07` vs `10 rad/s`), giving an organic phase offset.
pub const LYRIC_SCALE_SPRING: LyricSpringParams = LyricSpringParams {
    mass: 2.0,
    damping: 25.0,
    stiffness: 100.0,
    soft: false,
};

/// Background/harmony voices settle critically/overdamped (`zeta ~= 1.414`, zero overshoot).
pub const LYRIC_BG_SCALE_SPRING: LyricSpringParams = LyricSpringParams {
    mass: 1.0,
    damping: 20.0,
    stiffness: 50.0,
    soft: false,
};

const SETTLE_EPSILON: f64 = 0.01;
const DERIVATIVE_STEP: f64 = 1e-3;

#[derive(Debug, Clone, Copy, PartialEq)]
enum AnalyticKernel {
    Constant(f64),
    OverOrCritical {
        from: f64,
        to: f64,
        delta: f64,
        angular_frequency: f64,
        leftover: f64,
    },
    Underdamped {
        from: f64,
        to: f64,
        delta: f64,
        leftover: f64,
        dfm: f64,
        dm: f64,
    },
}

impl AnalyticKernel {
    fn from_state(from: f64, velocity: f64, to: f64, params: LyricSpringParams) -> Self {
        let delta = to - from;
        let stiffness = params.stiffness.max(1e-6);
        let mass = params.mass.max(1e-6);
        let damping = params.damping.max(0.0);

        if params.soft || 1.0 <= damping / (2.0 * (stiffness * mass).sqrt()) {
            let angular_frequency = -(stiffness / mass).sqrt();
            let leftover = -angular_frequency * delta - velocity;
            Self::OverOrCritical {
                from,
                to,
                delta,
                angular_frequency,
                leftover,
            }
        } else {
            let damping_frequency = (4.0 * mass * stiffness - damping * damping).sqrt();
            let leftover = (damping * delta - 2.0 * mass * velocity) / damping_frequency;
            let dfm = (0.5 * damping_frequency) / mass;
            let dm = -(0.5 * damping) / mass;
            Self::Underdamped {
                from,
                to,
                delta,
                leftover,
                dfm,
                dm,
            }
        }
    }

    #[inline]
    fn eval(&self, t: f64) -> f64 {
        match *self {
            Self::Constant(pos) => pos,
            Self::OverOrCritical {
                from,
                to,
                delta,
                angular_frequency,
                leftover,
            } => {
                if t < 0.0 {
                    from
                } else {
                    to - (delta + t * leftover) * (t * angular_frequency).exp()
                }
            }
            Self::Underdamped {
                from,
                to,
                delta,
                leftover,
                dfm,
                dm,
            } => {
                if t < 0.0 {
                    from
                } else {
                    to - ((t * dfm).cos() * delta + (t * dfm).sin() * leftover) * (t * dm).exp()
                }
            }
        }
    }

    #[inline]
    fn velocity(&self, t: f64) -> f64 {
        match self {
            Self::Constant(_) => 0.0,
            _ => {
                (self.eval(t + DERIVATIVE_STEP) - self.eval(t - DERIVATIVE_STEP))
                    / (2.0 * DERIVATIVE_STEP)
            }
        }
    }

    #[inline]
    fn acceleration(&self, t: f64) -> f64 {
        match self {
            Self::Constant(_) => 0.0,
            _ => {
                (self.velocity(t + DERIVATIVE_STEP) - self.velocity(t - DERIVATIVE_STEP))
                    / (2.0 * DERIVATIVE_STEP)
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct QueuedTarget {
    time: f64,
    position: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct QueuedParams {
    time: f64,
    params: LyricSpringParams,
}

/// Closed-form analytical spring for a single lyric row property (`posY` or `scale`).
#[derive(Debug, Clone, PartialEq)]
pub struct LyricSpring {
    current_position: f64,
    target_position: f64,
    current_time: f64,
    params: LyricSpringParams,
    kernel: AnalyticKernel,
    queued_params: Option<QueuedParams>,
    queued_position: Option<QueuedTarget>,
}

impl LyricSpring {
    pub fn new(position: f64, params: LyricSpringParams) -> Self {
        Self {
            current_position: position,
            target_position: position,
            current_time: 0.0,
            params,
            kernel: AnalyticKernel::Constant(position),
            queued_params: None,
            queued_position: None,
        }
    }

    fn reset_solver(&mut self) {
        let velocity = self.kernel.velocity(self.current_time);
        self.current_time = 0.0;
        self.kernel = AnalyticKernel::from_state(
            self.current_position,
            velocity,
            self.target_position,
            self.params,
        );
    }

    pub fn arrived(&self) -> bool {
        (self.target_position - self.current_position).abs() < SETTLE_EPSILON
            && self.kernel.velocity(self.current_time).abs() < SETTLE_EPSILON
            && self.kernel.acceleration(self.current_time).abs() < SETTLE_EPSILON
            && self.queued_params.is_none()
            && self.queued_position.is_none()
    }

    /// Snaps immediately to `position`, clearing velocity and queued cascade state.
    pub fn set_position(&mut self, position: f64) {
        self.target_position = position;
        self.current_position = position;
        self.current_time = 0.0;
        self.queued_params = None;
        self.queued_position = None;
        self.kernel = AnalyticKernel::Constant(position);
    }

    /// Schedules movement to `position` after `delay` seconds (without resetting an
    /// already running delay timer when updated dynamically during layout shifts).
    pub fn set_target_position(&mut self, position: f64, delay: f64) {
        let target_is_unchanged = (self.target_position - position).abs() < 0.001;
        if target_is_unchanged {
            if delay <= 0.0
                || self
                    .queued_position
                    .is_none_or(|q| (q.position - position).abs() >= 1e-9)
            {
                self.queued_position = None;
            }
            return;
        }

        if delay > 0.0 {
            if let Some(queued) = &mut self.queued_position {
                queued.position = position;
                return;
            }
            self.queued_position = Some(QueuedTarget {
                time: delay,
                position,
            });
            return;
        }

        self.queued_position = None;
        self.target_position = position;
        self.reset_solver();
    }

    pub fn update_params(&mut self, params: LyricSpringParams, delay: f64) {
        if delay > 0.0 {
            self.queued_params = Some(QueuedParams {
                time: delay,
                params,
            });
            return;
        }
        self.params = params;
        self.reset_solver();
    }

    /// Advances the spring by `delta_seconds`.
    pub fn update(&mut self, delta_seconds: f64) {
        self.current_time += delta_seconds;
        self.current_position = self.kernel.eval(self.current_time);

        if let Some(mut queued) = self.queued_params {
            queued.time -= delta_seconds;
            if queued.time <= 0.0 {
                self.queued_params = None;
                self.update_params(queued.params, 0.0);
            } else {
                self.queued_params = Some(queued);
            }
        }

        if let Some(mut queued) = self.queued_position {
            queued.time -= delta_seconds;
            if queued.time <= 0.0 {
                self.queued_position = None;
                self.set_target_position(queued.position, 0.0);
            } else {
                self.queued_position = Some(queued);
            }
        }

        if self.arrived() {
            self.set_position(self.target_position);
        }
    }

    #[inline]
    pub fn current_position(&self) -> f64 {
        self.current_position
    }

    #[inline]
    pub fn target_position(&self) -> f64 {
        self.target_position
    }

    #[inline]
    pub fn destination_position(&self) -> f64 {
        self.queued_position
            .map_or(self.target_position, |q| q.position)
    }

    #[inline]
    pub fn current_velocity(&self) -> f64 {
        self.kernel.velocity(self.current_time)
    }

    #[inline]
    pub fn has_queued_work(&self) -> bool {
        self.queued_position.is_some() || self.queued_params.is_some()
    }
}
