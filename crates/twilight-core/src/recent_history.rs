//! The main Recent page reads the same membership contract as Electron's
//! CoreStatisticsService.recentPlaylist. Queue history and unplayed library rows are not members.
use super::*;
use rusqlite::Connection;
use std::collections::HashSet;

fn stamp(c: &Connection) -> twilight_db::DbResult<[i64; 2]> {
    Ok(c.query_row("SELECT (SELECT revision FROM browse_revisions WHERE scope='albumHistory'),(SELECT revision FROM browse_revisions WHERE scope='library')",[],|r| Ok([r.get(0)?,r.get(1)?]))?)
}
fn read_members(c: &Connection) -> twilight_db::DbResult<Vec<Value>> {
    read_members_limited(c,-1)
}
fn read_members_limited(c:&Connection, limit:i64)->twilight_db::DbResult<Vec<Value>> {
    // One SQLite snapshot: preserve provider DTOs as-is, but use current metadata for local files.
    // The original picks track.id, first source ID, then stat ID; deduplication precedes filtering.
    let mut q = c.prepare(r#"
      WITH members AS (
        SELECT s.*, coalesce(json_extract(track_snapshot_json,'$.id'),
                 json_extract(source_ids_json,'$[0].trackId'),stat_key) AS tid,
               coalesce(json_extract(track_snapshot_json,'$.source'),
                 json_extract(source_ids_json,'$[0].source'),'local') AS origin,
               s.rowid AS seq FROM listening_track_stats s WHERE last_played_at>0
      )
      SELECT m.tid, m.origin, m.last_played_at, m.track_snapshot_json, m.cover, m.cover_source,
             CASE WHEN t.id IS NOT NULL THEN json_object(
                'id',t.id,'source',t.source,'title',t.title,'artist',t.artist,'album',t.album,
                'duration',t.duration,'codec',t.codec,'format',t.codec,'sampleRate',t.sample_rate,
                'bitDepth',t.bits_per_sample,'filePath',t.portable_path,'fileName',t.file_name,
                'isLossless',json(iif(t.is_lossless,'true','false')),'addedAt',t.added_at,
                'trackNumber',t.track_number,'cover',t.cover_ref,'coverSource',t.cover_source)
             END,
             CASE WHEN t.source='local' THEN (
                SELECT json_group_array(json_object('name', artist_name, 'localArtistKey', artist_key) ORDER BY ord)
                FROM track_artist_credits WHERE track_id=t.id AND role='primary'
             ) END
      FROM members m LEFT JOIN tracks t ON t.id=m.tid AND (m.track_snapshot_json IS NULL OR m.origin='local')
      ORDER BY m.last_played_at DESC,m.seq LIMIT ?1
    "#)?;
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut rs = q.query([limit])?;
    while let Some(r) = rs.next()? {
        let id: String = r.get(0)?;
        if !seen.insert(id.clone()) {
            continue;
        }
        let current: Option<String> = r.get(6)?;
        let stored: Option<String> = r.get(3)?;
        let Some(raw) = current.as_ref().or(stored.as_ref()) else {
            continue;
        };
        let mut row: Value = serde_json::from_str(raw)
            .map_err(|e| twilight_db::DbError::invalid_arg(e.to_string()))?;
        if !row.is_object() {
            continue;
        }
        if let Some(local_credits) = r.get::<_, Option<String>>(7)? {
            row["artists"] = serde_json::from_str(&local_credits)?;
        }
        row["id"] = id.into();
        if !row["source"].is_string() {
            row["source"] = r.get::<_, String>(1)?.into();
        }
        row["lastPlayed"] = r.get::<_, i64>(2)?.into();
        for (i, field) in [(4, "cover"), (5, "coverSource")] {
            if (current.is_none() || row[field].is_null())
                && let Some(v) = r.get::<_, Option<String>>(i)?
            {
                row[field] = v.into();
            }
        }
        out.push(row);
    }
    Ok(out)
}

const PREFS: &str = "twilight-echo:library-view-preferences:v2";
fn read_options(db: &twilight_db::TwilightDb) -> CoreResult<RecentViewOptions> {
    let mut opt = RecentViewOptions::history_defaults();
    let Some((_, raw)) = twilight_db::personal::get_app_kv_domain(db, PREFS)? else {
        return Ok(opt);
    };
    let doc: Value = serde_json::from_str(&raw)?;
    let rec = &doc["recent:"];
    let filters = &rec["filters"];
    if let Some(
        key @ ("playlist" | "title" | "artist" | "album" | "trackNumber" | "duration" | "format"
        | "sampleRate" | "addedAt" | "lastPlayed"),
    ) = rec["sortKey"].as_str()
    {
        opt.sort = key.into()
    }
    if let Some(dir @ ("asc" | "desc")) = rec["sortDirection"].as_str() {
        opt.descending = dir == "desc"
    }
    let positive = |k: &str| {
        filters[k]
            .as_u64()
            .filter(|v| *v > 0)
            .map(|v| v.to_string())
            .unwrap_or_default()
    };
    opt.sample_rate = positive("sampleRate");
    opt.bit_depth = positive("bitDepth");
    opt.lossless = filters["lossless"] == true;
    opt.dsd = filters["dsd"] == true;
    opt.folder = filters["folder"].as_str().unwrap_or("").into();
    opt.provider = filters["provider"].as_str().unwrap_or("").into();
    Ok(opt)
}
fn write_options(db: &twilight_db::TwilightDb, opt: &RecentViewOptions) -> CoreResult<()> {
    let text = |s: &str| (!s.trim().is_empty()).then(|| s.trim().to_owned());
    let num = |s: &str| s.trim().parse::<u32>().ok().filter(|x| *x > 0);
    let value=json!({"sortKey":if opt.sort.is_empty(){"playlist"}else{&opt.sort},"sortDirection":if opt.descending{"desc"}else{"asc"},
        "filters":{"lossless":opt.lossless,"dsd":opt.dsd,"sampleRate":num(&opt.sample_rate),"bitDepth":num(&opt.bit_depth),"folder":text(&opt.folder),"provider":text(&opt.provider)}}).to_string();
    db.write(|tx|{
        tx.execute(r#"INSERT INTO app_kv_domains(domain,revision,payload_json,updated_at) VALUES(?1,1,json_object('recent:',json(?2)),?3)
            ON CONFLICT(domain) DO UPDATE SET revision=revision+1,payload_json=json_set(payload_json,'$."recent:"',json(?2)),updated_at=excluded.updated_at"#,(PREFS,&value,crate::hub::now_epoch_ms()))?;Ok(())
    })?;
    Ok(())
}
impl TwilightRuntime {
    pub fn recent_view_preferences(&self) -> RecentViewOptions {
        // As in the source, unavailable optional view storage must not prevent listening.
        read_options(self.app.db()).unwrap_or_else(|_| RecentViewOptions::history_defaults())
    }
    pub fn save_recent_view_preferences(&self, v: &RecentViewOptions) -> CoreResult<()> {
        write_options(self.app.db(), v)
    }
    pub fn recent_history_stamp(&self) -> CoreResult<[i64; 2]> {
        Ok(self.app.db().read(stamp)?)
    }
    /// OnlineDashboard.getRecentTracks(30): render and play only the first six displayable items.
    pub fn online_dashboard_recent(&self)->CoreResult<(Vec<Value>,[i64;2])>{
        Ok(self.app.db().read(|c|{let tx=c.unchecked_transaction()?;let revision=stamp(&tx)?;
            let mut rows=read_members_limited(&tx,30)?;rows.truncate(6);tx.commit()?;Ok((rows,revision))})?)
    }
    pub async fn open_dashboard_history(&self, revision:[i64;2], ids:&[String], cancel:&AtomicBool)->CoreResult<crate::ProviderBrowseWindow>{
        let (rows,current)=self.online_dashboard_recent()?;
        if current!=revision || !rows.iter().map(|r|r["id"].as_str()).eq(ids.iter().map(|s|Some(s.as_str()))) {
            return Err(CoreError::Conflict(crate::i18n::pick(self.app.resolved_locale(), "收听记录已变化，请重新读取首页", "Listening history changed; please reload Home").into()));
        }
        self.seed_recent_history(&rows,revision,json!({"playlistId":"core:dashboard-recent"}),cancel).await
    }
    pub async fn open_recent_history(
        &self,
        source: &str,
        options: &RecentViewOptions,
        cancel: &AtomicBool,
    ) -> CoreResult<(crate::ProviderBrowseWindow, [i64; 2])> {
        let query = json!({"playlistId":"core:recent","provider":source,"options":options});
        let (db, source, options) = (self.app.db().clone(), source.to_owned(), options.clone());
        let (rows, revision) =
            tokio::task::spawn_blocking(move || -> CoreResult<(Vec<Value>, [i64; 2])> {
                let (mut rows, revision) = db.read(|c| {
                    let tx = c.unchecked_transaction()?;
                    let stamp = stamp(&tx)?;
                    let rows = read_members(&tx)?;
                    tx.commit()?;
                    Ok((rows, stamp))
                })?;
                rows.retain(|r| source == "all" || r["source"] == source);
                Ok((options.refine(rows, &source), revision))
            })
            .await
            .map_err(|e| CoreError::Conflict(e.to_string()))??;
        Ok((
            self.seed_recent_history(&rows, revision, query, cancel)
                .await?,
            revision,
        ))
    }
    pub async fn recent_source_options(&self) -> Vec<(String, String, String)> {
        self.plugin_manager()
            .list_providers_in_registration_order()
            .await
            .into_iter()
            .filter(|p| p.capabilities.contains(&Cap::Library))
            .map(|p| {
                (
                    p.id,
                    p.name,
                    p.ui.map(|u| u.icon)
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| "pi pi-cloud".into()),
                )
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use twilight_db::{
        TwilightDb,
        library::{TrackInput, upsert_tracks},
    };

    #[test]
    fn recent_membership_preferences_preserve_other_views_and_exclude_transient_search() {
        let db = TwilightDb::open_in_memory().unwrap();
        twilight_db::personal::upsert_app_kv_domain(
            &db,
            PREFS,
            3,
            r#"{"albums:":{"sortKey":"title"}}"#,
        )
        .unwrap();
        let pref = RecentViewOptions {
            text: "transient".into(),
            sort: "album".into(),
            descending: false,
            sample_rate: "48000".into(),
            dsd: true,
            ..Default::default()
        };
        write_options(&db, &pref).unwrap();
        let got = read_options(&db).unwrap();
        assert_eq!(got.sort, "album");
        assert!(got.dsd && !got.descending);
        assert_eq!(got.sample_rate, "48000");
        assert!(got.text.is_empty());
        let doc: Value = serde_json::from_str(
            &twilight_db::personal::get_app_kv_domain(&db, PREFS)
                .unwrap()
                .unwrap()
                .1,
        )
        .unwrap();
        assert_eq!(doc["albums:"]["sortKey"], "title");
        assert_eq!(doc["recent:"]["filters"]["sampleRate"], 48000);
        assert!(doc["recent:"].get("text").is_none());
    }
    #[test]
    fn recent_membership_changed_before_queue_commit_does_not_replace_last_queue() {
        use twilight_db::queue::{self, QueueInsertItem, QueueOrder, QueuePlayMode};
        let db = TwilightDb::open_in_memory().unwrap();
        let previous = queue::create_library_queue(
            &db,
            None,
            &[QueueInsertItem {
                track_id: "keep".into(),
                snapshot_json: None,
            }],
            QueueOrder::Original,
            Some(QueuePlayMode::RepeatOne),
            Some(0),
            "manual",
            None,
        )
        .unwrap();
        let stale = db.read(stamp).unwrap();
        db.write(|tx|{tx.execute("INSERT INTO listening_track_stats(stat_key,last_played_at,updated_at) VALUES('changed',1,1)",[])?;Ok(())}).unwrap();
        let r = queue::create_recent_query_queue(
            &db,
            1,
            0,
            QueueOrder::Original,
            QueuePlayMode::RepeatOne,
            stale,
            "{}",
            |_| panic!("stale rows must not even be read"),
        );
        assert!(matches!(r, Err(twilight_db::DbError::StaleRevision { .. })));
        let page = queue::read_queue_page(&db, &previous.id, 0, 1).unwrap();
        assert_eq!(page.items[0].track_id, "keep");
    }

    #[test]
    fn recent_membership_uses_snapshot_identity_before_source_filter_and_live_local_metadata() {
        let db = TwilightDb::open_in_memory().unwrap();
        let local = |id: &str, name: &str| TrackInput {
            id: id.into(),
            source: "local".into(),
            title: name.into(),
            file_path: format!("D:/Music/{id}.flac"),
            codec: "FLAC".into(),
            is_lossless: true,
            ..Default::default()
        };
        upsert_tracks(
            &db,
            &[
                local("opaque-id", "Renamed locally"),
                local("reference-only", "From library"),
                local("never-played", "Not history"),
            ],
        )
        .unwrap();
        db.write(|c|{
            let put=|k:&str,at:i64,snap:Option<Value>,refs:Value|->twilight_db::DbResult<()>{
                c.execute("INSERT INTO listening_track_stats(stat_key,track_snapshot_json,source_ids_json,last_played_at,cover,updated_at) VALUES(?1,?2,?3,?4,'stat-cover',1)",
                    (k,snap.map(|v|v.to_string()),refs.to_string(),at))?;Ok(())
            };
            put("key-new",4,Some(json!({"id":"opaque-id","source":"qq","title":"Provider cut","format":"MP3","bitDepth":16,"providerTrackId":"77"})),json!([]))?;
            put("key-old",3,Some(json!({"id":"opaque-id","source":"local","title":"Old metadata"})),json!([]))?;
            put("other-key",2,None,json!([{"trackId":"reference-only","source":"local"}]))?;
            put("never-played",0,Some(json!({"id":"never-played","source":"local"})),json!([]))?;
            Ok(())}).unwrap();
        let read = || db.read(read_members).unwrap();
        let r = read();
        assert_eq!(r.len(), 2);
        assert_eq!(r[0]["source"], "qq");
        assert_eq!(r[0]["title"], "Provider cut");
        assert_eq!(r[0]["providerTrackId"], "77");
        assert_eq!(r[0]["cover"], "stat-cover");
        assert_eq!(r[1]["title"], "From library");
        let lossless = RecentViewOptions {
            lossless: true,
            ..Default::default()
        }
        .refine(r, "all");
        assert_eq!(lossless.len(), 1);
        assert_eq!(lossless[0]["id"], "reference-only");
        db.write(|c| {
            c.execute(
                "DELETE FROM listening_track_stats WHERE stat_key='key-new'",
                [],
            )?;
            Ok(())
        })
        .unwrap();
        let updated = read();
        assert_eq!(updated[0]["title"], "Renamed locally");
        assert_eq!(updated[0]["format"], "FLAC");
        let before = db.read(stamp).unwrap();
        db.write(|c| {
            c.execute("DELETE FROM listening_track_stats", [])?;
            Ok(())
        })
        .unwrap();
        assert!(read().is_empty());
        assert_ne!(before, db.read(stamp).unwrap());
    }
}
