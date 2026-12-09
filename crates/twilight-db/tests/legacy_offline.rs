use rusqlite::Connection;
use twilight_db::{TwilightDb, sync_from_legacy_userdata, legacy_offline};

#[test]
fn frozen_original_finishes_without_rewriting_source_or_replacing_identity() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    let repository = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let status = std::process::Command::new("node").args(["--experimental-transform-types", "--import", "./scripts/register-renderer-aliases.mjs", "scripts/fixtures/legacy-offline-original.mjs"]).arg(root).current_dir(repository).status().unwrap();
    assert!(status.success());
    let source = root.join("music-library.sqlite");
    let before = std::fs::read(&source).unwrap();
    let expected: serde_json::Value = serde_json::from_slice(&std::fs::read(root.join("expected.json")).unwrap()).unwrap();
    let native = tempfile::tempdir().unwrap();
    let profile = native.path().join("before");
    std::fs::create_dir(&profile).unwrap();
    let path = profile.join("twilight.sqlite");
    let db = TwilightDb::open(&path).unwrap();
    sync_from_legacy_userdata(&db,Some(root)).unwrap();
    let old = expected["original"]["recording_id"].as_str().unwrap();
    db.write(|tx| {
        tx.execute("INSERT INTO metadata_overrides(entity_id,payload) VALUES(?1,'{\"description\":\"Keep my note\"}')",[old])?;
        Ok(())
    }).unwrap();
    let revision = db.read(|c| Ok(c.query_row("SELECT value FROM catalog_state WHERE key='revision'",[],|r|r.get::<_,String>(0))?)).unwrap();
    db.write(|tx| {tx.execute("UPDATE catalog_state SET value='999999' WHERE key='revision'",[])?;Ok(())}).unwrap();
    assert!(legacy_offline::complete(&db,root).unwrap_err().to_string().contains("本地修改"));
    db.read(|c| {assert_eq!(c.query_row("SELECT count(*) FROM legacy_sync_watermarks WHERE domain='legacy_offline_catalog'",[],|r|r.get::<_,i64>(0))?,0);Ok(())}).unwrap();
    db.write(|tx| {tx.execute("UPDATE catalog_state SET value=? WHERE key='revision'",[revision])?;Ok(())}).unwrap();
    let report = legacy_offline::complete(&db,root).unwrap();
    assert!(report.complete);
    assert_eq!(report.cancelled_imports,1);
    assert_eq!(report.recordings,407);
    db.read(|c| {
        assert_eq!(c.query_row("SELECT count(*) FROM catalog_pending",[],|r|r.get::<_,i64>(0))?,0);
        assert_eq!(c.query_row("SELECT count(*) FROM catalog_imports",[],|r|r.get::<_,i64>(0))?,0);
        assert_eq!(c.query_row("SELECT reason FROM native_metadata_auto_barrier",[],|r|r.get::<_,String>(0))?,"");
        assert_eq!(c.query_row("SELECT recording_id FROM catalog_sources WHERE track_id='offline-1'",[],|r|r.get::<_,String>(0))?,old);
        assert_eq!(c.query_row("SELECT payload FROM metadata_overrides WHERE entity_id=?",[old],|r|r.get::<_,String>(0))?,"{\"description\":\"Keep my note\"}");
        assert_eq!(c.query_row("SELECT count(*) FROM catalog_memberships m JOIN catalog_sources s ON s.id=m.source_id WHERE m.owner='playlists' AND s.track_id='remote-1'",[],|r|r.get::<_,i64>(0))?,1);
        assert_eq!(c.query_row("SELECT count(*) FROM catalog_memberships m JOIN catalog_sources s ON s.id=m.source_id WHERE s.track_id='uncommitted-2'",[],|r|r.get::<_,i64>(0))?,0);
        assert_eq!(c.query_row("SELECT horizon FROM metadata_history_imports",[],|r|r.get::<_,i64>(0))?,expected["horizon"].as_i64().unwrap());
        assert_eq!(c.query_row("SELECT count(*) FROM metadata_jobs",[],|r|r.get::<_,i64>(0))?,0);
        Ok(())
    }).unwrap();
    let ids = |db: &TwilightDb| db.read(|c| {let mut s=c.prepare("SELECT id FROM catalog_entities ORDER BY id")?;Ok(s.query_map([],|r|r.get::<_,String>(0))?.collect::<Result<Vec<_>,_>>()?)}).unwrap();
    let first = ids(&db);
    // A crash after the atomic catalog merge resumes from the exact generated identities.
    db.write(|tx| {tx.execute("UPDATE legacy_sync_watermarks SET watermark_text=json_set(watermark_text,'$.complete',json('false')) WHERE domain='legacy_offline_catalog'",[])?;Ok(())}).unwrap();
    drop(db);
    let moved = native.path().join("moved");
    std::fs::rename(&profile, &moved).unwrap();
    let db = TwilightDb::open(moved.join("twilight.sqlite")).unwrap();
    std::fs::rename(&source, root.join("source-unavailable.sqlite")).unwrap();
    sync_from_legacy_userdata(&db,Some(&root.join("missing-source"))).unwrap();
    assert_eq!(ids(&db),first);
    assert_eq!(std::fs::read(root.join("source-unavailable.sqlite")).unwrap(),before);
    assert!(!root.join("music-library.sqlite-wal").exists());
    let resumed = legacy_offline::status(&db).unwrap().unwrap();
    assert!(resumed.complete);
    assert!(resumed.snapshot.starts_with(&moved));
    let snapshot = Connection::open(&resumed.snapshot).unwrap();
    assert_eq!(snapshot.query_row("SELECT count(*) FROM catalog_pending",[],|r|r.get::<_,i64>(0)).unwrap(),0);
}
