//! Run identity and status belong to the actual scan, not the preview window's counters.
use twilight_core::maintenance::{LoudnessScanProgress, LoudnessScanSummary};
use twilight_pages::dialogs::task_archive::LoudnessJobCard;
#[derive(Default)]
pub(super) struct LoudnessRun {
    seq: u64,
    pub(super) card: Option<LoudnessJobCard>,
}
impl LoudnessRun {
    pub(super) fn begin(&mut self) {
        self.seq += 1;
        self.card = Some(LoudnessJobCard {
            id: format!("library-loudness:{}", self.seq),
            state: "running".into(),
            ..Default::default()
        });
    }
    pub(super) fn progress(&mut self, p: &LoudnessScanProgress) {
        if let Some(c) = &mut self.card
            && c.is_active()
        {
            c.processed = p.completed;
            c.total = p.total;
            c.failed = p.failed;
            c.current_title.clone_from(&p.current_title);
        }
    }
    pub(super) fn cancelling(&mut self) {
        if let Some(c) = &mut self.card
            && c.state == "running"
        {
            c.state = "cancelling".into()
        }
    }
    pub(super) fn finish(
        &mut self,
        result: &Result<LoudnessScanSummary, String>,
    ) -> Option<&LoudnessJobCard> {
        let c = self.card.as_mut()?;
        if !c.is_active() {
            return None;
        }
        c.current_title.clear();
        match result {
            Ok(s) => {
                c.processed = s.items.len();
                c.total = s.total;
                c.failed = s.failed;
                c.state = if s.cancelled {
                    "cancelled"
                } else if s.failed > 0 {
                    "failed"
                } else {
                    "completed"
                }
                .into();
                if let Some(error) = &s.tag_write_error {
                    c.error = error.clone();
                    c.state = "failed".into();
                }
            }
            Err(error) => {
                c.state = "failed".into();
                c.error = error.clone();
            }
        }
        Some(c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use twilight_core::maintenance::LoudnessScanMode;
    #[test]
    fn a_cancelled_scan_with_failures_and_an_empty_failed_plan_are_distinct_jobs() {
        let mut runs = LoudnessRun::default();
        assert!(runs.card.is_none());
        runs.begin();
        let first = runs.card.as_ref().unwrap().id.clone();
        runs.progress(&LoudnessScanProgress {
            completed: 1,
            total: 8,
            failed: 1,
            ..Default::default()
        });
        runs.cancelling();
        runs.progress(&LoudnessScanProgress {
            completed: 2,
            total: 8,
            failed: 1,
            ..Default::default()
        });
        assert_eq!(runs.card.as_ref().unwrap().state, "cancelling");
        let done = runs
            .finish(&Ok(LoudnessScanSummary {
                mode: LoudnessScanMode::Track,
                total: 8,
                measured: 0,
                cached: 0,
                skipped: 0,
                failed: 1,
                cancelled: true,
                tags_written: 0,
                tag_write_error: None,
                items: Vec::new(),
            }))
            .unwrap();
        assert_eq!(done.effective_state(), "cancelled");
        assert!(runs.finish(&Err("late failure".into())).is_none());
        runs.begin();
        let failed = runs.finish(&Err("无法读取计划".into())).unwrap();
        assert_ne!(first, failed.id);
        assert_eq!(failed.effective_state(), "failed");
        assert_eq!(failed.detail_text(), "无法读取计划");
    }
}
