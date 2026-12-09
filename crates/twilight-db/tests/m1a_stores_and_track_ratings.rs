use std::collections::HashMap;

use twilight_db::{
    DbError, TwilightDb,
    focus_store::{delete_preset, get_focus_state, list_presets, rename_preset, save_preset_checked},
    genre_store::{list_tree, list_unmapped},
    inbox_store::{InboxDecisionUpsert, InboxStatus, load_decisions, write_decisions},
    library::{TrackInput, upsert_tracks},
    music_ratings::{recording_detail, recording_history, set_recording, set_track_rating, track_detail},
    personal::{
        preview_listening_stats_clear, record_listening_event, seed_builtin_genres,
        update_listening_track_metadata,
    },
    schema::SCHEMA_VERSION,
};

fn read_browse_rev(db: &TwilightDb, scope: &str) -> i64 {
    db.read(|c| {
        c.query_row(
            "SELECT revision FROM browse_revisions WHERE scope = ?1",
            [scope],
            |r| r.get(0),
        )
        .map_err(Into::into)
    })
    .unwrap()
}

fn seed_track_catalog(db: &TwilightDb) {
    upsert_tracks(
        db,
        &[
            TrackInput {
                id: "trk-a".into(),
                title: "Echo One".into(),
                artist: "Artist A".into(),
                album: "Album X".into(),
                source: "local".into(),
                file_path: "D:/music/trk-a.flac".into(),
                ..Default::default()
            },
            TrackInput {
                id: "trk-b".into(),
                title: "Echo One (Remaster)".into(),
                artist: "Artist A".into(),
                album: "Album Y".into(),
                source: "local".into(),
                file_path: "D:/music/trk-b.flac".into(),
                ..Default::default()
            },
            TrackInput {
                id: "trk-unindexed".into(),
                title: "Unindexed".into(),
                artist: "Artist B".into(),
                album: "Album Z".into(),
                source: "local".into(),
                file_path: "D:/music/trk-unindexed.flac".into(),
                ..Default::default()
            },
        ],
    )
    .unwrap();
    db.write(|tx| {
        tx.execute_batch(
            "INSERT INTO catalog_entities(id, kind, title, artist, identity) VALUES
                ('rec-1', 'recording', 'Echo One', 'Artist A', 'source'),
                ('rec-2', 'recording', 'Echo One (Remaster)', 'Artist A', 'source'),
                ('rel-1', 'release', 'Album X', 'Artist A', 'source');
             INSERT INTO catalog_sources(id, source_key, provider, track_id, recording_id, release_id, album_key, payload, availability) VALUES
                ('src-1', 'sk-1', 'local', 'trk-a', 'rec-1', 'rel-1', 'ak-1', '{}', 'indexed'),
                ('src-2', 'sk-2', 'local', 'trk-b', 'rec-2', 'rel-1', 'ak-1', '{}', 'indexed');
             INSERT INTO catalog_memberships SELECT 'lib', id FROM catalog_sources;",
        )?;
        Ok(())
    })
    .unwrap();
}

#[test]
fn schema_tables_and_browse_revisions_are_seeded() {
    assert_eq!(SCHEMA_VERSION, 22);
    let db = TwilightDb::open_in_memory().unwrap();
    db.read(|conn| {
        let ver: i32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        assert_eq!(ver, SCHEMA_VERSION);

        for scope in ["inbox", "focus", "genres"] {
            let rev: i64 = conn.query_row(
                "SELECT revision FROM browse_revisions WHERE scope = ?1",
                [scope],
                |r| r.get(0),
            )?;
            assert_eq!(rev, i64::from(scope == "genres"));
        }

        for table in [
            "library_inbox_decisions",
            "music_genre_scoped_aliases",
            "music_genre_evidence",
            "music_genre_overrides",
        ] {
            let exists: bool = conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
                [table],
                |r| r.get(0),
            )?;
            assert!(exists, "missing table {table}");
        }

        conn.prepare("SELECT normalized_name, name_revision, query_revision FROM personal_focus_presets LIMIT 0")?;
        conn.prepare("SELECT name_en, dictionary_version, user_modified FROM music_genres LIMIT 0")?;
        Ok(())
    })
    .unwrap();

    seed_builtin_genres(&db).unwrap();
    assert!(!list_tree(&db).unwrap().is_empty());
    assert!(list_unmapped(&db).unwrap().is_empty());

    let preset = save_preset_checked(&db, "p1", "  Hi-Res   Favorites ", "desc", "{}", 1, true, None).unwrap();
    assert_eq!(preset.normalized_name, "hi-res favorites");
    assert_eq!(preset.name_revision, 1);
    assert_eq!(preset.query_revision, 1);

    let renamed = rename_preset(&db, "p1", "Lossless Favorites", 1).unwrap();
    assert_eq!(renamed.name_revision, 2);
    assert!(matches!(
        rename_preset(&db, "p1", "Conflict", 1),
        Err(DbError::StaleRevision { expected: 1, actual: 2 })
    ));
    assert_eq!(list_presets(&db).unwrap().len(), 1);
    assert!(get_focus_state(&db).unwrap().focus_revision >= 2);
    assert!(delete_preset(&db, "p1", Some(1)).unwrap());
}

#[test]
fn inbox_store_optimistic_concurrency_pending_delete_and_legacy_migration() {
    let db = TwilightDb::open_in_memory().unwrap();
    // Seed legacy core:inbox payload before first load_decisions call.
    db.write(|tx| {
        let mut legacy: HashMap<String, serde_json::Value> = HashMap::new();
        legacy.insert(
            "cover:1".into(),
            serde_json::json!({"fingerprint": "fp-1", "status": "ignored", "order": 1}),
        );
        legacy.insert(
            "tags:2".into(),
            serde_json::json!({"fingerprint": "fp-2", "status": "done", "order": 2}),
        );
        tx.execute(
            "INSERT INTO app_kv_domains(domain, revision, payload_json, updated_at)
             VALUES('core:inbox', 5, ?1, 100)",
            [serde_json::to_string(&legacy).unwrap()],
        )?;
        Ok(())
    })
    .unwrap();

    let loaded = load_decisions(&db).unwrap();
    assert_eq!(loaded.decisions.len(), 2);
    assert_eq!(loaded.decisions["cover:1"].status, InboxStatus::Ignored);
    assert_eq!(loaded.decisions["tags:2"].status, InboxStatus::Done);
    let rev = loaded.revision;
    assert!(rev >= 1);

    // Stale revision check
    let stale = write_decisions(
        &db,
        Some(rev + 99),
        &[InboxDecisionUpsert {
            issue_key: "dup:3".into(),
            fingerprint: "fp-3".into(),
            status: InboxStatus::Done,
            order_seq: 3,
        }],
        &[],
        200,
    );
    assert!(matches!(stale, Err(DbError::StaleRevision { .. })));

    // Pending removes decision; done upserts decision
    let next = write_decisions(
        &db,
        Some(rev),
        &[
            InboxDecisionUpsert {
                issue_key: "cover:1".into(),
                fingerprint: "fp-1".into(),
                status: InboxStatus::Pending,
                order_seq: 1,
            },
            InboxDecisionUpsert {
                issue_key: "dup:3".into(),
                fingerprint: "fp-3".into(),
                status: InboxStatus::Done,
                order_seq: 3,
            },
        ],
        &[],
        300,
    )
    .unwrap();
    assert!(!next.decisions.contains_key("cover:1"));
    assert_eq!(next.decisions["dup:3"].status, InboxStatus::Done);
    assert_eq!(next.revision, rev + 1);
}

#[test]
fn track_and_recording_half_star_ratings_mirror_and_enforce_revisions() {
    let db = TwilightDb::open_in_memory().unwrap();
    seed_track_catalog(&db);

    // Unindexed track fails cleanly
    assert!(track_detail(&db, "trk-unindexed").is_err());

    let detail_a = track_detail(&db, "trk-a").unwrap();
    assert_eq!(detail_a.kind, "recording");
    assert_eq!(detail_a.value, None);

    // Invalid step bounds
    for bad in [0, 11] {
        assert!(set_track_rating(&db, "trk-a", Some(&detail_a.token), Some(bad), 100).is_err());
    }

    // Half-star set (7 = 3.5 stars)
    let lib_before = read_browse_rev(&db, "library");
    let saved = set_track_rating(&db, "trk-a", Some(&detail_a.token), Some(7), 200).unwrap();
    assert_eq!(saved.value.as_ref().unwrap().steps, Some(7));

    // Mirror to tracks.rating_steps and bump 'library'
    let steps_a: Option<i64> = db
        .read(|c| {
            c.query_row(
                "SELECT rating_steps FROM tracks WHERE id = 'trk-a'",
                [],
                |r| r.get(0),
            )
            .map_err(Into::into)
        })
        .unwrap();
    let lib_after = read_browse_rev(&db, "library");
    assert_eq!(steps_a, Some(7));
    assert!(lib_after > lib_before);

    // Stale token rejected
    assert!(matches!(
        set_track_rating(&db, "trk-a", Some(&detail_a.token), Some(9), 210),
        Err(DbError::StaleRevision { .. })
    ));

    // Confirmed shared recording identity syncs across trk-a and trk-b
    db.write(|tx| {
        tx.execute_batch(
            "INSERT INTO identity_targets
                VALUES('id-rec-shared', 'mb', 'recording', 'mb-rec-1', 'Echo One');
             INSERT INTO metadata_identity_links
                VALUES('lnk-1', 'rec-1', 'recording', 2, 'id-rec-shared', 'confirmed'),
                      ('lnk-2', 'rec-2', 'recording', 2, 'id-rec-shared', 'confirmed');",
        )?;
        Ok(())
    })
    .unwrap();

    let rec2_detail = recording_detail(&db, "rec-2").unwrap();
    assert_eq!(rec2_detail.scope, "identity");
    let shared_saved = set_recording(&db, "rec-2", &rec2_detail.token, Some(9), 300).unwrap();
    assert_eq!(shared_saved.value.as_ref().unwrap().steps, Some(9));
    assert_eq!(
        track_detail(&db, "trk-a").unwrap().value.unwrap().steps,
        Some(9)
    );

    let (mirrored_a, mirrored_b): (Option<i64>, Option<i64>) = db
        .read(|c| {
            let a = c.query_row("SELECT rating_steps FROM tracks WHERE id='trk-a'", [], |r| r.get(0))?;
            let b = c.query_row("SELECT rating_steps FROM tracks WHERE id='trk-b'", [], |r| r.get(0))?;
            Ok((a, b))
        })
        .unwrap();
    assert_eq!((mirrored_a, mirrored_b), (Some(9), Some(9)));

    // Clear sets rating_steps to NULL
    let cleared = set_track_rating(&db, "trk-a", Some(&shared_saved.token), None, 400).unwrap();
    assert_eq!(cleared.value.unwrap().steps, None);
    let hist = recording_history(&db, "rec-1", None, 0, 10).unwrap();
    assert_eq!(hist.total, 2);
}

#[test]
fn listening_track_metadata_and_clear_preview_work() {
    let db = TwilightDb::open_in_memory().unwrap();
    seed_track_catalog(&db);

    record_listening_event(
        &db,
        "logic:echo_one",
        "Echo One",
        "Artist A",
        "2026-11-20",
        12.5,
        1,
        0,
        0,
        1_700_000_000_000,
        None,
        None,
    )
    .unwrap();
    let snap = serde_json::json!({
        "id": "trk-a",
        "title": "Echo One",
        "artist": "Artist A",
        "format": "FLAC",
        "duration": 240.0,
        "source": "local"
    })
    .to_string();
    update_listening_track_metadata(
        &db,
        "logic:echo_one",
        "local",
        "trk-a",
        Some(&snap),
        1,
        1_700_000_000_000,
    )
    .unwrap();
    // Duplicate upsert of same trackId does not duplicate source_ids_json entry
    update_listening_track_metadata(
        &db,
        "logic:echo_one",
        "local",
        "trk-a",
        None,
        0,
        1_700_000_005_000,
    )
    .unwrap();

    let (source_ids_raw, snap_raw, play_count, last_played_at): (String, Option<String>, i64, i64) = db
        .read(|c| {
            let (s, snap): (String, Option<String>) = c.query_row(
                "SELECT source_ids_json, track_snapshot_json FROM listening_track_stats WHERE stat_key = 'logic:echo_one'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            let (pc, lp): (i64, i64) = c.query_row(
                "SELECT play_count, last_played_at FROM tracks WHERE id = 'trk-a'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            Ok((s, snap, pc, lp))
        })
        .unwrap();
    let arr: Vec<serde_json::Value> = serde_json::from_str(&source_ids_raw).unwrap();
    assert_eq!(arr.len(), 1);
    assert_eq!(arr[0]["trackId"], "trk-a");
    assert!(snap_raw.is_some());
    assert_eq!(play_count, 1);
    assert_eq!(last_played_at, 1_700_000_005_000);

    // Undated extra track stats row to test has_undated_tracks
    db.write(|tx| {
        tx.execute(
            "INSERT INTO listening_track_stats(stat_key, title, artist, seconds, plays, updated_at)
             VALUES('undated-key', 'Old', 'Artist', 30.0, 2, 100)",
            [],
        )?;
        Ok(())
    })
    .unwrap();

    let ranged = preview_listening_stats_clear(&db, Some("2026-11-20"), Some("2026-11-20")).unwrap();
    assert_eq!(ranged.day_count, 1);
    assert_eq!(ranged.track_count, 1);
    assert!((ranged.seconds - 12.5).abs() < 1e-6);
    assert!(ranged.has_undated_tracks);

    let all = preview_listening_stats_clear(&db, None, None).unwrap();
    assert_eq!(all.day_count, 1);
    assert_eq!(all.track_count, 2);
    assert!((all.seconds - 42.5).abs() < 1e-6);
    assert!(!all.has_undated_tracks);
}
