#![cfg(feature = "full")]

use std::fs;
use std::path::Path;

use serde_json::json;
use twilight_app::library_projection::{
    build_analytics_audit_json, parse_day_key_ymd, populate_analytics, project_ncm_toplists,
    resolve_analytics_anchor_ms,
};
use twilight_app::navigation_projection;
use twilight_core::navigation::builtin_navigation_pages;
use twilight_core::twilight_db::library::{TrackInput, upsert_tracks};
use twilight_core::twilight_db::manual_documents::{
    MissingPlaylistEntry, resolve_repair_plan,
};
use twilight_core::{ListeningEventInput, TwilightRuntime, TwilightRuntimeConfig};
use twilight_pages::local_pages::LocalPagesViewModel;

fn write_silent_wav(path: &Path, duration_ms: u32) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    let sample_rate: u32 = 44_100;
    let channels: u16 = 2;
    let bits_per_sample: u16 = 16;
    let block_align: u16 = channels * (bits_per_sample / 8);
    let byte_rate: u32 = sample_rate * u32::from(block_align);
    let frames: u32 = ((u64::from(sample_rate) * u64::from(duration_ms)) / 1000).max(1) as u32;
    let data_bytes: u32 = frames * u32::from(block_align);
    let riff_size: u32 = 36 + data_bytes;

    let mut buf = Vec::with_capacity((44 + data_bytes) as usize);
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&riff_size.to_le_bytes());
    buf.extend_from_slice(b"WAVE");
    buf.extend_from_slice(b"fmt ");
    buf.extend_from_slice(&16u32.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&channels.to_le_bytes());
    buf.extend_from_slice(&sample_rate.to_le_bytes());
    buf.extend_from_slice(&byte_rate.to_le_bytes());
    buf.extend_from_slice(&block_align.to_le_bytes());
    buf.extend_from_slice(&bits_per_sample.to_le_bytes());
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_bytes.to_le_bytes());
    buf.resize(44 + data_bytes as usize, 0u8);
    fs::write(path, buf).unwrap();
}

#[test]
fn project_ncm_toplists_sorts_featured_first_and_extracts_previews() {
    let raw = vec![
        json!({
            "id": "99999",
            "name": "电子音乐榜",
            "coverUrl": "https://example.invalid/elec.jpg",
            "updateFrequency": "每周五更新",
            "trackCount": 50,
            "tracks": [
                { "first": "Pulse", "second": "Synth Duo" }
            ]
        }),
        json!({
            "id": 3778678,
            "name": "热歌榜",
            "coverImgUrl": "https://example.invalid/hot.jpg",
            "updatedAt": 1_718_452_800_000_i64,
            "trackCount": 200,
            "previewTracks": [
                { "title": "Hot One", "artist": "Vocalist A" },
                { "title": "Hot Two", "artist": "Vocalist B" }
            ]
        }),
        json!({
            "id": "19723756",
            "name": "飙升榜",
            "cover": "https://example.invalid/soar.jpg",
            "updateFrequency": "每天更新",
            "trackCount": 100
        }),
        json!({
            "name": "Missing Id Should Skip"
        }),
    ];

    let cards = project_ncm_toplists(&raw, None);
    assert_eq!(cards.len(), 3, "entry without id must be skipped");
    assert_eq!(cards[0].id, "19723756", "飙升榜 must sort first");
    assert_eq!(cards[0].update_frequency, "每天更新");
    assert_eq!(cards[1].id, "3778678", "热歌榜 must sort ahead of non-featured charts");
    assert_eq!(cards[1].update_frequency, "6月15日更新");
    assert_eq!(cards[1].tracks_preview.len(), 2);
    assert_eq!(cards[1].tracks_preview[0], ("Hot One".into(), "Vocalist A".into()));
    assert_eq!(cards[2].id, "99999");
    assert_eq!(cards[2].tracks_preview, vec![("Pulse".into(), "Synth Duo".into())]);
}

#[test]
fn analytics_anchor_and_audit_json_use_live_sqlite_and_never_hardcode_dates() {
    // Visual date applies ONLY under isolated test profile.
    let fallback = 1_700_000_000_000_i64; // 2023-11-14T22:13:20Z
    let visual = Some("2024-06-15T12:00:00Z");
    assert_eq!(resolve_analytics_anchor_ms(false, visual, fallback), fallback);
    let anchored = resolve_analytics_anchor_ms(true, visual, fallback);
    assert_eq!(
        twilight_core::utc_day_key_from_epoch_ms(anchored),
        "2024-06-15"
    );
    assert_eq!(parse_day_key_ymd("2024-06-15"), (2024, 6, 15));

    let dir = tempfile::tempdir().unwrap();
    let rt = TwilightRuntime::new(TwilightRuntimeConfig::isolated(dir.path(), None)).unwrap();
    let wav = dir.path().join("stat_one_silent.wav");
    write_silent_wav(&wav, 200);
    upsert_tracks(
        rt.app().db(),
        &[TrackInput {
            id: "m1d-stat-1".into(),
            title: "Analytics Track One".into(),
            artist: "Metric Artist".into(),
            album: "Metric Album".into(),
            codec: "wav".into(),
            source: "local".into(),
            file_path: wav.to_string_lossy().into_owned(),
            duration: 4.0,
            ..Default::default()
        }],
    )
    .unwrap();

    // 2024-06-15T14:30:00Z -> UTC hour 14, Saturday (weekday index 5 from Monday)
    let played_at = chrono::DateTime::parse_from_rfc3339("2024-06-15T14:30:00Z")
        .unwrap()
        .timestamp_millis();
    rt.app()
        .stats()
        .record_playback_event(
            &ListeningEventInput {
                stat_key: "local:m1d-stat-1".into(),
                title: "Analytics Track One".into(),
                artist: "Metric Artist".into(),
                day_key: Some("2024-06-15".into()),
                delta_seconds: 38.0,
                delta_plays: 2,
                delta_skips: 0,
                delta_completions: 2,
                played_at_ms: Some(played_at),
                cover: None,
                cover_source: None,
            },
            "local",
            "m1d-stat-1",
            None,
        )
        .unwrap();

    let mut model = LocalPagesViewModel::default();
    populate_analytics(&rt, &mut model).unwrap();
    // Simulate deterministic visual anchor on model as T3-10 / F17-T1-02 do.
    model.analytics_v2.utc_year = 2024;
    model.analytics_v2.utc_month = 6;
    model.analytics_v2.utc_day = 15;
    model.analytics_v2.today_key = "2024-06-15".into();

    let audit = build_analytics_audit_json(&model.analytics_v2, &model.analytics);
    assert_eq!(audit["displayYear"], "2024");
    assert_eq!(audit["displayDate"], "06 / 15");
    assert_ne!(audit["displayYear"], "2026");
    assert_ne!(audit["displayDate"], "11 / 19");
    assert_eq!(audit["totalPlays"], 2);
    assert!((audit["totalSeconds"].as_f64().unwrap() - 38.0).abs() < 1e-6);
    assert_eq!(audit["rankedTracksCount"], 1);
    assert_eq!(audit["rankedArtistsCount"], 1);
    assert!(audit["footprint"].is_object());
    assert_eq!(audit["footprint"]["todayKey"], "2024-06-15");
    assert_eq!(audit["rhythm"]["hourly"].as_array().unwrap().len(), 24);
    assert!(
        audit["rhythm"]["hourly"][14].as_f64().unwrap() >= 38.0,
        "UTC hour 14 bucket must accumulate recorded seconds"
    );
    assert_eq!(audit["rhythm"]["weekday"].as_array().unwrap().len(), 7);
}

#[test]
fn navigation_projection_preserves_16_builtins_and_groups_curation_routes() {
    assert_eq!(
        builtin_navigation_pages().len(),
        16,
        "core_suite.rs invariant: builtin_navigation_pages().len() must stay 16"
    );
    for id in ["personal-ratings", "personal-preferences", "music-versions"] {
        assert_eq!(
            navigation_projection::group(id),
            Some(("local-library", "音乐库")),
            "curation route {id} must resolve to local-library sidebar group"
        );
        assert!(!navigation_projection::icon(id).is_empty());
    }
}

#[test]
fn playlist_repair_allows_in_place_restoration_for_missing_imported_entries() {
    let dir = tempfile::tempdir().unwrap();
    let scratch_rt =
        TwilightRuntime::new(TwilightRuntimeConfig::isolated(dir.path(), None)).unwrap();
    let restored_path = dir.path().join("restored_song.wav");
    write_silent_wav(&restored_path, 200);
    let restored_str = restored_path.to_string_lossy().into_owned();

    upsert_tracks(
        scratch_rt.app().db(),
        &[TrackInput {
            id: "scratch-trk-1".into(),
            title: "Restored Song".into(),
            artist: "Echo".into(),
            album: "Archive".into(),
            source: "local".into(),
            file_path: restored_str.clone(),
            duration: 2.0,
            ..Default::default()
        }],
    )
    .unwrap();

    // Case 1: Imported missing entry (`is_imported: true`, `track_id: ""`) restored in-place -> MATCHED!
    let imported_missing = vec![MissingPlaylistEntry {
        entry_id: "entry-imp-1".into(),
        track_id: String::new(),
        portable_path: restored_str.clone(),
        file_name: "restored_song.wav".into(),
        title: "Restored Song".into(),
        artist: "Echo".into(),
        duration_sec: 2.0,
        is_imported: true,
    }];
    let imp_plan = resolve_repair_plan(
        scratch_rt.app().db(),
        "pl-imp-1",
        "Imported Mix",
        "imported",
        1,
        &dir.path().to_string_lossy(),
        &imported_missing,
    )
    .unwrap();
    assert_eq!(
        imp_plan.relocations.len(),
        1,
        "imported entry with empty track_id must allow in-place restoration"
    );

    // Case 1b: Real imported missing entry created by `playlist_migration` (`track_id == entry_id`)
    // restored in-place -> MATCHED!
    let imported_real_missing = vec![MissingPlaylistEntry {
        entry_id: "ie-real-1".into(),
        track_id: "ie-real-1".into(),
        portable_path: restored_str.clone(),
        file_name: "restored_song.wav".into(),
        title: "Restored Song".into(),
        artist: "Echo".into(),
        duration_sec: 2.0,
        is_imported: true,
    }];
    let imp_real_plan = resolve_repair_plan(
        scratch_rt.app().db(),
        "pl-imp-real",
        "Real Imported Mix",
        "imported",
        1,
        &dir.path().to_string_lossy(),
        &imported_real_missing,
    )
    .unwrap();
    assert_eq!(
        imp_real_plan.relocations.len(),
        1,
        "real imported entry with track_id == entry_id must allow in-place restoration"
    );

    // Case 2: Manual entry with existing path -> self-relocation guard still blocks same-path no-op!
    let manual_same_path = vec![MissingPlaylistEntry {
        entry_id: "entry-man-1".into(),
        track_id: "old-trk-1".into(),
        portable_path: restored_str,
        file_name: "restored_song.wav".into(),
        title: "Restored Song".into(),
        artist: "Echo".into(),
        duration_sec: 2.0,
        is_imported: false,
    }];
    let man_plan = resolve_repair_plan(
        scratch_rt.app().db(),
        "pl-man-1",
        "Manual Mix",
        "manual",
        1,
        &dir.path().to_string_lossy(),
        &manual_same_path,
    )
    .unwrap();
    assert!(
        man_plan.relocations.is_empty(),
        "manual entry must preserve self-relocation guard"
    );
}

#[test]
fn non_primary_credits_preserved_without_external_duplication_or_ord_corruption() {
    use twilight_app::app_controller::{
        restore_local_non_primary_credits, snapshot_local_non_primary_credits,
    };
    use twilight_core::exploration::ExplorationService;
    use twilight_core::twilight_db::library::{TrackInput, TrackPatch, patch_track, upsert_tracks};

    let dir = tempfile::tempdir().unwrap();
    let rt = TwilightRuntime::new(TwilightRuntimeConfig::isolated(dir.path(), None)).unwrap();
    let db = rt.app().db();

    upsert_tracks(
        db,
        &[TrackInput {
            id: "trk-credit-1".into(),
            file_key: "file-credit-1".into(),
            source: "local".into(),
            title: "Original Title".into(),
            artist: "Alpha / Beta".into(),
            album: "Glass Horizon".into(),
            composer: "Synthesized Composer".into(),
            duration: 2.0,
            ..Default::default()
        }],
    )
    .unwrap();

    // Seed an external MusicBrainz credit in `music_exploration_sets` + `music_exploration_relations`
    // (must NEVER be cloned into local `track_artist_credits` on save!).
    db.write(|tx| {
        tx.execute(
            "INSERT OR REPLACE INTO music_exploration_sets(id, owner_id, provider, set_key, revision, truncated, origin)
             VALUES ('set-mb-1', 'recording:trk-credit-1', 'musicbrainz', 'credits', 1, 0, 'test')",
            [],
        )?;
        tx.execute(
            "INSERT OR REPLACE INTO music_exploration_relations(id, set_id, from_id, to_id, kind, position, payload)
             VALUES ('rel-mb-1', 'set-mb-1', 'artist:external producer', 'recording:trk-credit-1', 'credit', 0,
                     '{\"role\":\"producer\",\"personName\":\"External Producer\",\"provider\":\"musicbrainz\"}')",
            [],
        )?;
        Ok(())
    })
    .unwrap();

    let exp = ExplorationService::new(db.clone());
    // Local composer with attributes + custom raw_role credit without attributes.
    exp.save_track_credit(
        "trk-credit-1",
        "composer",
        "Joe Hisaishi",
        &["Piano".to_string(), "Lead".to_string()],
    )
    .unwrap();
    exp.save_track_credit("trk-credit-1", "String Arranger", "Neko Saito", &[])
        .unwrap();

    // Repeated tag saves (including reducing primary artist count "Alpha / Beta" -> "Alpha"
    // to exercise `ord` shifting & stale `extra_tags_json` cleanup).
    for (round, next_artist) in [(1, "Alpha"), (2, "Alpha"), (3, "Alpha")] {
        let preserved = snapshot_local_non_primary_credits(db, "trk-credit-1");
        assert_eq!(
            preserved.len(),
            2,
            "round {round}: snapshot must include ONLY the 2 local non-primary credits (never primary, external, or synthesized composer): {preserved:?}"
        );

        patch_track(
            db,
            "trk-credit-1",
            &TrackPatch {
                title: Some(format!("Updated Title {round}")),
                artist: Some(next_artist.into()),
                ..Default::default()
            },
        )
        .unwrap();

        restore_local_non_primary_credits(db, "trk-credit-1", &preserved);

        // Verify exact local DB row count (1 primary + 2 local non-primary = 3 rows, ZERO growth!)
        let local_rows: Vec<(String, String)> = db
            .read(|conn| {
                let mut stmt = conn.prepare(
                    "SELECT role, artist_name FROM track_artist_credits WHERE track_id = ?1 ORDER BY ord ASC",
                )?;
                let rows = stmt
                    .query_map(["trk-credit-1"], |r| Ok((r.get(0)?, r.get(1)?)))?
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(rows)
            })
            .unwrap();
        assert_eq!(
            local_rows.len(),
            3,
            "round {round}: local track_artist_credits must stay strictly 3 rows (no duplication): {local_rows:?}"
        );

        let after = exp.list_track_credits("trk-credit-1").unwrap();
        let ext_matches: Vec<_> = after
            .iter()
            .filter(|c| c.person_name == "External Producer")
            .collect();
        assert_eq!(
            ext_matches.len(),
            1,
            "round {round}: external MusicBrainz credit must appear once and NEVER be cloned into local credits: {ext_matches:?}"
        );
        assert_eq!(ext_matches[0].provider, "musicbrainz");

        let hisaishi = after
            .iter()
            .find(|c| c.person_name == "Joe Hisaishi" && c.provider == "local")
            .expect("Joe Hisaishi must survive");
        assert_eq!(hisaishi.role, "composer");
        assert_eq!(hisaishi.attributes, vec!["Piano", "Lead"]);

        let saito = after
            .iter()
            .find(|c| c.person_name == "Neko Saito" && c.provider == "local")
            .expect("Neko Saito must survive");
        assert_eq!(
            saito.raw_role, "String Arranger",
            "custom raw_role must be preserved across save"
        );
        assert!(
            saito.attributes.is_empty(),
            "Neko Saito must NOT inherit stale attributes after ord shift: {:?}",
            saito.attributes
        );
    }
}
