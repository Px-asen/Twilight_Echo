//! Source sequence receipts for bounded historical metadata work. Source and
//! destination transactions each see a consistent snapshot during catalog import.
use crate::DbResult;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
pub(crate) struct Imported {
    horizon: Option<i64>,
    rows: Vec<(i64, String)>,
}
impl Imported {
    pub(crate) fn read(source: &Connection) -> DbResult<Self> {
        let has:bool=source.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='metadata_identification_schedule_state')",[],|r|r.get(0))?;
        let horizon = if has {
            source.query_row("SELECT CAST(value AS INTEGER) FROM metadata_identification_schedule_state WHERE key='history_horizon'",[],|r|r.get(0)).optional()?
        } else {
            None
        };
        let rows = if let Some(end) = horizon {
            let mut st = source
                .prepare("SELECT rowid,id FROM catalog_entities WHERE rowid<=? ORDER BY rowid")?;
            st.query_map([end], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?
        } else {
            Vec::new()
        };
        Ok(Self { horizon, rows })
    }
    pub(crate) fn apply(&self, tx: &Transaction<'_>, origin: &str) -> DbResult<bool> {
        let before = tx.total_changes();
        tx.execute("INSERT INTO metadata_history_imports VALUES(?1,?2,1) ON CONFLICT(source_root) DO UPDATE SET horizon=excluded.horizon,verified=1 WHERE horizon IS NOT excluded.horizon OR verified<>1",params![origin,self.horizon])?;
        // If source rowids changed, reconcile both halves before inserting (a
        // swapped sequence is otherwise a transient UNIQUE conflict).
        let mut st = tx.prepare(
            "SELECT seq,entity_id FROM metadata_history_sequences WHERE source_root=? ORDER BY seq",
        )?;
        let old = st
            .query_map([origin], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        drop(st);
        let mut i = 0;
        let mut j = 0;
        let mut add = Vec::new();
        let mut del =
            tx.prepare("DELETE FROM metadata_history_sequences WHERE source_root=? AND seq=?")?;
        while i < old.len() || j < self.rows.len() {
            let next = self.rows.get(j);
            let prev = old.get(i);
            match (prev, next) {
                (Some(a), Some(b)) if a == b => {
                    i += 1;
                    j += 1;
                }
                (Some(a), Some(b)) if a.0 > b.0 => {
                    add.push(b);
                    j += 1;
                }
                (Some(a), _) => {
                    del.execute(params![origin, a.0])?;
                    i += 1;
                }
                (None, Some(b)) => {
                    add.push(b);
                    j += 1;
                }
                (None, None) => break,
            }
        }
        let mut ins = tx.prepare("INSERT INTO metadata_history_sequences VALUES(?1,?2,?3)")?;
        for (seq, id) in add {
            ins.execute(params![origin, seq, id])?;
        }
        Ok(tx.total_changes() != before)
    }
}
