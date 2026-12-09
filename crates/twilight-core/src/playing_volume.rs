use super::*;
use std::time::{Duration, Instant};

impl PlaybackCoordinator {
    pub(crate) fn attach_volume_preferences(&self, store: &Arc<crate::settings::SettingsStore>) {
        let _ = self.volume_store.set(Arc::downgrade(store));
        self.bpm.attach_settings(store);
        self.loudnorm.attach_settings(store);
        self.provider_slots.attach_settings(store);
    }
    pub(super) fn remember_volume(&self, value: f64) {
        if self.volume_store.get().is_none() {
            return;
        }
        let volume = ((value * 1000.).round() / 1000.).clamp(0., 1.);
        *self.volume_save.lock() =
            Some((volume, Some(Instant::now() + Duration::from_millis(350))));
    }
    /// The session ticker persists settled gain even while the main window is unloaded.
    /// A rejected write keeps the pending value for a new edit or explicit shutdown retry.
    pub(crate) fn flush_volume_preference(&self, force: bool) -> CoreResult<()> {
        let _transport = self.transport_serial.lock();
        let mut pending = self.volume_save.lock();
        let Some((volume, due)) = pending.as_mut() else {
            return Ok(());
        };
        if !force && due.is_none_or(|due| Instant::now() < due) {
            return Ok(());
        }
        *due = None;
        let Some(store) = self.volume_store.get().and_then(std::sync::Weak::upgrade) else {
            return Ok(());
        };
        if (*volume - store.snapshot().software_volume).abs() >= 0.0005 {
            store.update(|s| s.software_volume = *volume)?;
        }
        *self.settings_volume.write() = store.snapshot().software_volume;
        pending.take();
        Ok(())
    }
}
