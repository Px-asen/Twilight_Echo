use rusqlite::params;
use serde_json::{Value, json};
use std::sync::atomic::AtomicBool;
use twilight_db::{
    DbResult, TwilightDb,
    library::{TrackInput, upsert_tracks},
    manual_members::{Edit, Members},
    personal::{
        PlaylistItemInput, ensure_default_favorites_playlist, get_playlist_items, list_playlists,
        upsert_playlist,
    },
    playlist_view::{PlaylistQuery, open_playlist},
};

fn item(entry: &str, value: Value) -> PlaylistItemInput {
    PlaylistItemInput {
        entry_id: Some(entry.into()),
        track_id: value["id"].as_str().unwrap().into(),
        source: value["source"].as_str().unwrap_or("local").into(),
        file_path: value["filePath"].as_str().unwrap_or("").into(),
        snapshot_json: Some(value.to_string()),
        added_at: 1,
    }
}
fn remote(id: &str, artist: &str) -> Value {
    json!({"id":id,"source":"mock","title":"Same title","artist":artist,"filePath":"","providerTrackId":id,"duration":123.5,"cueRange":{"startSeconds":11,"endSeconds":23},"subTrack":"second","custom":{"keep":true}})
}
fn save(db: &TwilightDb, id: &str, items: &[PlaylistItemInput]) -> DbResult<()> {
    upsert_playlist(db, id, id, "manual", "", None, false, None, None, items)
}
fn capture(db: &TwilightDb, id: &str, start: usize, end: usize) -> DbResult<Members> {
    let v = open_playlist(db, id, &PlaylistQuery::default())?;
    Members::capture(db, &v, start, &[(start, end)])
}
fn imported(db: &TwilightDb) -> DbResult<()> {
    db.write(|tx|{tx.execute("INSERT INTO playlists(id,name,kind,revision,created_at,updated_at,metadata_json) VALUES('imported','Imported','imported',1,1,1,?1)",[json!({"imported":{"version":1,"generation":"before","membershipRevision":3,"source":{"kind":"platform","platform":"mock","playlistId":"fixture"},"complete":true,"entries":[]}}).to_string()])?;Ok(())})
}
fn values(db: &TwilightDb, id: &str) -> DbResult<Vec<Value>> {
    get_playlist_items(db, id)?
        .into_iter()
        .map(|r| Ok(serde_json::from_str(r.snapshot_json.as_deref().unwrap())?))
        .collect()
}

#[test]
fn large_selection_appends_all_imported_occurrences_and_manual_targets_deduplicate_ids()
-> DbResult<()> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("manual.sqlite");
    let db = TwilightDb::open(&path)?;
    let mut rows = (0..407)
        .map(|i| {
            item(
                &format!("entry-{i}"),
                remote(&format!("mock:{i}"), if i == 200 { "Mira" } else { "Nils" }),
            )
        })
        .collect::<Vec<_>>();
    rows.push(item(
        "repeat",
        remote("mock:200", "Repeated provider occurrence"),
    ));
    save(&db, "source", &rows)?;
    save(&db, "manual", &[])?;
    imported(&db)?;
    let selected = capture(&db, "source", 0, 408)?;
    assert_eq!(selected.queue()?.len(), 408);
    assert_eq!(selected.edit(&db, Edit::Add("manual".into()))?, 407);
    assert_eq!(selected.edit(&db, Edit::Add("imported".into()))?, 408);
    let document = twilight_db::external_import::document(&db, "imported")?;
    let entries = document["imported"]["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 408);
    assert_ne!(entries[200]["entryId"], entries[407]["entryId"]);
    assert_eq!(entries[200]["manualBinding"]["artist"], "Mira");
    assert_eq!(
        entries[407]["manualBinding"]["artist"],
        "Repeated provider occurrence"
    );
    assert_eq!(
        entries[407]["manualBinding"]["cueRange"]["startSeconds"],
        11
    );
    assert_eq!(document["imported"]["membershipRevision"], 4);
    assert_eq!(document["imported"]["refreshGeneration"], "before");
    drop(db);
    let reopened = TwilightDb::open(path)?;
    assert_eq!(
        twilight_db::external_import::document(&reopened, "imported")?,
        document
    );
    Ok(())
}

#[test]
fn move_is_atomic_across_imported_publication_and_source_delete_then_retry_succeeds() -> DbResult<()>
{
    let db = TwilightDb::open_in_memory()?;
    save(
        &db,
        "source",
        &[
            item("one", remote("mock:1", "Mira")),
            item("two", remote("mock:2", "Nils")),
        ],
    )?;
    imported(&db)?;
    let selected = capture(&db, "source", 0, 2)?;
    let before = twilight_db::external_import::document(&db, "imported")?;
    db.write(|tx|{tx.execute_batch("CREATE TRIGGER fail_manual_delete BEFORE DELETE ON playlist_items WHEN OLD.playlist_id='source' BEGIN SELECT RAISE(ABORT,'disk full'); END")?;Ok(())})?;
    assert!(selected.edit(&db, Edit::Move("imported".into())).is_err());
    assert_eq!(get_playlist_items(&db, "source")?.len(), 2);
    assert_eq!(
        twilight_db::external_import::document(&db, "imported")?,
        before
    );
    db.write(|tx| {
        tx.execute_batch("DROP TRIGGER fail_manual_delete")?;
        Ok(())
    })?;
    assert_eq!(selected.edit(&db, Edit::Move("imported".into()))?, 2);
    assert!(get_playlist_items(&db, "source")?.is_empty());
    assert_eq!(get_playlist_items(&db, "imported")?.len(), 2);
    Ok(())
}

#[test]
fn default_favorites_add_move_remove_publish_recording_history_and_survive_restart() -> DbResult<()>
{
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fav.sqlite");
    let db = TwilightDb::open(&path)?;
    ensure_default_favorites_playlist(&db)?;
    let fav = list_playlists(&db)?
        .into_iter()
        .find(|p| p.is_favorites_backing)
        .unwrap()
        .id;
    save(
        &db,
        "source",
        &[
            item("one", remote("mock:1", "Mira")),
            item("two", remote("mock:2", "Nils")),
        ],
    )?;
    save(&db, "away", &[])?;
    let selected = capture(&db, "source", 0, 2)?;
    assert_eq!(selected.edit(&db, Edit::Add(fav.clone()))?, 2);
    assert_eq!(
        twilight_db::music_search::favorite_states(&db, &selected.snapshots()?)?,
        [true, true]
    );
    assert_eq!(selected.edit(&db, Edit::Add(fav.clone()))?, 0);
    let from = capture(&db, &fav, 0, 1)?;
    assert_eq!(from.edit(&db, Edit::Move("away".into()))?, 1);
    assert_eq!(
        twilight_db::music_search::favorite_states(&db, &selected.snapshots()?)?,
        [false, true]
    );
    capture(&db, &fav, 0, 1)?.edit(&db, Edit::Remove)?;
    assert_eq!(
        twilight_db::music_search::favorite_states(&db, &selected.snapshots()?)?,
        [false, false]
    );
    let history=db.read(|c|Ok(c.query_row("SELECT count(*) FROM personal_preference_history WHERE source='gpui' AND reason='playlist_unfavorite' AND state='none' AND revision=2 AND target_key LIKE '%recording%'",[],|r|r.get::<_,usize>(0))?))?;
    assert_eq!(history, 2);
    drop(db);
    let db = TwilightDb::open(path)?;
    assert_eq!(
        twilight_db::music_search::favorite_states(&db, &selected.snapshots()?)?,
        [false, false]
    );
    assert_eq!(values(&db, "away")?[0]["custom"]["keep"], true);
    Ok(())
}

#[test]
fn explicitly_adding_a_suppressed_favorite_revives_it_once_and_preserves_other_bans() -> DbResult<()>
{
    let db = TwilightDb::open_in_memory()?;
    ensure_default_favorites_playlist(&db)?;
    let fav = list_playlists(&db)?
        .into_iter()
        .find(|p| p.is_favorites_backing)
        .unwrap()
        .id;
    save(
        &db,
        "source",
        &[
            item("one", remote("mock:1", "Mira")),
            item("two", remote("mock:2", "Nils")),
        ],
    )?;
    let selected = capture(&db, "source", 0, 2)?;
    selected.edit(&db, Edit::Add(fav.clone()))?;
    db.write(|tx| {
        tx.execute(
            "UPDATE personal_preference_values SET state='ban' WHERE target_key LIKE '%recording%'",
            [],
        )?;
        Ok(())
    })?;
    assert_eq!(
        twilight_db::music_search::favorite_states(&db, &selected.snapshots()?)?,
        [false, false]
    );
    assert_eq!(
        capture(&db, "source", 0, 1)?.edit(&db, Edit::Add(fav.clone()))?,
        1
    );
    assert_eq!(
        twilight_db::music_search::favorite_states(&db, &selected.snapshots()?)?,
        [true, false]
    );
    assert_eq!(get_playlist_items(&db, &fav)?.len(), 2);
    Ok(())
}

#[test]
fn creates_remote_only_selection_failure_retry_same_name_and_cancellation() -> DbResult<()> {
    let db = TwilightDb::open_in_memory()?;
    save(
        &db,
        "source",
        &[
            item("one", remote("mock:1", "Mira")),
            item("two", remote("mock:2", "Nils")),
        ],
    )?;
    let selected = capture(&db, "source", 0, 2)?;
    assert!(
        selected
            .create(&db, "Cancelled", Some(&AtomicBool::new(true)))
            .is_err()
    );
    db.write(|tx|{tx.execute_batch("CREATE TRIGGER fail_creation BEFORE INSERT ON playlist_items WHEN NEW.playlist_id!='source' BEGIN SELECT RAISE(ABORT,'disk full'); END")?;Ok(())})?;
    assert!(selected.create(&db, "Recovered", None).is_err());
    assert_eq!(list_playlists(&db)?.len(), 1);
    db.write(|tx| {
        tx.execute_batch("DROP TRIGGER fail_creation")?;
        Ok(())
    })?;
    let (id, n) = selected.create(&db, "Recovered", None)?;
    assert_eq!(n, 2);
    let (same, n) = selected.create(&db, " Recovered ", None)?;
    assert_eq!(same, id);
    assert_eq!(n, 0);
    assert_eq!(values(&db, &id)?[1]["artist"], "Nils");
    Ok(())
}

#[test]
fn selection_keeps_latest_source_order_skips_removed_rows_and_rejects_reused_identity()
-> DbResult<()> {
    let db = TwilightDb::open_in_memory()?;
    save(
        &db,
        "source",
        &[
            item("one", remote("mock:1", "Mira")),
            item("two", remote("mock:2", "Nils")),
            item("three", remote("mock:3", "Other")),
        ],
    )?;
    save(&db, "target", &[])?;
    let selected = capture(&db, "source", 0, 3)?;
    db.write(|tx|{tx.execute_batch("DELETE FROM playlist_items WHERE entry_id='two'; UPDATE playlist_items SET position=20 WHERE entry_id='one'; UPDATE playlist_items SET snapshot_json=json_set(snapshot_json,'$.artist','Current') WHERE entry_id='three';")?;Ok(())})?;
    assert_eq!(selected.edit(&db, Edit::Add("target".into()))?, 2);
    let current = values(&db, "target")?;
    assert_eq!(current[0]["id"], "mock:3");
    assert_eq!(current[0]["artist"], "Current");
    assert_eq!(current[1]["id"], "mock:1");
    db.write(|tx| {
        tx.execute(
            "UPDATE playlist_items SET track_id='wrong' WHERE entry_id='one'",
            [],
        )?;
        Ok(())
    })?;
    assert!(selected.edit(&db, Edit::Remove).is_err());
    assert_eq!(get_playlist_items(&db, "source")?.len(), 2);
    Ok(())
}

#[test]
fn local_track_extension_and_offline_cue_payload_survive_capture_and_create() -> DbResult<()> {
    let db = TwilightDb::open_in_memory()?;
    upsert_tracks(
        &db,
        &[TrackInput {
            id: "local-a".into(),
            source: "local".into(),
            title: "Current title".into(),
            file_path: "D:/Music/a.flac".into(),
            ..Default::default()
        }],
    )?;
    db.write(|tx|{tx.execute("INSERT INTO track_ext(track_id,source_payload_json) VALUES('local-a',?1) ON CONFLICT(track_id) DO UPDATE SET source_payload_json=excluded.source_payload_json",[json!({"providerTrackId":"native-extension","custom":{"keep":true}}).to_string()])?;Ok(())})?;
    let local =
        json!({"id":"local-a","source":"local","filePath":"D:/Music/a.flac","title":"Old title"});
    let cue = json!({"id":"offline","source":"local","filePath":"D:/Missing/disc.flac","title":"Cue part","cueRange":{"startSeconds":12,"endSeconds":45},"subTrack":"3","discImage":{"format":"sacd"}});
    save(&db, "source", &[item("one", local), item("two", cue)])?;
    let selected = capture(&db, "source", 0, 2)?;
    assert_eq!(
        selected.snapshots()?[0]["providerTrackId"],
        "native-extension"
    );
    assert_eq!(selected.snapshots()?[0]["title"], "Current title");
    let (id, _) = selected.create(&db, "Full snapshots", None)?;
    let saved = values(&db, &id)?;
    assert_eq!(saved[0]["custom"]["keep"], true);
    assert_eq!(saved[1]["cueRange"]["startSeconds"], 12);
    assert_eq!(saved[1]["discImage"]["format"], "sacd");
    // A selected saved snapshot never borrows a new library file that reused its ID.
    db.write(|tx|{tx.execute("UPDATE playlist_items SET snapshot_json=json_set(snapshot_json,'$.title','Latest offline') WHERE entry_id='two'",params![])?;Ok(())})?;
    Ok(())
}
