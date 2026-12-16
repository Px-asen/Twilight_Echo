//! Direct Rust port of `apple-like-waves/web/packages/canvas/src/spring.ts`.

/// Exact closed-form damped harmonic oscillator solver (`CapsuleSpringSolver`).
#[derive(Debug, Clone, Copy)]
pub struct CapsuleSpringSolver {
    pub response: f64,
    pub damping_fraction: f64,
}

impl Default for CapsuleSpringSolver {
    fn default() -> Self {
        Self::new(0.2282, 0.83)
    }
}

impl CapsuleSpringSolver {
    pub fn new(response: f64, damping_fraction: f64) -> Self {
        Self {
            response: response.max(0.001),
            damping_fraction: damping_fraction.max(0.0),
        }
    }

    pub fn from_duration(duration: f64, damping_fraction: f64) -> Self {
        let omega = 8.95 / duration.max(0.01);
        let response = (2.0 * std::f64::consts::PI) / omega;
        Self::new(response, damping_fraction)
    }

    pub fn step(
        position: f64,
        velocity: f64,
        target: f64,
        omega: f64,
        zeta: f64,
        dt: f64,
    ) -> (f64, f64) {
        if omega <= 0.0 || dt <= 0.0 {
            return (position, velocity);
        }
        let d0 = position - target;
        let v0 = velocity;
        let edge = 0.0001;
        if zeta < 1.0 - edge {
            let omega_d = omega * (1.0 - zeta * zeta).max(0.0).sqrt();
            let e = (-zeta * omega * dt).exp();
            let cosw = (omega_d * dt).cos();
            let sinw = (omega_d * dt).sin();
            let a = d0;
            let b = (v0 + zeta * omega * d0) / omega_d.max(1e-12);
            let d = e * (a * cosw + b * sinw);
            let v = e
                * (-zeta * omega * (a * cosw + b * sinw)
                    + omega_d * (-a * sinw + b * cosw));
            (target + d, v)
        } else if zeta <= 1.0 + edge {
            let e = (-omega * dt).exp();
            let a = d0;
            let b = v0 + omega * d0;
            let d = (a + b * dt) * e;
            let v = (b - omega * (a + b * dt)) * e;
            (target + d, v)
        } else {
            let s = (zeta * zeta - 1.0).max(0.0).sqrt();
            let r1 = -omega * (zeta - s);
            let r2 = -omega * (zeta + s);
            let denom = r2 - r1;
            let c2 = if denom.abs() > 1e-12 {
                (v0 - r1 * d0) / denom
            } else {
                0.0
            };
            let c1 = d0 - c2;
            let e1 = (r1 * dt).exp();
            let e2 = (r2 * dt).exp();
            let d = c1 * e1 + c2 * e2;
            let v = c1 * r1 * e1 + c2 * r2 * e2;
            (target + d, v)
        }
    }
}

/// Multi-bar stateful spring follower (`CapsuleSpringFollower`).
#[derive(Debug, Clone)]
pub struct CapsuleSpringFollower {
    pub count: usize,
    pub solver: CapsuleSpringSolver,
    pub positions: Vec<f64>,
    pub velocities: Vec<f64>,
}

impl CapsuleSpringFollower {
    pub fn new(count: usize, solver: CapsuleSpringSolver) -> Self {
        let count = count.max(1);
        Self {
            count,
            solver,
            positions: vec![0.0; count],
            velocities: vec![0.0; count],
        }
    }

    pub fn set_count(&mut self, new_count: usize) {
        let count = new_count.max(1);
        if count == self.count {
            return;
        }
        let mut new_positions = vec![0.0; count];
        let mut new_velocities = vec![0.0; count];
        let copy_len = count.min(self.count);
        new_positions[..copy_len].copy_from_slice(&self.positions[..copy_len]);
        new_velocities[..copy_len].copy_from_slice(&self.velocities[..copy_len]);
        self.count = count;
        self.positions = new_positions;
        self.velocities = new_velocities;
    }

    pub fn step(&mut self, targets: &[f64], raw_dt: f64) {
        let dt = raw_dt.clamp(0.0, 1.0 / 30.0);
        if dt <= 0.0 {
            return;
        }
        let omega = (2.0 * std::f64::consts::PI) / self.solver.response.max(0.001);
        let zeta = self.solver.damping_fraction;
        let max_step = 1.0 / 120.0;
        let mut remaining = dt;
        while remaining > 0.0 {
            let step_dt = remaining.min(max_step);
            let limit = self.count.min(targets.len());
            for i in 0..limit {
                let (position, velocity) = CapsuleSpringSolver::step(
                    self.positions[i],
                    self.velocities[i],
                    targets[i],
                    omega,
                    zeta,
                    step_dt,
                );
                self.positions[i] = position;
                self.velocities[i] = velocity;
            }
            remaining -= step_dt;
        }
    }

    pub fn is_settled(&self, targets: &[f64], position_epsilon: f64, velocity_epsilon: f64) -> bool {
        let limit = self.count.min(targets.len());
        for i in 0..limit {
            if (targets[i] - self.positions[i]).abs() > position_epsilon {
                return false;
            }
            if self.velocities[i].abs() > velocity_epsilon {
                return false;
            }
        }
        true
    }

    pub fn reset(&mut self, to: f64) {
        self.positions.fill(to);
        self.velocities.fill(0.0);
    }
}
