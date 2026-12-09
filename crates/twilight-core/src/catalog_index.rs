//! Complete existing native libraries in bounded batches on the library jobs worker.
//! Newly scanned tracks are indexed by their own database transaction.
use parking_lot::Mutex;
use serde::Serialize;
use tokio::sync::watch;
use twilight_db::{DbResult, LegacySyncReport, TwilightDb, local_catalog::backfill_batch};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum CatalogIndexStatus {
    #[default]
    Idle,
    Indexing,
    Ready,
    Failed {
        error: String,
    },
    ImportBlocked {
        error: String,
    },
}

pub(crate) struct CatalogIndex {
    pending: Mutex<Option<TwilightDb>>,
    status: watch::Sender<CatalogIndexStatus>,
}

impl Default for CatalogIndex {
    fn default() -> Self {
        Self {
            pending: Mutex::new(None),
            status: watch::channel(CatalogIndexStatus::Idle).0,
        }
    }
}

impl CatalogIndex {
    pub(crate) fn subscribe(&self) -> watch::Receiver<CatalogIndexStatus> {
        self.status.subscribe()
    }

    pub(crate) fn status(&self) -> CatalogIndexStatus {
        self.status.borrow().clone()
    }

    fn publish(&self, next: CatalogIndexStatus) {
        self.status.send_if_modified(|s| {
            if *s == next {
                false
            } else {
                *s = next;
                true
            }
        });
    }

    pub(crate) fn schedule_after_boot(&self, db: &TwilightDb, import_error: Option<&str>) {
        let mut work = self.pending.lock();
        if let Some(e) = import_error {
            *work = None;
            self.publish(CatalogIndexStatus::ImportBlocked {
                error: e.to_owned(),
            });
        } else {
            *work = Some(db.clone());
            self.publish(CatalogIndexStatus::Indexing);
        }
    }

    /// An Electron import spans several transactions. Its source identities must be in
    /// place before we fill any gaps, including when a previous partial import is retried.
    pub(crate) fn after_import(
        &self,
        db: &TwilightDb,
        import: impl FnOnce() -> DbResult<LegacySyncReport>,
    ) -> DbResult<LegacySyncReport> {
        let mut work = self.pending.lock();
        let result = import();
        match &result {
            Ok(report) if report.found => {
                *work = Some(db.clone());
                self.publish(CatalogIndexStatus::Indexing);
            }
            // A disconnected source is not evidence that a failed import recovered.
            Ok(_) => {}
            Err(e) => {
                *work = None;
                self.publish(CatalogIndexStatus::ImportBlocked {
                    error: e.to_string(),
                });
            }
        }
        result
    }

    pub(crate) fn retry_failed(&self, db: &TwilightDb) {
        // Readers and the shell must not wait for a live legacy import to finish.
        if let Some(mut work) = self.pending.try_lock()
            && matches!(self.status(), CatalogIndexStatus::Failed { .. })
        {
            *work = Some(db.clone());
            self.publish(CatalogIndexStatus::Indexing);
        }
    }

    pub(crate) fn advance(&self) {
        let Some(mut work) = self.pending.try_lock() else {
            return;
        };
        let Some(db) = work.as_ref() else { return };
        match backfill_batch(db, 200) {
            Ok(p) if p.complete => {
                *work = None;
                self.publish(CatalogIndexStatus::Ready);
            }
            Ok(_) => {}
            Err(e) => {
                *work = None;
                tracing::warn!(error=%e, "could not finish indexing native library sources");
                self.publish(CatalogIndexStatus::Failed {
                    error: e.to_string(),
                });
            }
        }
    }
}
