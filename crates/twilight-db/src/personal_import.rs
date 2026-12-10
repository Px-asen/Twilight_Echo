//! A known source baseline protects independent local edits; source history keeps its original units and reason.
use crate::{DbError, DbResult};
use rusqlite::{Connection, OptionalExtension, Transaction, params, types::Value};

/// Only these constants, never a profile's data, are substituted into SQL identifiers.
#[derive(Clone, Copy)]
pub(super) enum Domain {
    Rating,
    Preference,
}
impl Domain {
    fn fields(self) -> (&'static str, &'static str, &'static str, &'static str) {
        match self {
            Self::Rating => ("rating", "steps", "electron-v7-backfill", "评分"),
            Self::Preference => ("preference", "state", "electron-v9-backfill", "偏好"),
        }
    }
    pub fn apply_release(
        self,
        tx: &Transaction<'_>,
        key: &str,
        incoming: Value,
        revision: i64,
        at: i64,
        unchanged_pre_upgrade_source: bool,
    ) -> DbResult<bool> {
        let (name, column, _, label) = self.fields();
        let candidate = (incoming, revision, at);
        let read = |row: &rusqlite::Row<'_>| {
            Ok((
                row.get::<_, Value>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
            ))
        };
        let baseline=tx.prepare_cached(&format!("SELECT {column},revision,updated_at FROM release_{name}_import_values WHERE target_key=?1"))?.query_row([key],read).optional()?;
        if baseline.as_ref() == Some(&candidate) {
            return Ok(false);
        }
        let current=tx.prepare_cached(&format!("SELECT {column},revision,updated_at FROM personal_{name}_values WHERE target_key=?1"))?.query_row([key],read).optional()?;
        let edited = if current.as_ref() != Some(&candidate) && current != baseline {
            tx.prepare_cached(&format!("SELECT EXISTS(SELECT 1 FROM personal_{name}_history WHERE target_key=?1 AND legacy_seq IS NULL)"))?.query_row([key],|r|r.get::<_,bool>(0))?
        } else {
            false
        };
        if edited && !unchanged_pre_upgrade_source {
            return Err(DbError::Sync(format!(
                "此发行的原版和本地{label}均已修改，保留本地记录：{key}"
            )));
        }
        for table in [
            format!("release_{name}_import_values"),
            format!("personal_{name}_values"),
        ] {
            tx.prepare_cached(&format!("INSERT INTO {table}(target_key,{column},revision,updated_at) VALUES(?1,?2,?3,?4)
              ON CONFLICT(target_key) DO UPDATE SET {column}=excluded.{column},revision=excluded.revision,updated_at=excluded.updated_at"))?
              .execute(params![key,candidate.0,revision,at])?;
            // Backfill knows the unchanged source; preserving the native edit takes priority over its timestamp.
            if edited {
                return Ok(false);
            }
        }
        Ok(true)
    }
    pub fn read_history(self, source: &Connection) -> DbResult<Vec<Receipt>> {
        let (name, column, _, _) = self.fields();
        let mut st=source.prepare(&format!("SELECT seq,target_key,{column},revision,updated_at,reason FROM personal_{name}_history WHERE profile_id='default' ORDER BY seq"))?;
        Ok(st.query_map([], Receipt::read)?.collect::<Result<_, _>>()?)
    }
    pub fn append_history(
        self,
        tx: &Transaction<'_>,
        rows: &[Receipt],
        unchanged_pre_upgrade_source: bool,
    ) -> DbResult<()> {
        let (name, column, backfill, label) = self.fields();
        let mut read=tx.prepare_cached(&format!("SELECT legacy_seq,target_key,{column},revision,changed_at,reason FROM personal_{name}_history WHERE legacy_seq=?1"))?;
        let mut insert=tx.prepare_cached(&format!("INSERT INTO personal_{name}_history(id,legacy_seq,target_key,{column},revision,changed_at,source,reason)
          VALUES(CASE WHEN NOT EXISTS(SELECT 1 FROM personal_{name}_history WHERE id>=?1) THEN ?1 ELSE NULL END,?1,?2,?3,?4,?5,?6,?7)"))?;
        let source = if unchanged_pre_upgrade_source {
            backfill
        } else {
            "electron"
        };
        for r in rows {
            if let Some(old) = read.query_row([r.seq], Receipt::read).optional()? {
                if old != *r {
                    return Err(DbError::Sync(format!(
                        "原版{label}历史已发生冲突：{}",
                        r.seq
                    )));
                }
            } else {
                insert.execute(params![
                    r.seq, r.key, r.value, r.revision, r.at, source, r.reason
                ])?;
            }
        }
        Ok(())
    }
}

#[derive(PartialEq)]
pub(super) struct Receipt {
    seq: i64,
    key: String,
    value: Value,
    revision: i64,
    at: i64,
    reason: String,
}
impl Receipt {
    fn read(r: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            seq: r.get(0)?,
            key: r.get(1)?,
            value: r.get(2)?,
            revision: r.get(3)?,
            at: r.get(4)?,
            reason: r.get(5)?,
        })
    }
}
