//! Commands issued by the application playlist shelf. Pinning only updates the
//! descriptor: opening the full recording/variant view just to pin is not required.
use crate::{
    DbError, DbResult, TwilightDb,
    library::{bump_browse_revision_tx, now_epoch_ms},
    playlist_lifecycle::normalize_playlist_name,
};
use rusqlite::{OptionalExtension, params};
use std::sync::atomic::{AtomicBool, Ordering};
fn cancelled(flag: Option<&AtomicBool>) -> DbResult<()> {
    if flag.is_some_and(|f| f.load(Ordering::Acquire)) {
        Err(DbError::invalid_arg("歌单操作已取消"))
    } else {
        Ok(())
    }
}
/// Ordinary and aggregate playlists have independent namespaces. As in
/// createAggregatePlaylist, submitting the same aggregate name reopens its identity.
pub fn create_aggregate(
    db: &TwilightDb,
    name: &str,
    cancel: Option<&AtomicBool>,
) -> DbResult<String> {
    cancelled(cancel)?;
    if name.trim().is_empty() {
        return Err(DbError::invalid_arg("请输入歌单名称"));
    }
    let name = normalize_playlist_name(name)?;
    db.write(|tx|{
        cancelled(cancel)?;
        if let Some(id)=tx.query_row("SELECT id FROM playlists WHERE kind='aggregate' AND name=?1 ORDER BY created_at,id LIMIT 1",[&name],|r|r.get(0)).optional()?{return Ok(id);}
        let id=format!("pl_{}",uuid::Uuid::new_v4());let now=now_epoch_ms();
        tx.execute("INSERT INTO playlists(id,name,kind,description,is_favorites_backing,revision,created_at,updated_at) VALUES(?1,?2,'aggregate','',0,1,?3,?3)",params![id,name,now])?;
        bump_browse_revision_tx(tx,"playlists",now)?;cancelled(cancel)?;
        Ok(id)
    })
}
/// Idempotent, without clobbering hidden sources, preferred variants, imported metadata or entries.
pub fn set_pinned(db: &TwilightDb, id: &str, pinned: bool) -> DbResult<bool> {
    db.write(|tx|{
        let record:Option<(String,bool)>=tx.query_row("SELECT kind, COALESCE(json_type(metadata_json,'$.pinnedAt')='text' AND length(json_extract(metadata_json,'$.pinnedAt'))>0,0) FROM playlists WHERE id=?1",[id],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
        let (kind,was)=record.ok_or_else(||DbError::NotFound("歌单已被删除".into()))?;
        if !matches!(kind.as_str(),"manual"|"aggregate"|"favorites"|"imported"){return Err(DbError::invalid_arg("请选择歌单"));}
        if was==pinned{return Ok(false);}
        let now=now_epoch_ms();
        tx.execute("UPDATE playlists SET metadata_json=CASE WHEN ?1 THEN json_set(metadata_json,'$.pinnedAt',strftime('%Y-%m-%dT%H:%M:%fZ','now')) ELSE json_remove(metadata_json,'$.pinnedAt') END,revision=revision+1,updated_at=?2 WHERE id=?3",params![pinned,now,id])?;
        bump_browse_revision_tx(tx,"playlists",now)?;
        Ok(true)
    })
}

pub fn move_card(db:&TwilightDb,from:&str,to:&str)->DbResult<bool>{
    if from==to{return Ok(false)}
    db.write(|tx|{
        let mut rows=tx.prepare("SELECT id,coalesce(json_extract(metadata_json,'$.pinnedAt'),'') <> '' AS pinned
            FROM playlists ORDER BY pinned DESC,coalesce(json_extract(metadata_json,'$.shelfOrder'),9223372036854775807),
            json_extract(metadata_json,'$.pinnedAt') DESC,updated_at DESC,id")?
            .query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,bool>(1)?)))?.collect::<Result<Vec<_>,_>>()?;
        let index=|id:&str|rows.iter().position(|r|r.0==id).ok_or_else(||DbError::invalid_arg("歌单已变化，请刷新"));
        let (a,b)=(index(from)?,index(to)?);
        if rows[a].1!=rows[b].1{return Err(DbError::invalid_arg("请先调整歌单的置顶状态"))}
        let item=rows.remove(a);
        rows.insert(b,item);
        let mut save=tx.prepare("UPDATE playlists SET metadata_json=json_set(metadata_json,'$.shelfOrder',?2)
            WHERE id=?1 AND json_extract(metadata_json,'$.shelfOrder') IS NOT ?2")?;
        for (index,(id,_)) in rows.iter().enumerate(){save.execute(params![id,index as i64])?;}
        bump_browse_revision_tx(tx,"playlists",now_epoch_ms())?;
        Ok(true)
    })
}

/// Returns a concise localized source breakdown summary for an aggregate playlist
/// (for example `"本地 2 · 网易云 1"`), or `None` when not an aggregate playlist or empty.
pub fn aggregate_source_summary(db: &TwilightDb, playlist_id: &str) -> DbResult<Option<String>> {
    db.read(|conn| {
        let kind: Option<String> = conn
            .query_row(
                "SELECT kind FROM playlists WHERE id = ?1",
                [playlist_id],
                |r| r.get(0),
            )
            .optional()?;
        if kind.as_deref() != Some("aggregate") {
            return Ok(None);
        }
        let mut stmt = conn.prepare_cached(
            "SELECT CASE WHEN trim(source) = '' THEN 'local' ELSE lower(trim(source)) END AS src,
                    COUNT(*)
             FROM playlist_items
             WHERE playlist_id = ?1
             GROUP BY src
             ORDER BY CASE src
                 WHEN 'local' THEN 0
                 WHEN 'ncm' THEN 1
                 WHEN 'bili' THEN 2
                 WHEN 'radio' THEN 3
                 WHEN 'network' THEN 4
                 ELSE 5
             END, src ASC",
        )?;
        let rows = stmt
            .query_map([playlist_id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        if rows.is_empty() {
            return Ok(None);
        }
        let summary = rows
            .into_iter()
            .filter(|(_, count)| *count > 0)
            .map(|(src, count)| {
                let label = match src.as_str() {
                    "local" => "本地",
                    "ncm" => "网易云",
                    "bili" => "B站",
                    "radio" => "电台",
                    "network" => "网络源",
                    other => other,
                };
                format!("{label} {count}")
            })
            .collect::<Vec<_>>()
            .join(" · ");
        if summary.is_empty() {
            Ok(None)
        } else {
            Ok(Some(summary))
        }
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::personal::{append_tracks_to_manual_playlist_cancellable, list_playlists};
    use crate::playlist_lifecycle::{PlaylistMutation, mutate_playlist};
    use serde_json::{Value, json};
    #[test]
    fn saved_shelf_namespaces_idempotent_pin_and_delete() {
        let profile = tempfile::tempdir().unwrap();
        let path = profile.path().join("library.sqlite");
        let db = TwilightDb::open(&path).unwrap();
        let (manual, _) =
            append_tracks_to_manual_playlist_cancellable(&db, None, "夜航", &[], None).unwrap();
        let id = create_aggregate(&db, "  夜航  ", None).unwrap();
        assert_ne!(manual, id);
        assert_eq!(create_aggregate(&db, "夜航", None).unwrap(), id);
        assert!(create_aggregate(&db, "  ", None).is_err());
        assert!(create_aggregate(&db, &"🎧".repeat(41), None).is_err());
        assert!(create_aggregate(&db, "cancelled", Some(&AtomicBool::new(true))).is_err());
        assert!(set_pinned(&db, &manual, true).unwrap());
        assert!(move_card(&db,&manual,&id).is_err());
        assert!(set_pinned(&db,&manual,false).unwrap());
        assert!(move_card(&db,&manual,&id).unwrap());
        assert!(set_pinned(&db, &id, true).unwrap());
        let record = || {
            list_playlists(&db)
                .unwrap()
                .into_iter()
                .find(|p| p.id == id)
                .unwrap()
        };
        let first = record();
        assert!(
            serde_json::from_str::<Value>(&first.metadata_json).unwrap()["pinnedAt"]
                .as_str()
                .unwrap()
                .ends_with("Z")
        );
        assert!(!set_pinned(&db, &id, true).unwrap());
        assert_eq!(record().revision, first.revision);
        db.write(|tx|{tx.execute("UPDATE playlists SET metadata_json=json_set(metadata_json,'$.hiddenSources',json('[\"radio\"]')) WHERE id=?1",[&id])?;Ok(())}).unwrap();
        assert!(set_pinned(&db, &id, false).unwrap());
        let fresh = record();
        let meta: Value = serde_json::from_str(&fresh.metadata_json).unwrap();
        assert!(meta.get("pinnedAt").is_none());
        assert_eq!(meta["hiddenSources"], json!(["radio"]));
        assert!(fresh.aggregate_rule_json.is_none());
        assert_eq!(fresh.item_count, 0);
        drop(db);
        let reopened = TwilightDb::open(&path).unwrap();
        assert!(
            list_playlists(&reopened)
                .unwrap()
                .iter()
                .any(|p| p.id == id)
        );
        mutate_playlist(
            &reopened,
            &PlaylistMutation::Delete { id: id.clone() },
            None,
        )
        .unwrap();
        assert!(set_pinned(&reopened, &id, true).is_err());
        assert!(
            list_playlists(&reopened)
                .unwrap()
                .iter()
                .any(|p| p.id == manual)
        );
    }
}
