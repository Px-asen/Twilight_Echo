use serde_json::{Value, json};
use twilight_db::{
    TwilightDb,
    library::{TrackInput, upsert_tracks},
    music_search::favorite_states,
    personal::{
        ensure_default_favorites_playlist, get_playlist_items, list_playlists, upsert_playlist,
    },
    playlist_membership::append_snapshots,
};

#[test]
fn resolved_snapshots_keep_their_source_when_local_ids_collide_and_publish_favorites() {
    let db = TwilightDb::open_in_memory().unwrap();
    upsert_tracks(
        &db,
        &[TrackInput {
            id: "collision".into(),
            title: "Local title".into(),
            source: "local".into(),
            file_path: "D:/Fixture/local.flac".into(),
            ..Default::default()
        }],
    )
    .unwrap();
    upsert_playlist(
        &db,
        "target",
        "Target",
        "manual",
        "",
        None,
        false,
        None,
        None,
        &[],
    )
    .unwrap();
    let remote = json!({"id":"collision","source":"fixture","title":"Remote title","artist":"Provider artist","providerTrackId":"42","filePath":"","subTrack":"part 2","custom":{"retained":true}});
    assert_eq!(
        append_snapshots(&db, "target", std::slice::from_ref(&remote)).unwrap(),
        1
    );
    assert_eq!(
        append_snapshots(&db, "target", std::slice::from_ref(&remote)).unwrap(),
        0
    );
    let rows = get_playlist_items(&db, "target").unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].source, "fixture");
    assert_eq!(
        serde_json::from_str::<Value>(rows[0].snapshot_json.as_deref().unwrap()).unwrap(),
        remote
    );
    ensure_default_favorites_playlist(&db).unwrap();
    let favorites = list_playlists(&db)
        .unwrap()
        .into_iter()
        .find(|p| p.is_favorites_backing)
        .unwrap();
    append_snapshots(&db, &favorites.id, std::slice::from_ref(&remote)).unwrap();
    assert_eq!(favorite_states(&db, &[remote]).unwrap(), vec![true]);
    let before = rows[0].entry_id.clone();
    assert!(
        append_snapshots(
            &db,
            "target",
            &[
                json!({"id":"new","source":"fixture"}),
                json!({"title":"invalid"})
            ]
        )
        .is_err()
    );
    assert_eq!(
        get_playlist_items(&db, "target")
            .unwrap()
            .iter()
            .map(|r| &r.entry_id)
            .collect::<Vec<_>>(),
        vec![&before]
    );
}

#[test]
fn imported_removal_keeps_refresh_lineage_and_rejects_old_membership() {
    let db = TwilightDb::open_in_memory().unwrap();
    db.write(|tx|{tx.execute("INSERT INTO playlists(id,name,kind,revision,created_at,updated_at,metadata_json) VALUES('imported','Imported','imported',1,1,1,?1)",[json!({"imported":{"version":1,"generation":"source-lineage","membershipRevision":0,"source":{"kind":"platform","platform":"fixture","playlistId":"42"},"complete":true,"entries":[]}}).to_string()])?;Ok(())}).unwrap();
    let values = [
        json!({"id":"fixture:1","source":"fixture","title":"Repeated"}),
        json!({"id":"fixture:2","source":"fixture","title":"Survivor"}),
        json!({"id":"fixture:1","source":"fixture","title":"Repeated"}),
    ];
    append_snapshots(&db, "imported", &values).unwrap();
    let view =
        twilight_db::playlist_view::open_playlist(&db, "imported", &Default::default()).unwrap();
    assert_eq!(
        twilight_db::queue_external_playlist::remove_track(&db, &view, "fixture:1").unwrap(),
        2
    );
    let remaining = get_playlist_items(&db, "imported").unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].position, 0);
    assert_eq!(
        serde_json::from_str::<Value>(remaining[0].external_entry_json.as_deref().unwrap())
            .unwrap()["position"],
        0
    );
    let doc = twilight_db::external_import::document(&db, "imported").unwrap();
    assert_eq!(doc["imported"]["refreshGeneration"], "source-lineage");
    assert_eq!(doc["imported"]["membershipRevision"], 2);
    assert_eq!(doc["imported"]["locallyEdited"], true);
    assert!(twilight_db::queue_external_playlist::remove_track(&db, &view, "fixture:2").is_err());
    assert_eq!(get_playlist_items(&db, "imported").unwrap().len(), 1);
}
