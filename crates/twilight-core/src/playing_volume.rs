use super::*;
use std::time::{Duration, Instant};

/// `transport_serial` orders commands. Publish one coherent gain after native acknowledgement;
/// never hold the gain lock across router calls or settings I/O.
#[derive(Clone, Copy)]
pub(super) struct GainState {
    pub(super) level: f64,
    pub(super) fade: f64,
    ceiling: f64,
    last_audible: f64,
    saved: f64,
    pending: Option<(f64, Option<Instant>)>,
    movie_leases: usize,
}

impl GainState {
    pub(super) fn new(settings: &AppSettings) -> Self {
        let ceiling = settings.audio_device_profiles.volume_ceiling;
        let level = settings.software_volume.clamp(0., ceiling);
        Self {
            level,
            ceiling,
            fade: 1.,
            saved: settings.software_volume,
            last_audible: if level > 0. {
                level
            } else {
                crate::DEFAULT_SOFTWARE_VOLUME
            },
            pending: None,
            movie_leases: 0,
        }
    }

    pub(super) fn effective(self) -> f64 {
        if self.movie_leases > 0 {
            0.
        } else {
            self.level * self.fade
        }
    }

    fn set_level(&mut self, requested: f64) {
        self.level = if requested.is_finite() {
            requested.clamp(0., self.ceiling)
        } else {
            0.
        };
        if self.level > 0. {
            self.last_audible = self.level;
        }
    }

    pub(super) fn apply_settings(&mut self, settings: &AppSettings) -> f64 {
        self.ceiling = settings.audio_device_profiles.volume_ceiling;
        // Settings normalization clamps the *saved* volume to a new ceiling. That is
        // not a request to raise a quieter live slider still waiting to be saved.
        if self.saved != settings.software_volume {
            if self.pending.is_none() || self.saved.min(self.ceiling) != settings.software_volume {
                self.pending = None;
                self.level = settings.software_volume;
            }
            self.saved = settings.software_volume;
        }
        self.set_level(self.level);
        if let Some((volume, _)) = &mut self.pending {
            *volume = volume.min(self.ceiling);
        }
        self.effective()
    }

    pub(super) fn for_profile(mut self, ceiling: f64) -> Self {
        self.ceiling = ceiling;
        self.set_level(self.level);
        self.saved = self.level;
        self.pending = None;
        self
    }
}

pub struct MovieSongLease(pub(super) Arc<PlaybackCoordinator>);

impl Drop for MovieSongLease {
    fn drop(&mut self) {
        let p = &self.0;
        let _serial = p.transport_serial.lock();
        let gain = {
            let mut state = p.gain.lock();
            state.movie_leases -= 1;
            *state
        };
        if gain.movie_leases == 0
            && let Some(native) = p.native()
            && let Err(e) = native.router.set_desired_volume(gain.effective())
        {
            tracing::warn!(error=%e, "could not restore local song output");
        }
    }
}

impl PlaybackCoordinator {
    pub(super) fn acquire_movie_lease(
        self: &Arc<Self>,
        native: &NativeAudioStack,
    ) -> CoreResult<MovieSongLease> {
        if self.gain.lock().movie_leases == 0 {
            native.router.set_desired_volume(0.)?;
        }
        self.gain.lock().movie_leases += 1;
        Ok(MovieSongLease(self.clone()))
    }

    pub fn set_volume(&self, volume: f64) -> CoreResult<f64> {
        let _transport = self.transport_serial.lock();
        self.interrupt_desktop_stop()?;
        let mut gain = *self.gain.lock();
        gain.set_level(volume);
        if let Some(stack) = self.native.get() {
            stack.router.set_desired_volume(gain.effective())?;
        }
        if self.settings_store.get().is_some() {
            let rounded = ((gain.level * 1000.).round() / 1000.).min(gain.ceiling);
            gain.pending = Some((rounded, Some(Instant::now() + Duration::from_millis(350))));
        }
        *self.gain.lock() = gain;
        Ok(gain.level)
    }

    pub fn toggle_user_mute(&self) -> CoreResult<f64> {
        let _transport = self.transport_serial.lock();
        let gain = *self.gain.lock();
        self.set_volume(if gain.level > 0. {
            0.
        } else {
            gain.last_audible.max(0.01)
        })
    }

    pub(super) fn apply_sleep_fade_gain(&self, ratio: f64) -> CoreResult<()> {
        let mut gain = *self.gain.lock();
        gain.fade = ratio.clamp(0., 1.);
        if let Some(stack) = self.native.get() {
            stack.router.set_desired_volume(gain.effective())?;
        }
        *self.gain.lock() = gain;
        Ok(())
    }

    /// The session ticker persists settled gain even while the main window is unloaded.
    /// A rejected write keeps the pending value for a new edit or explicit shutdown retry.
    pub(crate) fn flush_volume_preference(&self, force: bool) -> CoreResult<()> {
        let _transport = self.transport_serial.lock();
        let volume = {
            let mut gain = self.gain.lock();
            let Some((volume, due)) = gain.pending.as_mut() else {
                return Ok(());
            };
            if !force && due.is_none_or(|due| Instant::now() < due) {
                return Ok(());
            }
            *due = None;
            *volume
        };
        let Some(store) = self.settings_store.get().and_then(std::sync::Weak::upgrade) else {
            return Ok(());
        };
        if (volume - store.shared_snapshot().software_volume).abs() >= 0.0005 {
            store.update(|s| s.software_volume = volume)?;
        }
        let saved = store.shared_snapshot().software_volume;
        let mut gain = self.gain.lock();
        gain.saved = saved;
        gain.pending = None;
        Ok(())
    }
}
