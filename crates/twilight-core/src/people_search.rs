//! Read the same licensed graph, context and versioned page as the Electron search.
use super::*;
use twilight_db::metadata_work::{self, Command};
impl TwilightRuntime {
    pub async fn people_search(&self, query: Value) -> CoreResult<Value> {
        let ctx = self.effective_album_contexts().await?;
        let db = self.app.db().clone();
        let args = json!([query, &ctx]);
        let page = tokio::task::spawn_blocking(move || {
            metadata_work::execute(&db, Command::ExplorationPeople, args)
        })
        .await
        .map_err(|e| CoreError::Conflict(e.to_string()))??;
        if ctx != self.effective_album_contexts().await? {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    self.app.resolved_locale(),
                    "目录授权已变化，请重新读取",
                    "Catalog authorization changed; please reload",
                )
                .into(),
            ));
        }
        Ok(page)
    }
    pub async fn people_card(
        &self,
        id: String,
        token: Value,
        scope: String,
        offset: usize,
        role: String,
    ) -> CoreResult<Value> {
        let ctx = self.effective_album_contexts().await?;
        let db = self.app.db().clone();
        let args = json!([id, token, &ctx, scope, offset, role]);
        let card = tokio::task::spawn_blocking(move || {
            metadata_work::execute(&db, Command::ExplorationCard, args)
        })
        .await
        .map_err(|e| CoreError::Conflict(e.to_string()))??;
        if ctx != self.effective_album_contexts().await? {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    self.app.resolved_locale(),
                    "目录授权已变化，请重新读取",
                    "Catalog authorization changed; please reload",
                )
                .into(),
            ));
        }
        Ok(card)
    }
}

impl TwilightRuntime {
    pub async fn people_search_stamp(&self) -> CoreResult<(Vec<i64>, String)> {
        let db = self.app.db().clone();
        let values=tokio::task::spawn_blocking(move||db.read(|c|Ok(c.query_row("SELECT (SELECT revision FROM music_exploration_state WHERE id=1),(SELECT revision FROM browse_revisions WHERE scope='catalog'),(SELECT revision FROM browse_revisions WHERE scope='library'),(SELECT revision FROM browse_revisions WHERE scope='metadata')",[],|r|Ok(vec![r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?]))?)))
          .await.map_err(|e|CoreError::Conflict(e.to_string()))??;
        Ok((
            values,
            serde_json::to_string(
                &self
                    .effective_album_contexts()
                    .await?
                    .into_iter()
                    .filter(|(_, v)| !v.is_empty())
                    .collect::<Vec<_>>(),
            )
            .map_err(|e| CoreError::Conflict(e.to_string()))?,
        ))
    }
}

impl TwilightRuntime {
    pub async fn people_detail_op(&self, op: String, q: Value) -> CoreResult<Value> {
        let db = self.app.db().clone();
        if matches!(op.as_str(), "save" | "delete") {
            return Ok(tokio::task::spawn_blocking(move || {
                metadata_work::execute(&db, Command::ExplorationPerformance, json!([op, q]))
            })
            .await
            .map_err(|e| CoreError::Conflict(e.to_string()))??);
        }
        let ctx = self.effective_album_contexts().await?;
        let args = json!([op, q, &ctx]);
        let value = tokio::task::spawn_blocking(move || {
            metadata_work::execute(&db, Command::ExplorationDetailRead, args)
        })
        .await
        .map_err(|e| CoreError::Conflict(e.to_string()))??;
        if ctx != self.effective_album_contexts().await? {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    self.app.resolved_locale(),
                    "目录授权已变化，请重新读取",
                    "Catalog authorization changed; please reload",
                )
                .into(),
            ));
        }
        Ok(value)
    }
}
