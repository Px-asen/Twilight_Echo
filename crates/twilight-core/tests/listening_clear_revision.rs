use twilight_core::{
    ListeningStatsService,
    twilight_db::{self, TwilightDb},
};
fn revision(db: &TwilightDb) -> i64 {
    db.read(|c| {
        Ok(c.query_row(
            "SELECT revision FROM browse_revisions WHERE scope='statistics'",
            [],
            |r| r.get(0),
        )?)
    })
    .unwrap()
}
fn write(db: &TwilightDb, sql: &str) {
    db.write(|t| {
        t.execute_batch(sql)?;
        Ok(())
    })
    .unwrap()
}
#[test]
fn schema17_upgrade_preserves_history_and_every_writer_invalidates_a_clear_preview() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("stats.sqlite");
    let db = TwilightDb::open(&path).unwrap();
    write(
        &db,
        "INSERT INTO listening_track_stats(stat_key,title,seconds,plays,updated_at) VALUES('s','Still here',21,1,0);INSERT INTO listening_daily_stats(day_key,stat_key,seconds,plays,updated_at) VALUES('2026-11-25','s',20,1,0);",
    );
    // Restore precisely the pre-migration schema without manufacturing old record values.
    write(
        &db,
        "DROP TRIGGER stats_day_insert;DROP TRIGGER stats_day_update;DROP TRIGGER stats_day_delete;DROP TRIGGER stats_track_insert;DROP TRIGGER stats_track_update;DROP TRIGGER stats_track_delete;DELETE FROM browse_revisions WHERE scope='statistics';PRAGMA user_version=17;",
    );
    drop(db);
    let db = TwilightDb::open(&path).unwrap();
    let stats = ListeningStatsService::new(db.clone());
    assert_eq!(stats.recorded_summary().unwrap().seconds, 21.);
    let mut rev = revision(&db);
    for change in [
        "INSERT INTO listening_track_stats(stat_key,updated_at) VALUES('other',42)",
        "UPDATE listening_track_stats SET seconds=22 WHERE stat_key='s'",
        "DELETE FROM listening_track_stats WHERE stat_key='other'",
        "INSERT INTO listening_daily_stats(day_key,stat_key,updated_at) VALUES('2026-10-01','s',0)",
        "UPDATE listening_daily_stats SET skips=1 WHERE day_key='2026-11-25'",
        "DELETE FROM listening_daily_stats WHERE day_key='2026-10-01'",
    ] {
        write(&db, change);
        let err = stats
            .clear_range_guarded(None, None, Some(rev))
            .unwrap_err();
        assert!(matches!(
            err,
            twilight_core::CoreError::Db(twilight_db::DbError::StaleRevision { .. })
        ));
        assert_eq!(
            stats
                .top_tracks(10)
                .unwrap()
                .iter()
                .find(|r| r.stat_key == "s")
                .unwrap()
                .title,
            "Still here"
        );
        rev = revision(&db);
    }
    assert_eq!(
        stats
            .clear_range_guarded(Some("2026-11-25"), Some("2026-11-25"), Some(rev))
            .unwrap(),
        1
    );
    assert_eq!(stats.recorded_summary().unwrap().seconds, 2.);
    let confirmed = revision(&db);
    drop(stats);
    drop(db);
    let db = TwilightDb::open(&path).unwrap();
    assert_eq!(revision(&db), confirmed);
    let stats = ListeningStatsService::new(db.clone());
    stats
        .clear_range_guarded(None, None, Some(confirmed))
        .unwrap();
    assert_eq!(stats.recorded_summary().unwrap().track_count, 0);
    let empty = revision(&db);
    stats.clear_range_guarded(None, None, Some(empty)).unwrap();
    assert_eq!(revision(&db), empty);
}
