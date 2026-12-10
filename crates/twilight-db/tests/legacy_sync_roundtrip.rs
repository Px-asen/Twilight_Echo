use std::fs;
use std::path::Path;

use rusqlite::{Connection, params};
use tempfile::TempDir;
use twilight_db::library::{TrackInput, get_track_by_id, upsert_tracks};
use twilight_db::personal::{
    PreferenceState, build_target_key, get_app_kv_domain, get_playlist_items, get_preference,
    get_rating, list_playlists, record_listening_event, set_rating,
};
use twilight_db::queue::{QueuePlayMode, get_queue_snapshot, read_queue_page};
use twilight_db::{TwilightDb, sync_from_legacy_userdata};

fn file_bytes(path: &Path) -> Vec<u8> {
    fs::read(path).expect("read synthetic legacy file")
}

fn create_synthetic_legacy_userdata(root: &Path) {
    fs::create_dir_all(root.join("network-sources")).expect("mkdir network-sources");

    // 1. Create synthetic legacy `music-library.sqlite` matching v30 schema subset
    let lib_path = root.join("music-library.sqlite");
    let lib = Connection::open(&lib_path).expect("create legacy music-library.sqlite");
    lib.execute_batch(
        "
        PRAGMA application_id = 1415007298;
        PRAGMA user_version = 30;
        CREATE TABLE meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);
        CREATE TABLE files(file_key TEXT PRIMARY KEY, file_path TEXT NOT NULL, identity TEXT, metadata_version INTEGER NOT NULL DEFAULT 0, status TEXT NOT NULL DEFAULT 'ready', last_error TEXT, seen_job TEXT, content_version INTEGER NOT NULL DEFAULT 0, audio_metadata TEXT);
        CREATE TABLE tracks(seq INTEGER PRIMARY KEY AUTOINCREMENT, id TEXT NOT NULL UNIQUE, file_key TEXT NOT NULL, version INTEGER NOT NULL DEFAULT 1, payload TEXT NOT NULL);
        CREATE TABLE cue_definitions(cue_key TEXT PRIMARY KEY, identity TEXT NOT NULL, audio_key TEXT NOT NULL, definition TEXT NOT NULL);
        CREATE TABLE library_history(id TEXT PRIMARY KEY, last_played REAL NOT NULL);

        CREATE TABLE catalog_state(key TEXT PRIMARY KEY, value TEXT NOT NULL);
        CREATE TABLE catalog_entities(id TEXT PRIMARY KEY, kind TEXT NOT NULL, title TEXT NOT NULL, artist TEXT NOT NULL, identity TEXT NOT NULL);
        CREATE TABLE catalog_sources(id TEXT PRIMARY KEY, source_key TEXT NOT NULL UNIQUE, provider TEXT NOT NULL, track_id TEXT NOT NULL, recording_id TEXT NOT NULL, release_id TEXT, album_key TEXT, payload TEXT NOT NULL, availability TEXT NOT NULL);
        CREATE TABLE catalog_versions(scope TEXT NOT NULL, id TEXT NOT NULL, entity_id TEXT NOT NULL, label TEXT NOT NULL, preferred_source TEXT, family_id TEXT, preferred_version TEXT, PRIMARY KEY(scope, id));

        CREATE TABLE personal_ratings_state(profile_id TEXT PRIMARY KEY, revision INTEGER NOT NULL);
        CREATE TABLE personal_rating_values(profile_id TEXT NOT NULL, target_key TEXT NOT NULL, kind TEXT NOT NULL, steps INTEGER, revision INTEGER NOT NULL, updated_at INTEGER NOT NULL, PRIMARY KEY(profile_id, target_key));

        CREATE TABLE personal_preferences_state(profile_id TEXT PRIMARY KEY, revision INTEGER NOT NULL);
        CREATE TABLE personal_preference_values(profile_id TEXT NOT NULL, target_key TEXT NOT NULL, kind TEXT NOT NULL, state TEXT NOT NULL, revision INTEGER NOT NULL, updated_at INTEGER NOT NULL, PRIMARY KEY(profile_id, target_key));
        CREATE TABLE personal_preference_playlists(id INTEGER PRIMARY KEY, revision INTEGER NOT NULL, saved_at TEXT NOT NULL, payload TEXT NOT NULL, legacy_revision INTEGER NOT NULL, default_id TEXT NOT NULL, migration_receipt TEXT NOT NULL);

        CREATE TABLE personal_tags_state(profile_id TEXT PRIMARY KEY, revision INTEGER NOT NULL, link_revision INTEGER NOT NULL);
        CREATE TABLE personal_tags(profile_id TEXT NOT NULL, id TEXT NOT NULL, name TEXT NOT NULL, normalized_name TEXT NOT NULL, name_revision INTEGER NOT NULL, members_revision INTEGER NOT NULL, updated_at INTEGER NOT NULL, PRIMARY KEY(profile_id, id));
        CREATE TABLE personal_tag_members(profile_id TEXT NOT NULL, tag_id TEXT NOT NULL, entity_id TEXT NOT NULL, PRIMARY KEY(profile_id, tag_id, entity_id));

        CREATE TABLE personal_focus_state(profile_id TEXT PRIMARY KEY, revision INTEGER NOT NULL);
        CREATE TABLE personal_focus_queries(profile_id TEXT NOT NULL, id TEXT NOT NULL, name TEXT NOT NULL, normalized_name TEXT NOT NULL, query TEXT NOT NULL, name_revision INTEGER NOT NULL, query_revision INTEGER NOT NULL, updated_at INTEGER NOT NULL, PRIMARY KEY(profile_id, id));

        CREATE TABLE music_genre_state(key TEXT PRIMARY KEY, value TEXT NOT NULL);
        CREATE TABLE music_genres(id TEXT PRIMARY KEY, name TEXT NOT NULL, name_en TEXT NOT NULL, parent_id TEXT, dictionary_version INTEGER NOT NULL, user_modified INTEGER NOT NULL);

        CREATE TABLE queues(id TEXT PRIMARY KEY, revision INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL, selected_entry TEXT, ordering TEXT NOT NULL DEFAULT 'original', total_count INTEGER NOT NULL DEFAULT 0, state TEXT NOT NULL DEFAULT 'ready', play_mode TEXT);
        CREATE TABLE queue_entries(queue_id TEXT NOT NULL, position INTEGER NOT NULL, entry_id TEXT NOT NULL, track_id TEXT NOT NULL, original_position INTEGER NOT NULL, PRIMARY KEY(queue_id, position));
        CREATE TABLE queue_snapshots(queue_id TEXT NOT NULL, entry_id TEXT NOT NULL, payload TEXT NOT NULL, PRIMARY KEY(queue_id, entry_id));
        ",
    )
    .expect("init legacy sqlite");

    lib.execute("INSERT INTO meta VALUES('library_revision', '10')", [])
        .unwrap();
    lib.execute(
        "INSERT INTO files(file_key, file_path, audio_metadata) VALUES
         ('fk:1', 'D:\\Music\\Jay\\晴天.flac', '{\"size\":30000000,\"mtimeMs\":1700000000000,\"contentHash\":\"sha256-aaa\",\"lufsIntegrated\":-11.2}'),
         ('fk:2', 'D:\\Music\\Queen\\Image.flac', '{\"size\":45000000,\"mtimeMs\":1700000000000,\"contentHash\":\"sha256-bbb\"}'),
         ('fk:3', 'D:\\Music\\Temp\\delete_me.mp3', '{\"size\":5000000,\"mtimeMs\":1700000000000}')",
        [],
    )
    .unwrap();
    lib.execute(
        "INSERT INTO cue_definitions VALUES('cue:1', 'id', 'fk:2', '{\"cuePath\":\"D:\\\\Music\\\\Queen\\\\Image.cue\",\"mtimeMs\":1700000001000,\"hash\":\"chash1\",\"encoding\":\"gb18030\",\"tracks\":[1,2]}')",
        [],
    )
    .unwrap();

    let p1 = serde_json::json!({
        "title": "晴天",
        "artist": "周杰伦",
        "album": "叶惠美",
        "genre": "Pop",
        "duration": 269.0,
        "sampleRate": 48000,
        "bitsPerSample": 24,
        "codec": "FLAC",
        "isLossless": true,
        "isHiRes": true,
        "filePath": r"D:\Music\Jay\晴天.flac",
        "addedAt": 1700000000100i64
    })
    .to_string();
    let p2 = serde_json::json!({
        "title": "Bohemian Rhapsody",
        "artist": "Queen",
        "album": "A Night at the Opera",
        "duration": 355.0,
        "codec": "FLAC",
        "filePath": r"D:\Music\Queen\Image.flac",
        "cueSheetKey": "cue:1",
        "cueTrackNo": 1,
        "cueStart": 0.0,
        "cueEnd": 355.0,
        "addedAt": 1700000000200i64
    })
    .to_string();
    let p3 = serde_json::json!({
        "title": "Temporary Song",
        "artist": "Old Artist",
        "album": "Old Album",
        "duration": 180.0,
        "codec": "MP3",
        "filePath": r"D:\Music\Temp\delete_me.mp3",
        "addedAt": 1700000000300i64
    })
    .to_string();
    lib.execute(
        "INSERT INTO tracks(id, file_key, version, payload) VALUES (?1, 'fk:1', 1, ?2), (?3, 'fk:2', 1, ?4), (?5, 'fk:3', 1, ?6)",
        params!["local:1", p1, "local:cue:abc123", p2, "local:delete", p3],
    )
    .unwrap();
    lib.execute(
        "INSERT INTO library_history VALUES('local:1', 1700005000000.0)",
        [],
    )
    .unwrap();

    // Catalog & Version
    lib.execute("INSERT INTO catalog_state VALUES('revision', '3')", [])
        .unwrap();
    lib.execute(
        "INSERT INTO catalog_entities VALUES('rec:1', 'recording', '晴天', '周杰伦', 'source')",
        [],
    )
    .unwrap();
    lib.execute(
        "INSERT INTO catalog_sources VALUES('src:1', '[\"local\",\"d:/Music/Jay/晴天.flac\",null,null]', 'local', 'local:1', 'rec:1', NULL, NULL, '{}', 'indexed')",
        [],
    )
    .unwrap();
    lib.execute(
        "INSERT INTO catalog_versions VALUES('tracks', 'v1', 'rec:1', '晴天', '[\"local\",\"d:/Music/Jay/晴天.flac\",null,null]', NULL, NULL)",
        [],
    )
    .unwrap();

    // Ratings & Preferences & Favorites envelope
    let tkey_1 = build_target_key("entity", "recording", "local:1");
    let tkey_2 = build_target_key("entity", "recording", "local:cue:abc123");
    lib.execute(
        "INSERT INTO personal_ratings_state VALUES('default', 2)",
        [],
    )
    .unwrap();
    lib.execute(
        "INSERT INTO personal_rating_values VALUES('default', ?1, 'recording', 8, 1, 1700000001000), (?2, ?3, 'recording', 10, 1, 1700000001000)",
        params![tkey_1, "default", tkey_2],
    )
    .unwrap();

    let playlists_payload = serde_json::json!([
        {
            "id": "fav-default",
            "name": "我喜欢的音乐",
            "isDefault": true,
            "updatedAt": 1700000005000i64,
            "tracks": [{ "id": "local:1", "source": "local", "filePath": r"D:\Music\Jay\晴天.flac" }]
        }
    ])
    .to_string();
    lib.execute(
        "INSERT INTO personal_preferences_state VALUES('default', 3)",
        [],
    )
    .unwrap();
    lib.execute(
        "INSERT INTO personal_preference_values VALUES('default', ?1, 'recording', 'favorite', 1, 1700000005000)",
        params![tkey_1],
    )
    .unwrap();
    lib.execute(
        "INSERT INTO personal_preference_playlists VALUES(1, 2, '2026-01-01', ?1, 1, 'fav-default', '{}')",
        params![playlists_payload],
    )
    .unwrap();

    // Tags, Focus, Genres
    lib.execute(
        "INSERT INTO personal_tags_state VALUES('default', 1, 1)",
        [],
    )
    .unwrap();
    lib.execute(
        "INSERT INTO personal_tags VALUES('default', 'tag:chill', 'Chill', 'chill', 1, 1, 1700000000000)",
        [],
    )
    .unwrap();
    lib.execute(
        "INSERT INTO personal_tag_members VALUES('default', 'tag:chill', 'rec:1')",
        [],
    )
    .unwrap();
    lib.execute("INSERT INTO personal_focus_state VALUES('default', 1)", [])
        .unwrap();
    lib.execute(
        "INSERT INTO personal_focus_queries VALUES('default', 'focus:hires', 'Hi-Res Lossless', 'hires lossless', '{\"lossless\":true}', 1, 1, 1700000000000)",
        [],
    )
    .unwrap();
    lib.execute("INSERT INTO music_genre_state VALUES('revision', '1')", [])
        .unwrap();
    lib.execute(
        "INSERT INTO music_genres VALUES('g:jpop', 'J-Pop', 'J-Pop', NULL, 1, 1)",
        [],
    )
    .unwrap();

    // Legacy Queue (`listLoop` -> `QueuePlayMode::Loop`)
    lib.execute(
        "INSERT INTO queues VALUES('legacy-q', 5, 1700000000000, 'e-1', 'original', 2, 'ready', 'listLoop')",
        [],
    )
    .unwrap();
    lib.execute(
        "INSERT INTO queue_entries VALUES('legacy-q', 0, 'e-1', 'local:1', 0), ('legacy-q', 1, 'e-2', 'local:cue:abc123', 1)",
        [],
    )
    .unwrap();
    drop(lib);

    // 2. Create synthetic `core-state.sqlite`
    let core_path = root.join("core-state.sqlite");
    let core = Connection::open(&core_path).expect("create legacy core-state.sqlite");
    core.execute_batch(
        "
        CREATE TABLE core_domain_revisions(domain TEXT PRIMARY KEY, revision INTEGER NOT NULL);
        CREATE TABLE core_state(domain TEXT NOT NULL, key TEXT NOT NULL, value TEXT NOT NULL, PRIMARY KEY(domain, key));
        ",
    )
    .unwrap();
    core.execute(
        "INSERT INTO core_domain_revisions VALUES('statistics-tracks', 4), ('statistics-days', 4), ('eq-preferences', 1)",
        [],
    )
    .unwrap();
    core.execute(
        "INSERT INTO core_state VALUES
         ('statistics-tracks', 'logic:晴天::周杰伦', '{\"title\":\"晴天\",\"artist\":\"周杰伦\",\"seconds\":400.0,\"plays\":4,\"skips\":0,\"completions\":4,\"firstPlayed\":1700000000000,\"lastPlayed\":1700005000000,\"sourceIds\":[]}'),
         ('statistics-days', '2026-11-17', '{\"tracks\":{\"logic:晴天::周杰伦\":{\"seconds\":400.0,\"plays\":4,\"skips\":0,\"completions\":4}}}'),
         ('statistics-days', '2026-11-16', '{\"tracks\":{\"logic:晴天::周杰伦\":{\"seconds\":120.0,\"plays\":1,\"skips\":0,\"completions\":1}}}'),
         ('eq-preferences', 'default', '{\"enabled\":true,\"preset\":\"Warm\"}')",
        [],
    )
    .unwrap();
    drop(core);

    // 3. Create synthetic JSON stores
    fs::write(
        root.join("settings.json"),
        r#"{"theme":"obsidian","replayGainMode":"track"}"#,
    )
    .unwrap();
    fs::write(
        root.join("network-sources").join("profiles.json"),
        r#"[{"id":"nas-1","kind":"webdav"}]"#,
    )
    .unwrap();
    fs::write(
        root.join("playback-bookmarks.json"),
        r#"[{"id":"bm-1","trackId":"local:1","title":"Guitar Solo","position":142.5,"note":"Chorus","updatedAt":1700000009000}]"#,
    )
    .unwrap();
    fs::write(
        root.join("lyrics-management.json"),
        r#"{"overrides":{"local:1":{"lrcPath":"D:\\Lyrics\\qingtian.lrc","offsetMs":-200,"format":"lrc","updatedAt":1700000008000}}}"#,
    )
    .unwrap();
}

#[test]
fn incremental_legacy_sync_is_readonly_lossless_and_watermark_driven() {
    let legacy_dir = TempDir::new().expect("legacy tempdir");
    create_synthetic_legacy_userdata(legacy_dir.path());

    let lib_file = legacy_dir.path().join("music-library.sqlite");
    let core_file = legacy_dir.path().join("core-state.sqlite");
    let lib_hash_before = file_bytes(&lib_file);
    let core_hash_before = file_bytes(&core_file);
    let lib_mtime_before = fs::metadata(&lib_file).unwrap().modified().unwrap();

    let gpui_dir = TempDir::new().expect("gpui tempdir");
    let db = TwilightDb::open(gpui_dir.path().join("twilight.sqlite")).expect("open gpui db");

    // Pass 1: Initial cold sync from Electron userData
    let report1 = sync_from_legacy_userdata(&db, Some(legacy_dir.path())).expect("pass 1 sync");
    assert!(report1.found);
    assert_eq!(report1.files_synced, 3);
    assert_eq!(report1.cues_synced, 1);
    assert_eq!(report1.tracks_synced, 3);
    assert_eq!(report1.tracks_removed, 0);
    assert_eq!(report1.playlists_synced, 1);
    assert_eq!(report1.ratings_synced, 2);
    assert_eq!(report1.preferences_synced, 1);
    assert_eq!(report1.queues_synced, 1);
    assert!(report1.listening_stats_synced >= 3);
    assert!(report1.json_domains_synced >= 4);

    // Verify synced rows in twilight.sqlite
    let t1 = get_track_by_id(&db, "local:1")
        .unwrap()
        .expect("local:1 synced");
    assert_eq!(t1.title, "晴天");
    assert_eq!(t1.rating_steps, Some(8));
    assert!(t1.is_favorite);
    assert_eq!(t1.last_played_at, 1_700_005_000_000);

    let cue_track = get_track_by_id(&db, "local:cue:abc123")
        .unwrap()
        .expect("cue virtual track");
    assert_eq!(cue_track.cue_track_no, Some(1));
    assert_eq!(cue_track.rating_steps, Some(10));

    let playlists = list_playlists(&db).unwrap();
    assert_eq!(playlists.len(), 1);
    assert!(playlists[0].is_favorites_backing);
    assert_eq!(get_playlist_items(&db, "fav-default").unwrap().len(), 1);

    let q_snap = get_queue_snapshot(&db, "legacy-q").unwrap();
    assert_eq!(q_snap.play_mode, Some(QueuePlayMode::Loop));
    assert_eq!(
        read_queue_page(&db, "legacy-q", 0, 10).unwrap().items.len(),
        2
    );

    let settings = get_app_kv_domain(&db, "settings")
        .unwrap()
        .expect("settings kv");
    assert!(settings.1.contains("obsidian"));

    // Verify legacy DBs were NEVER mutated (bytes & mtime preserved)
    assert_eq!(file_bytes(&lib_file), lib_hash_before);
    assert_eq!(file_bytes(&core_file), core_hash_before);
    assert_eq!(
        fs::metadata(&lib_file).unwrap().modified().unwrap(),
        lib_mtime_before
    );

    // Pass 2: Immediate repeat sync skips unchanged watermarks with zero deltas
    let report2 = sync_from_legacy_userdata(&db, Some(legacy_dir.path())).expect("pass 2 sync");
    assert_eq!(report2.tracks_synced, 0);
    assert_eq!(report2.playlists_synced, 0);
    assert_eq!(report2.ratings_synced, 0);
    assert_eq!(report2.listening_stats_synced, 0);

    // Simulate GPUI-side native activity BEFORE legacy side changes again:
    // 1. Add GPUI-only track `rust:native:1` (must never be deleted by legacy sync!)
    upsert_tracks(
        &db,
        &[TrackInput {
            id: "rust:native:1".to_string(),
            file_key: "rf:1".to_string(),
            source: "local".to_string(),
            title: "GPUI Native Exclusive".to_string(),
            artist: "Rustacean".to_string(),
            file_path: "d:/Music/rust.flac".to_string(),
            ..Default::default()
        }],
    )
    .unwrap();
    // 2. Newer GPUI LWW rating on local:1 (updated_at = now_epoch_ms() >> 1700000001000)
    let tkey_1 = build_target_key("entity", "recording", "local:1");
    set_rating(&db, &tkey_1, Some(9), "gpui").unwrap();
    // 3. Record 500s listening on 2026-11-16 locally in GPUI
    record_listening_event(
        &db,
        "logic:晴天::周杰伦",
        "晴天",
        "周杰伦",
        "2026-11-16",
        380.0, // existing 120 + 380 = 500.0
        3,
        0,
        3,
        1_800_000_000_000,
        None,
        None,
    )
    .unwrap();

    // Mutate legacy databases:
    // - Update local:1 version -> 2, delete `local:delete`, add `local:new:4`
    // - Try to overwrite rating on local:1 with OLDER timestamp -> LWW must keep GPUI's 9!
    // - Raise 2026-11-17 in legacy to 900s (MAX -> 900.0), keep 2026-11-16 at 150s (MAX -> keeps GPUI 500.0!)
    {
        let lib = Connection::open(&lib_file).unwrap();
        lib.execute(
            "UPDATE meta SET value = '11' WHERE key = 'library_revision'",
            [],
        )
        .unwrap();
        lib.execute("DELETE FROM tracks WHERE id = 'local:delete'", [])
            .unwrap();
        let p1_v2 = serde_json::json!({
            "title": "晴天 (2026 Remastered)",
            "artist": "周杰伦",
            "album": "叶惠美",
            "duration": 269.0,
            "codec": "FLAC",
            "filePath": r"D:\Music\Jay\晴天.flac"
        })
        .to_string();
        let p4 = serde_json::json!({
            "title": "New Legacy Track",
            "artist": "New Artist",
            "album": "New Album",
            "duration": 200.0,
            "codec": "WAV",
            "filePath": r"D:\Music\New\track4.wav"
        })
        .to_string();
        lib.execute(
            "UPDATE tracks SET version = 2, payload = ?1 WHERE id = 'local:1'",
            params![p1_v2],
        )
        .unwrap();
        lib.execute(
            "INSERT INTO files(file_key, file_path) VALUES('fk:4', 'D:\\Music\\New\\track4.wav')",
            [],
        )
        .unwrap();
        lib.execute(
            "INSERT INTO tracks(id, file_key, version, payload) VALUES('local:new:4', 'fk:4', 1, ?1)",
            params![p4],
        )
        .unwrap();
        lib.execute("UPDATE personal_ratings_state SET revision = 3", [])
            .unwrap();
        lib.execute(
            "UPDATE personal_rating_values SET steps = 4, revision = 99, updated_at = 1700000002000 WHERE target_key = ?1",
            params![tkey_1],
        )
        .unwrap();
    }
    {
        let core = Connection::open(&core_file).unwrap();
        core.execute(
            "UPDATE core_domain_revisions SET revision = 5 WHERE domain IN ('statistics-tracks', 'statistics-days')",
            [],
        )
        .unwrap();
        core.execute(
            "UPDATE core_state SET value = '{\"tracks\":{\"logic:晴天::周杰伦\":{\"seconds\":900.0,\"plays\":9,\"skips\":0,\"completions\":9}}}' WHERE domain = 'statistics-days' AND key = '2026-11-17'",
            [],
        )
        .unwrap();
        core.execute(
            "UPDATE core_state SET value = '{\"tracks\":{\"logic:晴天::周杰伦\":{\"seconds\":150.0,\"plays\":2,\"skips\":0,\"completions\":2}}}' WHERE domain = 'statistics-days' AND key = '2026-11-16'",
            [],
        )
        .unwrap();
    }

    let lib_hash_mutated = file_bytes(&lib_file);

    // Pass 3: Delta incremental sync
    let report3 = sync_from_legacy_userdata(&db, Some(legacy_dir.path())).expect("pass 3 delta");
    assert_eq!(report3.tracks_synced, 2); // local:1 v2 + local:new:4
    assert_eq!(report3.tracks_removed, 1); // local:delete removed cleanly

    let t1_after = get_track_by_id(&db, "local:1").unwrap().unwrap();
    assert_eq!(t1_after.title, "晴天 (2026 Remastered)");
    assert!(t1_after.is_favorite);
    assert_eq!(t1_after.rating_steps, Some(9));
    assert!(get_track_by_id(&db, "local:new:4").unwrap().is_some());
    assert!(get_track_by_id(&db, "local:delete").unwrap().is_none());
    assert!(get_track_by_id(&db, "rust:native:1").unwrap().is_some());

    // Verify LWW protected newer GPUI rating (9 beats older 1700000002000)
    assert_eq!(get_rating(&db, &tkey_1).unwrap(), Some(9));
    assert_eq!(
        get_preference(&db, &tkey_1).unwrap(),
        PreferenceState::Favorite
    );

    // Verify MAX daily stats merge
    db.read(|conn| {
        let s17: f64 = conn.query_row(
            "SELECT seconds FROM listening_daily_stats WHERE day_key = '2026-11-17' AND stat_key = 'logic:晴天::周杰伦'",
            [],
            |r| r.get(0),
        )?;
        let s16: f64 = conn.query_row(
            "SELECT seconds FROM listening_daily_stats WHERE day_key = '2026-11-16' AND stat_key = 'logic:晴天::周杰伦'",
            [],
            |r| r.get(0),
        )?;
        assert!((s17 - 900.0).abs() < 0.01);
        assert!((s16 - 500.0).abs() < 0.01);
        Ok(())
    })
    .unwrap();

    // Verify legacy DB remained strictly un-modified by Rust pass 3
    assert_eq!(file_bytes(&lib_file), lib_hash_mutated);

    // Pass 4A regression (#2): bump ONLY `personal_preference_playlists.revision` WITHOUT touching
    // `personal_preferences_state.revision` or `personal_preference_values`.
    {
        let lib = Connection::open(&lib_file).unwrap();
        let updated_playlists = serde_json::json!([
            {
                "id": "fav-default",
                "name": "我喜欢的音乐",
                "isDefault": true,
                "updatedAt": 1700000005000i64,
                "tracks": [{ "id": "local:1", "source": "local", "filePath": r"D:\Music\Jay\晴天.flac" }]
            },
            {
                "id": "pl-only-bump",
                "name": "Independent Envelope Playlist",
                "isDefault": false,
                "updatedAt": 1700000099000i64,
                "tracks": [{ "id": "local:new:4", "source": "local", "filePath": r"D:\Music\New\track4.wav" }]
            }
        ])
        .to_string();
        lib.execute(
            "UPDATE personal_preference_playlists SET revision = 10, payload = ?1 WHERE id = 1",
            params![updated_playlists],
        )
        .unwrap();
    }
    let report4a = sync_from_legacy_userdata(&db, Some(legacy_dir.path())).expect("pass 4a");
    assert_eq!(report4a.preferences_synced, 0);
    assert!(report4a.playlists_synced >= 1);
    let pl_list4 = list_playlists(&db).unwrap();
    assert!(pl_list4.iter().any(|p| p.id == "pl-only-bump"));

    // Pass 4B regressions (#3, #4):
    // - #3: `personal_preference_values` state `'ban'` overrides stale `"isFavorite": true` on track re-sync
    // - #4: `catalog_sources` row referencing missing `recording_id`/`release_id` does not trigger FK error
    {
        let lib = Connection::open(&lib_file).unwrap();
        let p4_stale_fav = serde_json::json!({
            "title": "New Legacy Track (Stale Fav Flag)",
            "artist": "New Artist",
            "album": "New Album",
            "duration": 200.0,
            "codec": "WAV",
            "isFavorite": true,
            "filePath": r"D:\Music\New\track4.wav"
        })
        .to_string();
        lib.execute(
            "UPDATE meta SET value = '12' WHERE key = 'library_revision'",
            [],
        )
        .unwrap();
        lib.execute(
            "UPDATE tracks SET version = 2, payload = ?1 WHERE id = 'local:new:4'",
            params![p4_stale_fav],
        )
        .unwrap();

        // Set local:new:4 to banned in legacy preferences (higher updated_at so LWW applies)
        let tkey_4 = build_target_key("entity", "recording", "local:new:4");
        lib.execute("UPDATE personal_preferences_state SET revision = 99", [])
            .unwrap();
        lib.execute(
            "INSERT INTO personal_preference_values VALUES('default', ?1, 'recording', 'ban', 2, 1900000000000)",
            params![tkey_4],
        )
        .unwrap();

        // Insert orphaned catalog_sources row referencing missing recording/release entities
        lib.execute(
            "UPDATE catalog_state SET value = '99' WHERE key = 'revision'",
            [],
        )
        .unwrap();
        lib.execute(
            "INSERT INTO catalog_sources VALUES('src:orphan', '[\"local\",\"orphan\",null,null]', 'local', 'local:new:4', 'missing:rec', 'missing:rel', NULL, '{}', 'indexed')",
            [],
        )
        .unwrap();
    }

    let report4 =
        sync_from_legacy_userdata(&db, Some(legacy_dir.path())).expect("pass 4b regressions");
    assert_eq!(report4.tracks_synced, 1);

    // #3 verified: `ban` preference cleared stale `"isFavorite": true` (`is_favorite == false`),
    // AND verify re-syncing `local:new:4` v3 with `"isFavorite": true` STILL clears back to false!
    assert!(
        !get_track_by_id(&db, "local:new:4")
            .unwrap()
            .unwrap()
            .is_favorite
    );
    {
        let lib = Connection::open(&lib_file).unwrap();
        let p4_v3 = serde_json::json!({
            "title": "New Legacy Track v3",
            "artist": "New Artist",
            "album": "New Album",
            "duration": 200.0,
            "codec": "WAV",
            "isFavorite": true,
            "filePath": r"D:\Music\New\track4.wav"
        })
        .to_string();
        lib.execute(
            "UPDATE meta SET value = '13' WHERE key = 'library_revision'",
            [],
        )
        .unwrap();
        lib.execute(
            "UPDATE tracks SET version = 3, payload = ?1 WHERE id = 'local:new:4'",
            params![p4_v3],
        )
        .unwrap();
    }
    sync_from_legacy_userdata(&db, Some(legacy_dir.path())).expect("pass 5 stale favorite check");
    let t4_final = get_track_by_id(&db, "local:new:4").unwrap().unwrap();
    assert_eq!(t4_final.title, "New Legacy Track v3");
    assert!(
        !t4_final.is_favorite,
        "stale isFavorite:true must stay overridden to false by personal_preference_values='ban'"
    );

    // #4 verified: orphaned catalog binding inserted cleanly with NULL recording_id/release_id
    db.read(|conn| {
        let (rec, rel): (Option<String>, Option<String>) = conn.query_row(
            "SELECT recording_id, release_id FROM catalog_track_bindings WHERE track_id = 'local:new:4'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        assert_eq!(rec, None);
        assert_eq!(rel, None);
        Ok(())
    })
    .unwrap();
}

#[test]
fn tag_migration_preserves_all_four_entity_kinds_and_repairs_old_keys_without_undoing_edits() {
    let legacy = TempDir::new().unwrap();
    create_synthetic_legacy_userdata(legacy.path());
    let source = rusqlite::Connection::open(legacy.path().join("music-library.sqlite")).unwrap();
    for kind in ["release", "artist", "work"] {
        source
            .execute(
                "INSERT INTO catalog_entities VALUES(?1,?2,'fixture','','source')",
                rusqlite::params![format!("entity-{kind}"), kind],
            )
            .unwrap();
        source
            .execute(
                "INSERT INTO personal_tag_members VALUES('default','tag:chill',?1)",
                [format!("entity-{kind}")],
            )
            .unwrap();
    }
    drop(source);
    let profile = TempDir::new().unwrap();
    let path = profile.path().join("gpui.sqlite");
    let db = TwilightDb::open(&path).unwrap();
    sync_from_legacy_userdata(&db, Some(legacy.path())).unwrap();
    let keys = |db: &TwilightDb| {
        db.read(|c|{let mut stmt=c.prepare("SELECT target_key FROM personal_tag_assignments WHERE tag_id='tag:chill' ORDER BY target_key")?;Ok(stmt.query_map([],|r|r.get::<_,String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?)}).unwrap()
    };
    let mut expected = vec![build_target_key("entity", "recording", "rec:1")];
    for kind in ["release", "artist", "work"] {
        expected.push(build_target_key("entity", kind, &format!("entity-{kind}")));
    }
    expected.sort();
    assert_eq!(keys(&db), expected);
    // Re-create the untyped importer output at the same source watermark.
    db.write(|c|{
        c.execute("UPDATE legacy_sync_watermarks SET watermark_text='' WHERE domain='legacy_tags'",[])?;
        for kind in ["release","artist","work"]{
            let id=format!("entity-{kind}");
            c.execute("UPDATE personal_tag_assignments SET target_key=?2 WHERE tag_id='tag:chill' AND target_key=?1",rusqlite::params![build_target_key("entity",kind,&id),build_target_key("entity","recording",&id)])?;
        }
        Ok(())
    }).unwrap();
    twilight_db::personal::unassign_tag(
        &db,
        "tag:chill",
        &build_target_key("entity", "recording", "entity-artist"),
    )
    .unwrap();
    db.write(|tx| {tx.execute("UPDATE personal_tags SET display_name='Edited locally', normalized_name='edited locally', updated_at=updated_at+1000 WHERE id='tag:chill'",[])?; Ok(())}).unwrap();
    drop(db);
    let db = TwilightDb::open(path).unwrap();
    sync_from_legacy_userdata(&db, Some(legacy.path())).unwrap();
    expected.retain(|s| *s != build_target_key("entity", "artist", "entity-artist"));
    assert_eq!(
        db.read(|c| Ok(c.query_row(
            "SELECT display_name FROM personal_tags WHERE id='tag:chill'",
            [],
            |r| r.get::<_, String>(0)
        )?))
        .unwrap(),
        "Edited locally"
    );
    assert_eq!(keys(&db), expected);
    assert_eq!(
        sync_from_legacy_userdata(&db, Some(legacy.path()))
            .unwrap()
            .tags_synced,
        0
    );
}

#[test]
fn tag_import_keeps_native_edits_and_handles_source_deletes_without_resurrection() {
    use twilight_db::music_tags::{self as tags, Mutation as M, Query};
    let legacy = TempDir::new().unwrap();
    create_synthetic_legacy_userdata(legacy.path());
    let source = rusqlite::Connection::open(legacy.path().join("music-library.sqlite")).unwrap();
    source
        .execute(
            "UPDATE personal_tags SET name_revision=7,members_revision=8 WHERE id='tag:chill'",
            [],
        )
        .unwrap();
    let db = TwilightDb::open_in_memory().unwrap();
    let sync = || sync_from_legacy_userdata(&db, Some(legacy.path()));
    sync().unwrap();
    let read = || {
        tags::snapshot(
            &db,
            "rec:1",
            &Query {
                list: Some(0),
                ..Default::default()
            },
            None,
        )
        .unwrap()
    };
    let t = read().assigned.items[0].clone();
    assert_eq!((t.name_revision, t.members_revision), (7, 8));
    let local = tags::apply(
        &db,
        "rec:1",
        &M::Rename {
            id: t.id.clone(),
            name: "native".into(),
            name_revision: 7,
        },
    )
    .unwrap()
    .unwrap();
    sync().unwrap();
    assert_eq!(read().assigned.items[0], local);
    source.execute_batch("DELETE FROM personal_tag_members;UPDATE personal_tags SET members_revision=9;UPDATE personal_tags_state SET revision=revision+1;").unwrap();
    sync().unwrap();
    assert_eq!(read().assigned.total, 0);
    let t = read().list.unwrap().items.remove(0);
    assert_eq!(t.name, "native");
    source
        .execute(
            "UPDATE personal_tags SET name='source',normalized_name='source',name_revision=8",
            [],
        )
        .unwrap();
    assert!(sync().is_err());
    assert_eq!(read().list.unwrap().items[0].name, "native");
    source
        .execute(
            "UPDATE personal_tags SET name='native',normalized_name='native'",
            [],
        )
        .unwrap();
    sync().unwrap();
    tags::apply(
        &db,
        "rec:1",
        &M::Delete {
            id: t.id,
            name_revision: t.name_revision,
            members_revision: t.members_revision,
        },
    )
    .unwrap();
    sync().unwrap();
    assert_eq!(read().list.unwrap().total, 0);
    source
        .execute("DELETE FROM personal_tags WHERE id='tag:chill'", [])
        .unwrap();
    sync().unwrap();
    assert_eq!(read().list.unwrap().total, 0);
}
