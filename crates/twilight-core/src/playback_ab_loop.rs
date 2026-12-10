//! Occurrence-scoped A–B loop state machine and fencing helpers.

use crate::error::{CoreError, CoreResult};
use serde::{Deserialize, Serialize};
use twilight_db::queue::QueueEntryView;

/// Execution backend for an active A–B loop interval.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AbLoopMode {
    #[default]
    Off,
    Pending,
    Native,
    Soft,
}

/// Occurrence-scoped A–B loop state projected to shell/tools UI and seek bar.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AbLoopState {
    pub revision: u64,
    pub occurrence_id: Option<String>,
    pub a: Option<f64>,
    pub b: Option<f64>,
    pub mode: AbLoopMode,
    #[serde(default)]
    pub available: bool,
    #[serde(default)]
    pub error: Option<String>,
}

/// Returns `true` when `entry` represents a live radio/stream that cannot loop deterministically.
pub(crate) fn is_live_stream_entry(entry: &QueueEntryView, duration_sec: f64) -> bool {
    if entry.track.is_some() {
        return false;
    }
    if entry.track_id.starts_with("radio:") {
        return true;
    }
    let Some(raw) = entry.snapshot_json.as_deref() else {
        return false;
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(raw) else {
        return false;
    };
    if val["isLive"].as_bool() == Some(true) {
        return true;
    }
    let kind = val["kind"].as_str().or_else(|| val["source"].as_str()).unwrap_or("");
    if kind.eq_ignore_ascii_case("radio") || val["radioStationId"].is_string() {
        return true;
    }
    if !duration_sec.is_finite() || duration_sec <= 0.0 {
        for key in ["streamUrl", "url", "source"] {
            if let Some(u) = val[key].as_str()
                && (u.starts_with("http://") || u.starts_with("https://"))
            {
                return true;
            }
        }
    }
    false
}

#[derive(Debug, Clone, Default)]
pub(crate) struct AbLoopController {
    state: AbLoopState,
}

impl AbLoopController {
    pub fn state_for(&mut self, occurrence_id: Option<&str>, available: bool) -> AbLoopState {
        let occ = occurrence_id.map(str::to_string);
        if self.state.occurrence_id != occ {
            self.reset_for_occurrence(occ, available);
        } else {
            self.state.available = available;
        }
        self.state.clone()
    }

    pub fn current(&self) -> &AbLoopState {
        &self.state
    }

    pub fn reset_for_occurrence(&mut self, occurrence_id: Option<String>, available: bool) -> bool {
        let had_loop = self.state.a.is_some() || self.state.b.is_some() || self.state.mode != AbLoopMode::Off;
        if self.state.occurrence_id != occurrence_id
            || self.state.available != available
            || had_loop
            || self.state.error.is_some()
        {
            self.state.revision += 1;
        }
        self.state.occurrence_id = occurrence_id;
        self.state.a = None;
        self.state.b = None;
        self.state.mode = AbLoopMode::Off;
        self.state.available = available;
        self.state.error = None;
        had_loop
    }

    fn validate_fence(
        &mut self,
        expected_revision: u64,
        expected_occurrence_id: &str,
        current_occurrence_id: Option<&str>,
        available: bool,
        locale: crate::i18n::AppLocale,
    ) -> CoreResult<()> {
        let occ = current_occurrence_id.map(str::to_string);
        if self.state.occurrence_id != occ {
            self.reset_for_occurrence(occ, available);
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "STALE_REVISION: 播放条目已切换",
                    "STALE_REVISION: Playback item has switched",
                )
                .into(),
            ));
        }
        if current_occurrence_id != Some(expected_occurrence_id)
            || self.state.revision != expected_revision
        {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "STALE_REVISION: A-B 循环状态已过期",
                    "STALE_REVISION: A-B loop state is stale",
                )
                .into(),
            ));
        }
        self.state.available = available;
        if !available {
            let msg = crate::i18n::pick(
                locale,
                "当前曲目或直播流不支持 A-B 循环",
                "A-B loop is not supported for the current track or live stream",
            );
            self.state.error = Some(msg.into());
            return Err(CoreError::Conflict(msg.into()));
        }
        Ok(())
    }

    fn validate_position(
        pos: f64,
        duration_sec: f64,
        locale: crate::i18n::AppLocale,
    ) -> CoreResult<f64> {
        if !pos.is_finite() || pos < 0.0 {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "A-B 循环时间点无效",
                "Invalid A-B loop timestamp",
            )));
        }
        if duration_sec.is_finite() && duration_sec > 0.0 && pos > duration_sec + 0.05 {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "A-B 循环时间点超出曲目时长",
                "A-B loop timestamp exceeds track duration",
            )));
        }
        let clamped = if duration_sec.is_finite() && duration_sec > 0.0 {
            pos.min(duration_sec)
        } else {
            pos
        };
        Ok((clamped * 1_000.0).round() / 1_000.0)
    }

    pub fn prepare_set_a(
        &mut self,
        expected_revision: u64,
        expected_occurrence_id: &str,
        current_occurrence_id: Option<&str>,
        available: bool,
        position_sec: f64,
        duration_sec: f64,
    ) -> CoreResult<(Option<f64>, Option<f64>)> {
        self.prepare_set_a_for(
            expected_revision,
            expected_occurrence_id,
            current_occurrence_id,
            available,
            position_sec,
            duration_sec,
            crate::i18n::AppLocale::ZhCn,
        )
    }

    pub fn prepare_set_a_for(
        &mut self,
        expected_revision: u64,
        expected_occurrence_id: &str,
        current_occurrence_id: Option<&str>,
        available: bool,
        position_sec: f64,
        duration_sec: f64,
        locale: crate::i18n::AppLocale,
    ) -> CoreResult<(Option<f64>, Option<f64>)> {
        self.validate_fence(
            expected_revision,
            expected_occurrence_id,
            current_occurrence_id,
            available,
            locale,
        )?;
        let pos = match Self::validate_position(position_sec, duration_sec, locale) {
            Ok(p) => p,
            Err(e) => {
                self.state.error = Some(e.to_string());
                return Err(e);
            }
        };
        self.state.a = Some(pos);
        if self.state.b.is_some_and(|b| b <= pos) {
            self.state.b = None;
        }
        self.state.error = None;
        self.state.revision += 1;
        if let Some(b) = self.state.b {
            Ok((Some(pos), Some(b)))
        } else {
            self.state.mode = AbLoopMode::Pending;
            Ok((None, None))
        }
    }

    pub fn prepare_set_b(
        &mut self,
        expected_revision: u64,
        expected_occurrence_id: &str,
        current_occurrence_id: Option<&str>,
        available: bool,
        position_sec: f64,
        duration_sec: f64,
    ) -> CoreResult<(f64, f64)> {
        self.prepare_set_b_for(
            expected_revision,
            expected_occurrence_id,
            current_occurrence_id,
            available,
            position_sec,
            duration_sec,
            crate::i18n::AppLocale::ZhCn,
        )
    }

    pub fn prepare_set_b_for(
        &mut self,
        expected_revision: u64,
        expected_occurrence_id: &str,
        current_occurrence_id: Option<&str>,
        available: bool,
        position_sec: f64,
        duration_sec: f64,
        locale: crate::i18n::AppLocale,
    ) -> CoreResult<(f64, f64)> {
        self.validate_fence(
            expected_revision,
            expected_occurrence_id,
            current_occurrence_id,
            available,
            locale,
        )?;
        let pos = match Self::validate_position(position_sec, duration_sec, locale) {
            Ok(p) => p,
            Err(e) => {
                self.state.error = Some(e.to_string());
                return Err(e);
            }
        };
        let a = self.state.a.unwrap_or(0.0);
        if pos <= a {
            let msg = crate::i18n::pick(
                locale,
                "B 点必须晚于 A 点",
                "Point B must be later than Point A",
            );
            self.state.error = Some(msg.into());
            return Err(CoreError::invalid_arg(msg));
        }
        self.state.a = Some(a);
        self.state.b = Some(pos);
        self.state.error = None;
        self.state.revision += 1;
        Ok((a, pos))
    }

    pub fn commit_active_mode(&mut self, native_confirmed: bool) -> AbLoopState {
        if self.state.a.is_some() && self.state.b.is_some() {
            self.state.mode = if native_confirmed {
                AbLoopMode::Native
            } else {
                AbLoopMode::Soft
            };
        } else if self.state.a.is_some() {
            self.state.mode = AbLoopMode::Pending;
        } else {
            self.state.mode = AbLoopMode::Off;
        }
        self.state.clone()
    }

    pub fn clear_fenced(
        &mut self,
        expected_revision: Option<u64>,
        expected_occurrence_id: Option<&str>,
        current_occurrence_id: Option<&str>,
        available: bool,
    ) -> CoreResult<AbLoopState> {
        self.clear_fenced_for(
            expected_revision,
            expected_occurrence_id,
            current_occurrence_id,
            available,
            crate::i18n::AppLocale::ZhCn,
        )
    }

    pub fn clear_fenced_for(
        &mut self,
        expected_revision: Option<u64>,
        expected_occurrence_id: Option<&str>,
        current_occurrence_id: Option<&str>,
        available: bool,
        locale: crate::i18n::AppLocale,
    ) -> CoreResult<AbLoopState> {
        if let (Some(rev), Some(occ)) = (expected_revision, expected_occurrence_id) {
            self.validate_fence(rev, occ, current_occurrence_id, available, locale)?;
        }
        self.reset_for_occurrence(current_occurrence_id.map(str::to_string), available);
        Ok(self.state.clone())
    }

    /// Returns `true` when `next_pos` wrapped backward into `[a - 0.5, b + 0.1]` from near `b`.
    pub fn is_wraparound_rewind(&self, prev_observed_pos: f64, next_pos: f64) -> bool {
        if !matches!(self.state.mode, AbLoopMode::Native | AbLoopMode::Soft) {
            return false;
        }
        let (Some(a), Some(b)) = (self.state.a, self.state.b) else {
            return false;
        };
        if b <= a {
            return false;
        }
        next_pos + 0.05 < prev_observed_pos
            && next_pos >= (a - 0.5).max(0.0)
            && next_pos <= b + 0.1
            && prev_observed_pos >= a
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ab_loop_fencing_and_a_ge_b_rejection() {
        let mut ctrl = AbLoopController::default();
        let st = ctrl.state_for(Some("occ-1"), true);
        assert_eq!(st.mode, AbLoopMode::Off);
        let rev0 = st.revision;

        // Setting B <= A (default A=0.0, B=0.0) rejects without locking or changing mode.
        assert!(ctrl.prepare_set_b(rev0, "occ-1", Some("occ-1"), true, 0.0, 120.0).is_err());
        assert!(ctrl.current().error.is_some());
        assert_eq!(ctrl.current().mode, AbLoopMode::Off);

        // Set A = 30s
        let arm = ctrl.prepare_set_a(rev0, "occ-1", Some("occ-1"), true, 30.0, 120.0).unwrap();
        assert_eq!(arm, (None, None));
        let st_a = ctrl.commit_active_mode(false);
        assert_eq!(st_a.mode, AbLoopMode::Pending);
        assert_eq!(st_a.a, Some(30.0));

        // Reject B = 20s <= A (30s)
        assert!(ctrl.prepare_set_b(st_a.revision, "occ-1", Some("occ-1"), true, 20.0, 120.0).is_err());
        assert_eq!(ctrl.current().b, None);

        // Reject stale occurrence ID
        assert!(ctrl.prepare_set_b(st_a.revision, "occ-1", Some("occ-2"), true, 45.0, 120.0).is_err());

        // Valid A=30, B=45
        let st_occ2 = ctrl.state_for(Some("occ-2"), true);
        let _ = ctrl.prepare_set_a(st_occ2.revision, "occ-2", Some("occ-2"), true, 10.0, 120.0).unwrap();
        let rev_a = ctrl.current().revision;
        let (a, b) = ctrl.prepare_set_b(rev_a, "occ-2", Some("occ-2"), true, 25.0, 120.0).unwrap();
        assert_eq!((a, b), (10.0, 25.0));
        let active = ctrl.commit_active_mode(true);
        assert_eq!(active.mode, AbLoopMode::Native);
        assert!(ctrl.is_wraparound_rewind(24.98, 10.01));
        assert!(!ctrl.is_wraparound_rewind(12.0, 13.0));
    }

    #[test]
    fn live_stream_entry_recognizes_radio_station_id_and_non_finite_duration() {
        let station_entry = QueueEntryView {
            entry_id: "q-1".into(),
            position: 0,
            original_position: 0,
            track_id: "custom:1".into(),
            snapshot_json: Some(
                serde_json::json!({
                    "radioStationId": "north",
                    "duration": 24.0
                })
                .to_string(),
            ),
            track: None,
        };
        assert!(is_live_stream_entry(&station_entry, 24.0));

        let http_entry = QueueEntryView {
            entry_id: "q-2".into(),
            position: 1,
            original_position: 1,
            track_id: "http:1".into(),
            snapshot_json: Some(
                serde_json::json!({
                    "streamUrl": "http://127.0.0.1/stream.mp3"
                })
                .to_string(),
            ),
            track: None,
        };
        assert!(is_live_stream_entry(&http_entry, f64::INFINITY));
        assert!(is_live_stream_entry(&http_entry, f64::NAN));
        assert!(!is_live_stream_entry(&http_entry, 26.0));

        let radio_prefix_no_snap = QueueEntryView {
            entry_id: "q-3".into(),
            position: 2,
            original_position: 2,
            track_id: "radio:abc".into(),
            snapshot_json: None,
            track: None,
        };
        assert!(is_live_stream_entry(&radio_prefix_no_snap, 24.0));

        let radio_prefix_empty_snap = QueueEntryView {
            snapshot_json: Some("{}".into()),
            ..radio_prefix_no_snap
        };
        assert!(is_live_stream_entry(&radio_prefix_empty_snap, 24.0));
    }
}
