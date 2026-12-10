use super::*;

/// Exact provider/track membership used by the song information dialog. A song with no
/// physical recording is not a rateable recording; the library's inline rating is separate.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordingSelection {
    pub provider: String,
    pub track: String,
    pub revisions: (i64, i64),
    pub offset: usize,
    pub total: usize,
    pub items: Vec<ReleaseTarget>,
    pub detail: Option<RatingDetail>,
}

const LIVE: &str = " FROM catalog_sources s JOIN catalog_entities e ON e.id=s.recording_id
 WHERE s.provider=?1 AND s.track_id=?2 AND e.kind='recording' AND e.identity='source'
 AND s.availability<>'missing' AND EXISTS(SELECT 1 FROM catalog_memberships m WHERE m.source_id=s.id)
 AND (s.provider<>'local' OR (EXISTS(SELECT 1 FROM tracks t WHERE t.id=s.track_id)
 AND NOT EXISTS(SELECT 1 FROM catalog_pending p WHERE p.track_id=s.track_id)))";

impl RecordingSelection {
    pub fn read(
        db: &TwilightDb,
        provider: &str,
        track: &str,
        offset: usize,
        selected: Option<&str>,
    ) -> DbResult<Self> {
        db.read(|conn| {
            let tx = conn.unchecked_transaction()?;
            let total: usize = tx.query_row(
                &format!("SELECT COUNT(DISTINCT e.id){LIVE}"),
                params![provider, track],
                |r| r.get(0),
            )?;
            let offset = if offset < total { offset } else { 0 };
            let mut stmt = tx.prepare(&format!(
                "SELECT DISTINCT e.id,e.title,e.artist{LIVE} ORDER BY e.id LIMIT 6 OFFSET ?3"
            ))?;
            let items = stmt
                .query_map(params![provider, track, offset], |r| {
                    Ok(ReleaseTarget {
                        entity_id: r.get(0)?,
                        title: r.get(1)?,
                        artist: r.get(2)?,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;
            drop(stmt);
            let chosen = items
                .iter()
                .find(|t| Some(t.entity_id.as_str()) == selected)
                .or_else(|| if total == 1 { items.first() } else { None });
            let detail = chosen
                .map(|t| detail_conn_kind(&tx, &t.entity_id, "recording"))
                .transpose()?;
            let snapshot = Self {
                provider: provider.into(),
                track: track.into(),
                revisions: revisions(&tx)?,
                offset,
                total,
                items,
                detail,
            };
            tx.commit()?;
            Ok(snapshot)
        })
    }

    pub(crate) fn verify_member(&self,tx:&Connection)->DbResult<&str>{
        let visible=self.detail.as_ref().ok_or_else(||DbError::invalid_arg("请选择具体录音条目"))?;
            let still_visible: bool = tx.query_row(
                &format!("SELECT EXISTS(SELECT 1{LIVE} AND e.id=?3)"),
                params![self.provider, self.track, visible.entity_id],
                |r| r.get(0),
            )?;
            if !still_visible {
                return Err(DbError::invalid_arg("录音条目已变化，请重新核对"));
            }
        Ok(&visible.entity_id)
    }
    pub fn save(&self, db: &TwilightDb, steps: Option<i64>, now: i64) -> DbResult<RatingDetail> {
        let visible = self
            .detail
            .as_ref()
            .ok_or_else(|| DbError::invalid_arg("请选择具体录音条目"))?;
        if steps.is_some_and(|n| !(1..=10).contains(&n)) || now < 0 {
            return Err(DbError::invalid_arg("无效的个人评分"));
        }
        db.write(|tx| {
            let (lib, cat) = revisions(tx)?;
            check_revision(self.revisions.0, lib)?;
            check_revision(self.revisions.1, cat)?;
            self.verify_member(tx)?;
            let current = detail_conn_kind(tx, &visible.entity_id, "recording")?;
            check_token(&visible.token, &current.token)?;
            store_value(
                tx,
                &current.token.target_key,
                steps,
                if steps.is_some() { "set" } else { "clear" },
                now,
            )?;
            sync_recording_track_rating_mirror_tx(tx, &current.token.target_key, steps, now)?;
            detail_conn_kind(tx, &visible.entity_id, "recording")
        })
    }
}
