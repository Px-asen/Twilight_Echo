//! Opt-in measurements for one real native draw. Production runs leave this disabled.
use std::{cell::RefCell, time::Instant};

#[derive(Clone, Default, serde::Serialize)]
pub struct StyleProfile {
    pub computations: u64,
    /// Requested nodes already cached, excluding recursive ancestor lookups.
    pub cache_hits: u64,
    /// Whole computed styles copied by native scopes, including audit snapshots.
    pub deep_clones: u64,
    pub compute_ms: f64,
    pub context_clones: u64,
    pub context_clone_ms: f64,
}
thread_local! {
    static PROFILE: RefCell<Option<StyleProfile>> = const { RefCell::new(None) };
}
/// Begin measuring on the foreground thread immediately before drawing.
pub fn begin() {
    PROFILE.with(|profile| *profile.borrow_mut() = Some(StyleProfile::default()));
}
/// Stop measuring before serialization or GPU readback.
pub fn finish() -> Option<StyleProfile> {
    PROFILE.with(|profile| profile.borrow_mut().take())
}
pub(super) fn deep_clone() {
    PROFILE.with(|profile| {
        if let Some(profile) = profile.borrow_mut().as_mut() {
            profile.deep_clones += 1;
        }
    });
}
pub(super) enum Phase {
    Compute { cache_hit: bool },
    ContextClone,
}
pub(super) struct Measurement(Option<(Instant, Phase)>);
pub(super) fn measure(phase: Phase) -> Measurement {
    Measurement(
        PROFILE
            .with(|profile| profile.borrow().is_some())
            .then(|| (Instant::now(), phase)),
    )
}
impl Drop for Measurement {
    fn drop(&mut self) {
        if let Some((start, phase)) = &self.0 {
            PROFILE.with(|profile| {
                if let Some(profile) = profile.borrow_mut().as_mut() {
                    let ms = start.elapsed().as_secs_f64() * 1000.;
                    match phase {
                        Phase::Compute { cache_hit } => {
                            profile.computations += 1;
                            profile.cache_hits += u64::from(*cache_hit);
                            profile.compute_ms += ms;
                        }
                        Phase::ContextClone => {
                            profile.context_clones += 1;
                            profile.context_clone_ms += ms;
                        }
                    }
                }
            });
        }
    }
}
