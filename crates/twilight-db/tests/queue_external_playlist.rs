use rusqlite::params;
use serde_json::{Value, json};
use twilight_db::{TwilightDb, external_import, queue_external_playlist::append_tx};

fn seed(db: &TwilightDb, refresh: Option<&str>) {
    let mut metadata = json!({"pinnedAt":"retained-pin","imported":{
        "version":1,"generation":"matching-old","membershipRevision":7,
        "source":{"kind":"platform","label":"QQ","platform":"qq","playlistId":"12"},
        "complete":false,"expectedTotal":9,"readError":"之前读取中断",
        "importedAt":"2026-11-25T00:00:00Z"
    }});
    if let Some(refresh) = refresh {
        metadata["imported"]["refreshGeneration"] = refresh.into();
    }
    let entry = json!({"entryId":"existing","position":0,"revision":4,
        "original":{"title":"Original duplicate","locations":["remote-source"]},
        "resolution":{"state":"streaming","track":{"id":"qq:2","source":"qq","title":"Original duplicate"}}
    });
    db.write(|tx| {
        tx.execute("INSERT INTO playlists(id,name,kind,description,cover_ref,external_source_path,revision,created_at,updated_at,metadata_json) VALUES('imported','Keep name','imported','Keep description','cover://keep','D:/source.m3u',5,10,20,?1)",[metadata.to_string()])?;
        tx.execute("INSERT INTO playlist_items(playlist_id,position,entry_id,track_id,source,snapshot_json,added_at,external_entry_json) VALUES('imported',0,'existing','qq:2','qq',?1,10,?2)",params![entry["resolution"]["track"].to_string(),entry.to_string()])?;
        Ok(())
    }).unwrap();
}
fn chosen() -> Value {
    json!({"id":"qq:2","source":"qq","title":"Chosen duplicate","artist":"Mira",
        "album":"Night","duration":140.5,"isrc":"CN-TEST-001","filePath":"",
        "queueEntryId":"clicked-occurrence","providerTrackId":"2",
        "cueRange":{"startSeconds":13.5,"endSeconds":154},"subTrack":"selector"})
}
fn read(db: &TwilightDb) -> Value {
    external_import::document(db, "imported").unwrap()
}

#[test]
fn duplicate_additions_keep_occurrences_snapshots_and_refresh_lineage() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("queue.sqlite");
    let db = TwilightDb::open(&path).unwrap();
    seed(&db, Some("source-refresh"));
    let before = read(&db);
    let snapshot = chosen();
    for now in [100, 101] {
        assert_eq!(
            db.write(|tx| append_tx(tx, "imported", &snapshot, now))
                .unwrap(),
            1
        );
    }
    let after = read(&db);
    let entries = after["imported"]["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0], before["imported"]["entries"][0]);
    assert_ne!(entries[1]["entryId"], entries[2]["entryId"]);
    for (position, entry) in entries.iter().enumerate().skip(1) {
        assert_eq!(entry["position"], position);
        assert_eq!(entry["revision"], 0);
        assert_eq!(entry["manualBinding"], snapshot);
        assert_eq!(entry["resolution"]["track"], snapshot);
        assert_eq!(entry["resolution"]["state"], "streaming");
        assert_eq!(entry["original"]["isrc"], "CN-TEST-001");
    }
    assert_eq!(after["imported"]["refreshGeneration"], "source-refresh");
    assert_eq!(after["imported"]["membershipRevision"], 9);
    assert_eq!(after["imported"]["locallyEdited"], true);
    for field in [
        "source",
        "complete",
        "expectedTotal",
        "readError",
        "importedAt",
    ] {
        assert_eq!(after["imported"][field], before["imported"][field]);
    }
    assert_eq!(after["name"], "Keep name");
    assert_eq!(after["pinnedAt"], "retained-pin");
    drop(db);
    let reopened = TwilightDb::open(&path).unwrap();
    assert_eq!(read(&reopened), after);
}

#[test]
fn old_matching_jobs_cannot_overwrite_members_after_a_local_append() {
    let tmp = tempfile::tempdir().unwrap();
    let db = TwilightDb::open(tmp.path().join("queue.sqlite")).unwrap();
    seed(&db, None);
    let mut old = external_import::context(&db, Some("imported")).unwrap();
    // Make the pending refresh valid so rejection proves its revision fence.
    old["target"]["imported"]["complete"] = true.into();
    let mut local = chosen();
    local["id"] = "local:cue".into();
    local["source"] = "local".into();
    local["filePath"] = "D:\\Music\\disc.flac".into();
    db.write(|tx| append_tx(tx, "imported", &local, 100))
        .unwrap();
    let after = read(&db);
    assert_eq!(after["imported"]["refreshGeneration"], "matching-old");
    assert_ne!(after["imported"]["generation"], "matching-old");
    assert_eq!(
        after["imported"]["entries"][1]["resolution"]["state"],
        "local"
    );
    assert!(
        !external_import::apply(
            &db,
            &json!({"id":"imported","generation":"matching-old","updates":[{
                "entryId":"existing","revision":4,"resolution":{"state":"missing"}
            }]})
        )
        .unwrap()
    );
    assert!(
        external_import::commit(
            &db,
            &json!({"doc":old["target"],"target":"imported","expected":old["revision"]})
        )
        .is_err()
    );
    assert_eq!(read(&db), after);
}

#[test]
fn membership_edit_compacts_positions_without_changing_existing_entry_identity() {
    let tmp = tempfile::tempdir().unwrap();
    let db = TwilightDb::open(tmp.path().join("queue.sqlite")).unwrap();
    seed(&db, None);
    db.write(|tx| {
        tx.execute("UPDATE playlist_items SET position=7,external_entry_json=json_set(external_entry_json,'$.position',42) WHERE playlist_id='imported'",[])?;
        append_tx(tx,"imported",&chosen(),100)?;
        Ok(())
    }).unwrap();
    let after = read(&db);
    assert_eq!(after["imported"]["entries"][0]["entryId"], "existing");
    assert_eq!(after["imported"]["entries"][0]["revision"], 4);
    assert_eq!(after["imported"]["entries"][0]["position"], 0);
    assert_eq!(after["imported"]["entries"][1]["position"], 1);
}

#[test]
fn failed_publication_rolls_back_member_and_lineage_then_can_retry() {
    let tmp = tempfile::tempdir().unwrap();
    let db = TwilightDb::open(tmp.path().join("queue.sqlite")).unwrap();
    seed(&db, None);
    let before = read(&db);
    db.write(|tx|{tx.execute_batch("CREATE TRIGGER fail_queue_import BEFORE UPDATE ON playlists BEGIN SELECT RAISE(ABORT,'disk full'); END")?;Ok(())}).unwrap();
    assert!(
        db.write(|tx| append_tx(tx, "imported", &chosen(), 100))
            .is_err()
    );
    assert_eq!(read(&db), before);
    db.write(|tx| {
        tx.execute_batch("DROP TRIGGER fail_queue_import")?;
        Ok(())
    })
    .unwrap();
    assert_eq!(
        db.write(|tx| append_tx(tx, "imported", &chosen(), 101))
            .unwrap(),
        1
    );
    assert_eq!(read(&db)["imported"]["membershipRevision"], 8);
    assert!(
        db.write(|tx| append_tx(tx, "missing", &chosen(), 102))
            .is_err()
    );
}

#[test]
fn twenty_thousand_limit_is_checked_before_mutating_members_or_lineage() {
    let tmp = tempfile::tempdir().unwrap();
    let db = TwilightDb::open(tmp.path().join("queue.sqlite")).unwrap();
    seed(&db, None);
    db.write(|tx|{
        tx.execute_batch("WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<19998)
         INSERT INTO playlist_items(playlist_id,position,entry_id,track_id,source,snapshot_json,added_at,external_entry_json)
         SELECT 'imported',i,'duplicate-'||i,'qq:2','qq','{\"id\":\"qq:2\",\"source\":\"qq\"}',10,
         json_object('entryId','duplicate-'||i,'position',i,'revision',0,'original',json('{}'),'resolution',json('{\"state\":\"streaming\",\"track\":{\"id\":\"qq:2\",\"source\":\"qq\"}}')) FROM n")?;
        Ok(())
    }).unwrap();
    assert_eq!(
        db.write(|tx| append_tx(tx, "imported", &chosen(), 100))
            .unwrap(),
        1
    );
    let state = || {
        db.read(|c| Ok(c.query_row("SELECT metadata_json,revision,(SELECT count(*) FROM playlist_items WHERE playlist_id='imported') FROM playlists WHERE id='imported'",[],|r|Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?,r.get::<_,usize>(2)?)))?)).unwrap()
    };
    let before = state();
    assert_eq!(before.2, 20_000);
    assert!(
        db.write(|tx| append_tx(tx, "imported", &chosen(), 101))
            .is_err()
    );
    assert_eq!(state(), before);
}
