//! A single preparation/adoption path for the album and classification browsers.
use super::*;
use twilight_db::{
    DbResult, TwilightDb, album_browse as album,
    genre_store::browse as genre,
    queue::{LibraryQueueSnapshot, QueueInsertItem},
};
#[derive(Clone)]
pub(super) enum Frozen {
    Album(Arc<album::Browser>, Arc<album::Plan>),
    Genre {
        db: TwilightDb,
        reader: genre::Reader,
        plan: Arc<genre::playback::Plan>,
    },
}
pub(super) struct Row {
    pub id: String,
    pub provider: String,
}
impl Frozen {
    pub fn rows(&self) -> Vec<Row> {
        match self {
            Self::Album(_, p) => p
                .candidates()
                .iter()
                .map(|c| Row {
                    id: c.id.clone(),
                    provider: c.provider.clone(),
                })
                .collect(),
            Self::Genre { plan, .. } => plan
                .candidates
                .iter()
                .map(|c| Row {
                    id: c.id.clone(),
                    provider: c.provider.clone(),
                })
                .collect(),
        }
    }
    pub fn version(&self) -> Option<String> {
        match self {
            Self::Album(_, p) => p.version_id.clone(),
            Self::Genre { plan, .. } => plan.version_id.clone(),
        }
    }
    pub fn track(&self, i: usize) -> DbResult<Option<Value>> {
        match self {
            Self::Album(b, p) => b.candidate_track(p, i),
            Self::Genre { db, plan, .. } => plan.track(db, i),
        }
    }
    pub fn queue(
        &self,
        i: usize,
        item: &QueueInsertItem,
        cancel: &AtomicBool,
    ) -> DbResult<LibraryQueueSnapshot> {
        match self {
            Self::Album(b, p) => b.create_source_queue(p, i, item, cancel),
            Self::Genre { db, plan, .. } => plan.queue(db, i, item, cancel),
        }
    }
    pub async fn verify(&self, rt: &TwilightRuntime, candidate: Option<&str>) -> CoreResult<()> {
        match self {
            Self::Album(b, p) => {
                rt.sync_album_provider_contexts().await?;
                if candidate.is_none() {
                    b.check(&p.scope().token)?;
                }
                Ok(())
            }
            Self::Genre { reader, plan, .. } => {
                let context = rt.effective_album_contexts().await?;
                let sep = rt.app.settings().snapshot().genre_separators;
                let id = candidate.unwrap_or(&plan.anchor).to_owned();
                let scope = plan.scope.clone();
                let reader = reader.clone();
                let ids = tokio::task::spawn_blocking(move || {
                    reader.allowed(&scope, &[id], &context, &sep)
                })
                .await
                .map_err(|e| CoreError::Conflict(e.to_string()))??;
                if ids.is_empty() {
                    return Err(CoreError::Conflict(
                        crate::i18n::pick(
                            rt.app.resolved_locale(),
                            "来源不在当前分类结果中",
                            "Source is not in current category results",
                        )
                        .into(),
                    ));
                }
                Ok(())
            }
        }
    }
}
