use rusqlite::params;
use serde_json::{Value, json};
use twilight_db::inbox_store::{
    IdentityInboxQuery, IdentityInboxSample, InboxDecisionUpsert, InboxStatus,
    clear_ignored_decisions, query_identity_inbox, write_decisions,
};
use twilight_db::library::{
    PhysicalFileInput, TrackInput, TrackLoudnessUpdate, add_library_exclusion,
    clear_loudness_measurements, get_browse_revision, get_track_by_id, list_duplicate_candidates,
    list_tracks_for_batch_tags, list_tracks_for_loudness, query_library_health_rows,
    remove_missing_tracks, update_physical_file_hashes, update_track_loudness,
    upsert_physical_files, upsert_tracks,
};
use twilight_db::manual_documents::{
    ExportTrackRow, MissingPlaylistEntry, RepairMatchReason, collect_missing_entries,
    commit_repair_plan, export_page, export_playlist_rows, list_playlists_with_missing_entries,
    resolve_repair_plan,
};
use twilight_db::metadata_work::{count_active_enrichment_jobs, list_cancellable_demands};
use twilight_db::personal::{PlaylistItemInput, get_playlist_items, upsert_playlist};
use twilight_db::playlist_shelf::{aggregate_source_summary, create_aggregate};
use twilight_db::playlist_view;
use twilight_db::{DbError, TwilightDb};

fn make_track(id: &str, file_key: &str, path: &str, title: &str, artist: &str, album: &str, dur: f64) -> TrackInput {
    TrackInput {
        id: id.into(),
        file_key: file_key.into(),
        source: "local".into(),
        title: title.into(),
        artist: artist.into(),
        album: album.into(),
        album_artist: artist.into(),
        genre: "Electronic".into(),
        year: Some(2024),
        track_number: Some(1),
        disc_number: Some(1),
        duration: dur,
        sample_rate: Some(48_000),
        bitrate: Some(1024),
        codec: "FLAC".into(),
        is_lossless: true,
        file_path: path.into(),
        cover_ref: Some("cover://ok".into()),
        ..Default::default()
    }
}

fn make_pf(file_key: &str, abs_path: &str, size: i64, mtime_ms: i64) -> PhysicalFileInput {
    PhysicalFileInput {
        file_key: file_key.into(),
        abs_path: abs_path.into(),
        size,
        mtime_ms,
        ..Default::default()
    }
}

#[test]
fn identity_inbox_filtering_pagination_and_total() {
    let db = TwilightDb::open_in_memory().unwrap();
    upsert_tracks(
        &db,
        &[
            make_track("t1", "fk1", "D:/music/a.flac", "Song A", "Artist A", "Album A", 200.0),
            make_track("t2", "fk2", "D:/music/b.flac", "Song B", "Artist B", "Album B", 210.0),
        ],
    )
    .unwrap();

    db.write(|tx| {
        tx.execute_batch(
            "INSERT INTO catalog_entities(id, kind, title, artist, identity) VALUES
                ('ent-artist-1', 'artist', 'Artist A', '', 'source'),
                ('ent-rel-1', 'release', 'Album A', 'Artist A', 'source'),
                ('ent-rec-1', 'recording', 'Song B', 'Artist B', 'source'),
                ('ent-inactive', 'artist', 'Ghost Artist', '', 'source');

             INSERT INTO catalog_sources(id, source_key, provider, track_id, recording_id, release_id, album_key, payload, availability) VALUES
                ('src-1', 'sk-1', 'local', 't1', 'ent-rec-a', 'ent-rel-1', 'ak-1', '{\"title\":\"Song A\",\"album\":\"Album A\"}', 'indexed'),
                ('src-2', 'sk-2', 'local', 't2', 'ent-rec-1', 'ent-rel-b', 'ak-2', '{\"title\":\"Song B\",\"album\":\"Album B\"}', 'indexed'),
                ('src-missing', 'sk-3', 'local', 't-gone', 'ent-rec-gone', NULL, NULL, '{\"title\":\"Gone\",\"album\":\"\"}', 'missing');

             INSERT INTO catalog_source_artists(source_id, artist_id) VALUES
                ('src-1', 'ent-artist-1'),
                ('src-missing', 'ent-inactive');

             INSERT INTO catalog_memberships(owner, source_id) VALUES
                ('lib', 'src-1'),
                ('lib', 'src-2'),
                ('lib', 'src-missing');

             INSERT INTO metadata_identity_links(id, entity_id, kind, revision, target_id, state) VALUES
                ('lnk-1', 'ent-rel-1', 'release', 1, 'tgt-rel-1', 'confirmed'),
                ('lnk-2', 'ent-rec-1', 'recording', 1, NULL, 'unresolved');

             INSERT INTO metadata_identity_candidates(id, entity_id, kind, candidate_key, state, revision, payload) VALUES
                ('c1', 'ent-artist-1', 'artist', 'k1', 'candidate', 1, '{}'),
                ('c2', 'ent-artist-1', 'artist', 'k2', 'candidate', 1, '{}'),
                ('c3', 'ent-artist-1', 'artist', 'k3', 'rejected', 1, '{}'),
                ('c4', 'ent-rel-1', 'release', 'k4', 'candidate', 1, '{}'),
                ('c5', 'ent-rec-1', 'recording', 'k5', 'candidate', 1, '{}'),
                ('c6', 'ent-inactive', 'artist', 'k6', 'candidate', 1, '{}');",
        )?;
        Ok(())
    })
    .unwrap();

    // Default query: candidate state, all active entities, ordered by candidate_count DESC, entity_id ASC.
    let page = query_identity_inbox(&db, &IdentityInboxQuery::default()).unwrap();
    assert_eq!(page.total, 3);
    assert_eq!(page.offset, 0);
    assert_eq!(page.items.len(), 3);
    assert_eq!(page.items[0].entity_id, "ent-artist-1");
    assert_eq!(page.items[0].candidate_count, 2);
    assert_eq!(page.items[0].link_state, None);
    assert_eq!(
        page.items[0].sample,
        Some(IdentityInboxSample {
            provider: "local".into(),
            title: "Song A".into(),
            album: "Album A".into(),
        })
    );
    // Ties (count = 1) break by entity_id ASC: ent-rec-1 < ent-rel-1.
    assert_eq!(page.items[1].entity_id, "ent-rec-1");
    assert_eq!(page.items[1].link_state.as_deref(), Some("unresolved"));
    assert_eq!(page.items[2].entity_id, "ent-rel-1");
    assert_eq!(page.items[2].link_state.as_deref(), Some("confirmed"));

    // unresolved_only excludes confirmed link (ent-rel-1).
    let unresolved = query_identity_inbox(
        &db,
        &IdentityInboxQuery {
            unresolved_only: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(unresolved.total, 2);
    assert_eq!(
        unresolved
            .items
            .iter()
            .map(|i| i.entity_id.as_str())
            .collect::<Vec<_>>(),
        vec!["ent-artist-1", "ent-rec-1"]
    );

    // kind filter.
    let releases = query_identity_inbox(
        &db,
        &IdentityInboxQuery {
            kind: Some("release".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(releases.total, 1);
    assert_eq!(releases.items[0].entity_id, "ent-rel-1");

    // state = "all" includes rejected candidate on ent-artist-1 (total 3 candidates for it).
    let all_states = query_identity_inbox(
        &db,
        &IdentityInboxQuery {
            kind: Some("artist".into()),
            state: Some("all".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(all_states.total, 1);
    assert_eq!(all_states.items[0].candidate_count, 3);

    // state = "rejected" matches only ent-artist-1.
    let rejected = query_identity_inbox(
        &db,
        &IdentityInboxQuery {
            state: Some("rejected".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(rejected.total, 1);
    assert_eq!(rejected.items[0].entity_id, "ent-artist-1");
    assert_eq!(rejected.items[0].candidate_count, 1);

    // Pagination preserves accurate total before LIMIT/OFFSET and clamps limit=0 -> 1.
    let p0 = query_identity_inbox(
        &db,
        &IdentityInboxQuery {
            offset: 0,
            limit: 0,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(p0.total, 3);
    assert_eq!(p0.items.len(), 1);
    assert_eq!(p0.items[0].entity_id, "ent-artist-1");

    let p1 = query_identity_inbox(
        &db,
        &IdentityInboxQuery {
            offset: 1,
            limit: 1,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(p1.total, 3);
    assert_eq!(p1.offset, 1);
    assert_eq!(p1.items.len(), 1);
    assert_eq!(p1.items[0].entity_id, "ent-rec-1");
}

#[test]
fn metadata_work_cancellable_demands_and_active_job_counts() {
    let db = TwilightDb::open_in_memory().unwrap();
    db.write(|tx| {
        tx.execute_batch(
            "INSERT INTO metadata_jobs(id, task_key, entity_id, state, next_attempt, input, payload) VALUES
                ('j1', 'k1', 'e1', 'queued', 0, '', '{}'),
                ('j2', 'k2', 'e2', 'running', 0, '', '{}'),
                ('j3', 'k3', 'e3', 'retry_wait', 0, '', '{}'),
                ('j4', 'k4', 'e4', 'retrying', 0, '', '{}'),
                ('j5', 'k5', 'e5', 'waiting_rate_limit', 0, '', '{}'),
                ('j6', 'k6', 'e6', 'completed', 0, '', '{}'),
                ('j7', 'k7', 'e7', 'failed', 0, '', '{}'),
                ('j8', 'k8', 'e8', 'cancelled', 0, '', '{}'),
                ('j9', 'k9', 'e9', 'needs_review', 0, '', '{}');

             INSERT INTO metadata_demands(job_id, batch_id) VALUES
                ('j1', 'd-b'),
                ('j1', 'd-a'),
                ('j2', 'd-run'),
                ('j3', 'd-retry-wait'),
                ('j4', 'd-retrying'),
                ('j5', 'd-rate'),
                ('j6', 'd-done'),
                ('j7', 'd-failed'),
                ('j8', 'd-cancelled');",
        )?;
        Ok(())
    })
    .unwrap();

    assert_eq!(count_active_enrichment_jobs(&db).unwrap(), 5);
    let demands = list_cancellable_demands(&db).unwrap();
    assert_eq!(
        demands,
        vec![
            ("j1".to_string(), "d-a".to_string()),
            ("j1".to_string(), "d-b".to_string()),
            ("j2".to_string(), "d-run".to_string()),
            ("j3".to_string(), "d-retry-wait".to_string()),
            ("j4".to_string(), "d-retrying".to_string()),
            ("j5".to_string(), "d-rate".to_string()),
        ]
    );
}

#[test]
fn loudness_persistence_nan_inf_rejection_and_clear() {
    let db = TwilightDb::open_in_memory().unwrap();
    upsert_physical_files(
        &db,
        &[
            make_pf("fk-1", "D:/music/loud1.wav", 1024, 1000),
            make_pf("fk-2", "D:/music/loud2.wav", 2048, 2000),
        ],
    )
    .unwrap();
    let mut cue_t = make_track("t1", "fk-1", "D:/music/loud1.wav", "Track 1", "A", "Alb", 120.0);
    cue_t.cue_start_sec = Some(10.0);
    cue_t.cue_end_sec = Some(130.0);
    let t2 = make_track("t2", "fk-2", "D:/music/loud2.wav", "Track 2", "A", "Alb", 180.0);
    let mut online = make_track("t-ncm", "", "", "Online", "A", "Alb", 200.0);
    online.source = "ncm".into();
    upsert_tracks(&db, &[cue_t, t2, online]).unwrap();

    let all_rows = list_tracks_for_loudness(&db, None).unwrap();
    assert_eq!(all_rows.len(), 2);
    assert_eq!(all_rows[0].track_id, "t1");
    assert_eq!(all_rows[0].cue_start_sec, Some(10.0));
    assert_eq!(all_rows[0].cue_end_sec, Some(130.0));
    assert_eq!(all_rows[0].size, 1024);

    let filtered = list_tracks_for_loudness(&db, Some(&["t2".to_string()])).unwrap();
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].track_id, "t2");

    // Reject NaN, +Inf, -Inf atomically without writing valid earlier items.
    let rev_before = get_browse_revision(&db, "library").unwrap();
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let err = update_track_loudness(
            &db,
            &[
                TrackLoudnessUpdate {
                    file_key: "fk-1".into(),
                    track_id: "t1".into(),
                    lufs_integrated: Some(-14.2),
                    ..Default::default()
                },
                TrackLoudnessUpdate {
                    file_key: "fk-2".into(),
                    track_id: "t2".into(),
                    lufs_integrated: Some(bad),
                    ..Default::default()
                },
            ],
        );
        assert!(matches!(err, Err(DbError::InvalidArgument(_))));
    }
    assert_eq!(get_browse_revision(&db, "library").unwrap(), rev_before);
    assert_eq!(
        list_tracks_for_loudness(&db, Some(&["t1".into()])).unwrap()[0].lufs_integrated,
        None
    );

    // Valid finite update persists to both physical_files and track_ext and bumps library revision.
    let updated = update_track_loudness(
        &db,
        &[
            TrackLoudnessUpdate {
                file_key: "fk-1".into(),
                track_id: "t1".into(),
                replaygain_track_db: Some(-3.8),
                replaygain_album_db: Some(-4.1),
                lufs_integrated: Some(-14.2),
                true_peak_db: Some(-0.5),
                dynamic_range: Some(9.4),
                replaygain_json: Some(json!({"trackGainDb": -3.8}).to_string()),
            },
            TrackLoudnessUpdate {
                file_key: "".into(), // test automatic file_key lookup via track_id
                track_id: "t2".into(),
                replaygain_track_db: Some(-2.0),
                lufs_integrated: Some(-16.0),
                true_peak_db: Some(-1.0),
                replaygain_json: Some(json!({"trackGainDb": -2.0}).to_string()),
                ..Default::default()
            },
        ],
    )
    .unwrap();
    assert_eq!(updated, 2);
    let rev_after = get_browse_revision(&db, "library").unwrap();
    assert!(rev_after > rev_before);

    let after_rows = list_tracks_for_loudness(&db, None).unwrap();
    assert_eq!(after_rows[0].lufs_integrated, Some(-14.2));
    assert_eq!(after_rows[0].replaygain_track_db, Some(-3.8));
    assert_eq!(after_rows[0].replaygain_album_db, Some(-4.1));
    assert_eq!(after_rows[0].true_peak_db, Some(-0.5));
    assert_eq!(after_rows[0].dynamic_range, Some(9.4));
    assert_eq!(after_rows[1].lufs_integrated, Some(-16.0));

    let rg_json: Option<String> = db
        .read(|c| {
            c.query_row(
                "SELECT replaygain_json FROM track_ext WHERE track_id = 't1'",
                [],
                |r| r.get(0),
            )
            .map_err(Into::into)
        })
        .unwrap();
    let rg_val: Value = serde_json::from_str(rg_json.as_deref().unwrap()).unwrap();
    assert_eq!(rg_val["trackGainDb"], -3.8);
    assert_eq!(rg_val["trackLufs"], -14.2);

    // CUE sub-track MUST NOT pollute shared physical_files loudness columns!
    let pf1_lufs: Option<f64> = db
        .read(|c| {
            c.query_row(
                "SELECT lufs_integrated FROM physical_files WHERE file_key = 'fk-1'",
                [],
                |r| r.get(0),
            )
            .map_err(Into::into)
        })
        .unwrap();
    assert_eq!(pf1_lufs, None);

    // Non-CUE track t2 DOES persist into physical_files.
    let pf2_lufs: Option<f64> = db
        .read(|c| {
            c.query_row(
                "SELECT lufs_integrated FROM physical_files WHERE file_key = 'fk-2'",
                [],
                |r| r.get(0),
            )
            .map_err(Into::into)
        })
        .unwrap();
    assert_eq!(pf2_lufs, Some(-16.0));

    // Add a second CUE sub-track sharing fk-1 and verify zero cache collision between sub-tracks!
    let mut cue_t2 = make_track("t1-b", "fk-1", "D:/music/loud1.wav", "Track 1B", "A", "Alb", 110.0);
    cue_t2.cue_track_no = Some(2);
    cue_t2.cue_start_sec = Some(130.0);
    cue_t2.cue_end_sec = Some(240.0);
    upsert_tracks(&db, &[cue_t2]).unwrap();

    // Unmeasured sibling CUE sub-track MUST read None (not t1's or physical_files's loudness).
    let sibling_before = list_tracks_for_loudness(&db, Some(&["t1-b".into()])).unwrap();
    assert_eq!(sibling_before[0].lufs_integrated, None);

    update_track_loudness(
        &db,
        &[TrackLoudnessUpdate {
            file_key: "fk-1".into(),
            track_id: "t1-b".into(),
            replaygain_track_db: Some(-8.5),
            replaygain_album_db: Some(-4.1),
            lufs_integrated: Some(-9.5),
            true_peak_db: Some(-0.2),
            dynamic_range: Some(6.0),
            replaygain_json: Some(
                json!({
                    "trackGainDb": -8.5,
                    "albumGainDb": -4.1,
                    "trackLufs": -9.5,
                    "truePeakDb": -0.2,
                    "dynamicRange": 6.0,
                })
                .to_string(),
            ),
        }],
    )
    .unwrap();
    let both_cues = list_tracks_for_loudness(&db, Some(&["t1".into(), "t1-b".into()])).unwrap();
    assert_eq!(
        both_cues.iter().find(|r| r.track_id == "t1").unwrap().lufs_integrated,
        Some(-14.2)
    );
    assert_eq!(
        both_cues.iter().find(|r| r.track_id == "t1-b").unwrap().lufs_integrated,
        Some(-9.5)
    );

    // Partial clear removes only t1 while preserving sibling CUE sub-track t1-b AND t2.
    let cleared_one = clear_loudness_measurements(&db, Some(&["t1".into()])).unwrap();
    assert_eq!(cleared_one, 1);
    let after_partial = list_tracks_for_loudness(&db, None).unwrap();
    assert_eq!(
        after_partial.iter().find(|r| r.track_id == "t1").unwrap().lufs_integrated,
        None
    );
    assert_eq!(
        after_partial.iter().find(|r| r.track_id == "t1-b").unwrap().lufs_integrated,
        Some(-9.5)
    );
    assert_eq!(
        after_partial.iter().find(|r| r.track_id == "t2").unwrap().lufs_integrated,
        Some(-16.0)
    );

    // Full clear removes remaining t1-b and t2.
    let cleared_all = clear_loudness_measurements(&db, None).unwrap();
    assert!(cleared_all >= 1);
    let after_full = list_tracks_for_loudness(&db, None).unwrap();
    assert!(after_full.iter().all(|r| r.lufs_integrated.is_none()));
}

#[test]
fn duplicates_cue_subtracks_hashes_health_batch_tags_and_remove_missing() {
    let db = TwilightDb::open_in_memory().unwrap();
    let mut pf_missing = make_pf("fk-miss", "D:/music/missing.wav", 512, 500);
    pf_missing.missing_since = Some(123456);
    upsert_physical_files(
        &db,
        &[
            make_pf("fk-disc", "D:/music/disc.wav", 50_000_000, 1000),
            make_pf("fk-dup-a", "D:/music/dup-a.wav", 4096, 1001),
            make_pf("fk-dup-b", "D:/music/dup-b.wav", 4096, 1002),
            pf_missing,
        ],
    )
    .unwrap();

    let mut cue1 = make_track("cue-1", "fk-disc", "D:/music/disc.wav", "Part 1", "Band", "Live", 180.0);
    cue1.cue_track_no = Some(1);
    cue1.cue_start_sec = Some(0.0);
    cue1.cue_end_sec = Some(180.0);
    let mut cue2 = make_track("cue-2", "fk-disc", "D:/music/disc.wav", "Part 2", "Band", "Live", 200.0);
    cue2.cue_track_no = Some(2);
    cue2.cue_start_sec = Some(180.0);
    cue2.cue_end_sec = Some(380.0);

    let dup_a = make_track("dup-a", "fk-dup-a", "D:/music/dup-a.wav", "Same", "X", "Y", 150.0);
    let dup_b = make_track("dup-b", "fk-dup-b", "D:/music/dup-b.wav", "Same", "X", "Y", 150.0);
    let mut missing_t = make_track("miss-1", "fk-miss", "D:/music/missing.wav", "", "", "", 90.0);
    missing_t.genre = "".into();
    missing_t.cover_ref = None;

    upsert_tracks(&db, &[cue1, cue2, dup_a, dup_b, missing_t]).unwrap();
    add_library_exclusion(&db, "D:/music/excluded.wav", "user").unwrap();

    // Verify CUE sub-tracks preserve distinct sub_track & cue_start_sec / cue_end_sec.
    let cands = list_duplicate_candidates(&db).unwrap();
    assert_eq!(cands.len(), 5);
    let c1 = cands.iter().find(|c| c.id == "cue-1").unwrap();
    let c2 = cands.iter().find(|c| c.id == "cue-2").unwrap();
    assert_eq!(c1.file_key, c2.file_key);
    assert_eq!(c1.sub_track, Some(1));
    assert_eq!(c2.sub_track, Some(2));
    assert_eq!(c1.cue_start_sec, Some(0.0));
    assert_eq!(c2.cue_start_sec, Some(180.0));

    // Persist content hashes and verify idempotency.
    let h = "a".repeat(64);
    let updated = update_physical_file_hashes(
        &db,
        &[("fk-dup-a".into(), h.clone()), ("fk-dup-b".into(), h.clone())],
    )
    .unwrap();
    assert_eq!(updated, 2);
    assert_eq!(
        update_physical_file_hashes(&db, &[("fk-dup-a".into(), h.clone())]).unwrap(),
        0
    );
    let cands_after = list_duplicate_candidates(&db).unwrap();
    assert_eq!(
        cands_after
            .iter()
            .find(|c| c.id == "dup-a")
            .unwrap()
            .content_hash
            .as_deref(),
        Some(h.as_str())
    );

    // Seed catalog entities for health check:
    // - healthy-artist: confirmed + intro override + artwork override (should NOT appear in gaps)
    // - gap-artist: unresolved (should appear)
    // - gap-album: confirmed but missing intro/image (should appear)
    db.write(|tx| {
        tx.execute_batch(
            "INSERT INTO catalog_entities(id, kind, title, artist, identity) VALUES
                ('healthy-artist', 'artist', 'Band', '', 'source'),
                ('gap-artist', 'artist', 'X', '', 'source'),
                ('gap-album', 'album_project', 'Y', 'X', 'source');
             INSERT INTO catalog_sources(id, source_key, provider, track_id, recording_id, release_id, album_key, payload, availability) VALUES
                ('cs-1', 'csk-1', 'local', 'cue-1', 'rec-1', 'rel-1', 'ak-1', '{}', 'indexed'),
                ('cs-2', 'csk-2', 'local', 'dup-a', 'rec-2', 'rel-2', 'ak-2', '{}', 'indexed');
             INSERT INTO catalog_source_artists(source_id, artist_id) VALUES
                ('cs-1', 'healthy-artist'),
                ('cs-2', 'gap-artist');
             INSERT INTO catalog_release_projects(release_id, project_id) VALUES
                ('rel-2', 'gap-album');
             INSERT INTO catalog_memberships(owner, source_id) VALUES
                ('lib', 'cs-1'),
                ('lib', 'cs-2');
             INSERT INTO metadata_identity_links(id, entity_id, kind, revision, target_id, state) VALUES
                ('l-h', 'healthy-artist', 'artist', 1, 'tgt-h', 'confirmed'),
                ('l-a', 'gap-album', 'album_project', 1, 'tgt-a', 'confirmed');
             INSERT INTO metadata_overrides(entity_id, payload) VALUES
                ('healthy-artist', '{\"mode\":\"value\",\"value\":\"Bio text\"}');
             INSERT INTO metadata_artwork_overrides(entity_id, payload) VALUES
                ('healthy-artist', '{\"mode\":\"value\",\"dataUrl\":\"data:image/png;base64,AA==\"}');
             INSERT INTO metadata_identity_candidates(id, entity_id, kind, candidate_key, state, revision, payload) VALUES
                ('cand-h1', 'gap-artist', 'artist', 'ck1', 'candidate', 1, '{}');
             INSERT INTO metadata_jobs(id, task_key, entity_id, state, next_attempt, input, payload) VALUES
                ('job-h1', 'jk1', 'gap-artist', 'queued', 0, '', '{}');",
        )?;
        Ok(())
    })
    .unwrap();

    let health = query_library_health_rows(&db).unwrap();
    assert_eq!(health.tracks.len(), 5);
    assert_eq!(health.exclusion_count, 1);
    assert_eq!(health.pending_candidate_count, 1);
    assert_eq!(health.active_job_count, 1);
    let miss_row = health.tracks.iter().find(|t| t.id == "miss-1").unwrap();
    assert_eq!(miss_row.missing_since, Some(123456));
    assert!(miss_row.cover_ref.is_none());

    assert!(
        !health
            .entities
            .iter()
            .any(|e| e.entity_id == "healthy-artist")
    );
    let ga = health
        .entities
        .iter()
        .find(|e| e.entity_id == "gap-artist")
        .unwrap();
    assert!(!ga.has_confirmed_identity);
    assert_eq!(ga.pending_candidates, 1);
    assert_eq!(ga.active_jobs, 1);

    let galb = health
        .entities
        .iter()
        .find(|e| e.entity_id == "gap-album")
        .unwrap();
    assert!(galb.has_confirmed_identity);
    assert!(!galb.has_intro);
    assert!(!galb.has_image);

    // Batch tags summary listing with limit & ID filter.
    let batch_all = list_tracks_for_batch_tags(&db, None, 3).unwrap();
    assert_eq!(batch_all.len(), 3);
    let batch_filtered =
        list_tracks_for_batch_tags(&db, Some(&["dup-a".into(), "dup-b".into()]), 10).unwrap();
    assert_eq!(batch_filtered.len(), 2);
    assert_eq!(batch_filtered[0].year, Some(2024));
    assert_eq!(batch_filtered[0].track_no, Some(1));
    assert_eq!(batch_filtered[0].disc_no, Some(1));

    // Remove missing tracks removes track + orphaned physical_file.
    let removed = remove_missing_tracks(&db, &["miss-1".into()]).unwrap();
    assert_eq!(removed, 1);
    assert!(get_track_by_id(&db, "miss-1").unwrap().is_none());
    let pf_exists: bool = db
        .read(|c| {
            c.query_row(
                "SELECT EXISTS(SELECT 1 FROM physical_files WHERE file_key = 'fk-miss')",
                [],
                |r| r.get(0),
            )
            .map_err(Into::into)
        })
        .unwrap();
    assert!(!pf_exists);
}

#[test]
fn export_playlist_rows_manual_imported_aggregate_and_shelf_summary() {
    let db = TwilightDb::open_in_memory().unwrap();
    upsert_tracks(
        &db,
        &[make_track(
            "loc-1",
            "fk-loc-1",
            "D:/music/live.flac",
            "Live Title",
            "Live Artist",
            "Live Album",
            245.5,
        )],
    )
    .unwrap();

    // 1) Manual playlist with 1 live track + 1 snapshot-only removed track.
    upsert_playlist(
        &db,
        "pl-manual",
        "My Manual",
        "manual",
        "",
        None,
        false,
        None,
        None,
        &[
            PlaylistItemInput {
                entry_id: Some("me-1".into()),
                track_id: "loc-1".into(),
                source: "local".into(),
                file_path: "D:/music/live.flac".into(),
                snapshot_json: Some(
                    json!({"id":"loc-1","title":"Old Snap","artist":"Old","album":"Old Alb","duration":100.0,"filePath":"d:/music/live.flac","source":"local"}).to_string(),
                ),
                added_at: 1000,
            },
            PlaylistItemInput {
                entry_id: Some("me-2".into()),
                track_id: "gone-2".into(),
                source: "local".into(),
                file_path: "D:/music/deleted.flac".into(),
                snapshot_json: Some(
                    json!({"id":"gone-2","title":"Ghost Song","artist":"Ghost Artist","album":"Ghost Album","duration":188.0,"filePath":"d:/music/deleted.flac","source":"local"}).to_string(),
                ),
                added_at: 1000,
            },
        ],
    )
    .unwrap();

    let (m_name, m_rows) = export_playlist_rows(&db, "pl-manual").unwrap();
    assert_eq!(m_name, "My Manual");
    assert_eq!(
        m_rows,
        vec![
            ExportTrackRow {
                title: "Live Title".into(),
                artist: "Live Artist".into(),
                album: "Live Album".into(),
                duration_sec: 245.5,
                file_path: "d:/music/live.flac".into(),
                source: "local".into(),
            },
            ExportTrackRow {
                title: "Ghost Song".into(),
                artist: "Ghost Artist".into(),
                album: "Ghost Album".into(),
                duration_sec: 188.0,
                file_path: "d:/music/deleted.flac".into(),
                source: "local".into(),
            },
        ]
    );

    // Backwards-compatible export_page also includes album and source.
    let snap = playlist_view::open_playlist(&db, "pl-manual", &Default::default()).unwrap();
    let page_json = export_page(&db, &snap, 0).unwrap();
    assert_eq!(page_json[0]["album"], "Live Album");
    assert_eq!(page_json[0]["source"], "local");

    // 2) Imported playlist with local resolved + streaming + missing raw fallback.
    upsert_playlist(&db, "pl-imp", "Imported Mix", "imported", "", None, false, None, None, &[])
        .unwrap();
    db.write(|tx| {
        let e1 = json!({
            "entryId": "ie-1",
            "position": 0,
            "raw": {"title": "Raw Local", "artist": "Raw Artist", "album": "Raw Alb"},
            "resolution": {
                "state": "local",
                "trackId": "loc-1",
                "trackSnapshot": {"id": "loc-1", "title": "Stale Snap", "artist": "Stale", "album": "Stale"}
            }
        });
        let e2 = json!({
            "entryId": "ie-2",
            "position": 1,
            "raw": {"title": "Raw Stream", "artist": "Stream A"},
            "resolution": {
                "state": "streaming",
                "providerId": "ncm",
                "trackSnapshot": {
                    "id": "ncm:999",
                    "title": "Cloud Track",
                    "artist": "Cloud Artist",
                    "album": "Cloud Album",
                    "duration": 210.0,
                    "source": "ncm",
                    "filePath": ""
                }
            }
        });
        let e3 = json!({
            "entryId": "ie-3",
            "position": 2,
            "raw": {
                "title": "Missing Song",
                "artist": "Missing Artist",
                "album": "Missing Album",
                "duration": 155.0,
                "filePath": "D:/old/missing.mp3"
            },
            "resolution": {"state": "missing"}
        });
        let e4 = json!({
            "entryId": "ie-4",
            "position": 3,
            "raw": {
                "title": "Raw Path Only",
                "artist": "Raw Artist",
                "album": "Raw Album",
                "duration": 99.0,
                "filePath": "D:/raw/only.mp3"
            },
            "resolution": {"state": "missing"}
        });
        for (pos, eid, tid, src, path, ext) in [
            (0i64, "ie-1", "loc-1", "local", "d:/music/live.flac", e1),
            (1i64, "ie-2", "ncm:999", "ncm", "", e2),
            (2i64, "ie-3", "ie-3", "playlist-import", "d:/old/missing.mp3", e3),
            (3i64, "ie-4", "ie-4", "playlist-import", "", e4),
        ] {
            tx.execute(
                "INSERT INTO playlist_items(playlist_id, position, entry_id, track_id, source, portable_path, portable_path_rev, snapshot_json, added_at, external_entry_json)
                 VALUES ('pl-imp', ?1, ?2, ?3, ?4, ?5, '', NULL, 1000, ?6)",
                params![pos, eid, tid, src, path, ext.to_string()],
            )?;
        }
        Ok(())
    })
    .unwrap();

    let (imp_name, imp_rows) = export_playlist_rows(&db, "pl-imp").unwrap();
    assert_eq!(imp_name, "Imported Mix");
    assert_eq!(imp_rows.len(), 4);
    assert_eq!(imp_rows[0].title, "Live Title");
    assert_eq!(imp_rows[0].file_path, "d:/music/live.flac");
    assert_eq!(imp_rows[0].source, "local");
    assert_eq!(imp_rows[1].title, "Cloud Track");
    assert_eq!(imp_rows[1].album, "Cloud Album");
    assert_eq!(imp_rows[1].source, "ncm");
    assert_eq!(imp_rows[2].title, "Missing Song");
    assert_eq!(imp_rows[2].artist, "Missing Artist");
    assert_eq!(imp_rows[2].file_path, "d:/old/missing.mp3");
    assert_eq!(imp_rows[3].title, "Raw Path Only");
    assert_eq!(imp_rows[3].file_path, "D:/raw/only.mp3");

    // 3) Aggregate playlist with 2 variants of Recording A (local + ncm) and 1 recording B (ncm).
    let agg_id = create_aggregate(&db, "Agg Mix", None).unwrap();
    db.write(|tx| {
        let local_snap = json!({
            "id": "loc-1",
            "title": "Live Title",
            "artist": "Live Artist",
            "album": "Live Album",
            "duration": 245.5,
            "filePath": "d:/music/live.flac",
            "source": "local"
        });
        let ncm_same_snap = json!({
            "id": "ncm:1001",
            "title": "Live Title",
            "artist": "Live Artist",
            "album": "Live Album",
            "duration": 245.5,
            "filePath": "",
            "source": "ncm"
        });
        let ncm_other_snap = json!({
            "id": "ncm:2002",
            "title": "Night Walk",
            "artist": "Synth",
            "album": "Midnight",
            "duration": 190.0,
            "filePath": "",
            "source": "ncm"
        });
        for (pos, eid, tid, src, path, snap) in [
            (0i64, "ae-1", "loc-1", "local", "d:/music/live.flac", local_snap),
            (1i64, "ae-2", "ncm:1001", "ncm", "", ncm_same_snap),
            (2i64, "ae-3", "ncm:2002", "ncm", "", ncm_other_snap),
        ] {
            tx.execute(
                "INSERT INTO playlist_items(playlist_id, position, entry_id, track_id, source, portable_path, portable_path_rev, snapshot_json, added_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, '', ?7, 1000)",
                params![agg_id, pos, eid, tid, src, path, snap.to_string()],
            )?;
        }
        Ok(())
    })
    .unwrap();

    // Shelf summary helper shows source counts cleanly.
    assert_eq!(
        aggregate_source_summary(&db, &agg_id).unwrap().as_deref(),
        Some("本地 1 · 网易云 2")
    );
    assert_eq!(aggregate_source_summary(&db, "pl-manual").unwrap(), None);

    // Export projects aggregate recordings -> 2 rows (deduped recording A preferring local, plus recording B).
    let (agg_name, agg_rows) = export_playlist_rows(&db, &agg_id).unwrap();
    assert_eq!(agg_name, "Agg Mix");
    assert_eq!(agg_rows.len(), 2);
    assert_eq!(agg_rows[0].title, "Live Title");
    assert_eq!(agg_rows[0].source, "local");
    assert_eq!(agg_rows[0].file_path, "d:/music/live.flac");
    assert_eq!(agg_rows[1].title, "Night Walk");
    assert_eq!(agg_rows[1].source, "ncm");
}

#[test]
fn playlist_repair_4_tiers_ambiguity_1to1_cas_and_manual_imported_commits() {
    let dir = tempfile::tempdir().unwrap();
    let existing_disk_file = dir.path().join("present.flac");
    std::fs::write(&existing_disk_file, b"stub").unwrap();
    let missing_disk_file = dir.path().join("moved_away.flac");

    // 1) Test all 4 tiers + ambiguity + 1-to-1 candidate consumption + unresolved in scratch DB.
    let scratch = TwilightDb::open_in_memory().unwrap();
    upsert_tracks(
        &scratch,
        &[
            // Tier 1 exact filename
            make_track("s-t1", "sf1", "D:/new/exact_name.flac", "Whatever", "Who", "Alb", 200.0),
            // Tier 1 filename collision disambiguated by duration
            make_track("s-t1d-a", "sf2", "D:/new/dir1/shared.flac", "Shared Short", "Art", "Alb", 120.0),
            make_track("s-t1d-b", "sf3", "D:/new/dir2/shared.flac", "Shared Long", "Art", "Alb", 240.0),
            // Tier 1 ambiguous filename collision (same duration)
            make_track("s-amb-1", "sf4", "D:/new/a/collide.flac", "Collide", "Art", "Alb", 180.0),
            make_track("s-amb-2", "sf5", "D:/new/b/collide.flac", "Collide", "Art", "Alb", 180.5),
            // Tier 2 normalized title + artist + duration <= 2.0s (filename changed)
            make_track("s-t2", "sf6", "D:/new/renamed_02.flac", "  Café   Del Mar ", "Energy 52", "Alb", 301.5),
            // Tier 3 lowercase file stem + duration <= 3.0s (transcoded .wav -> .flac, title changed)
            make_track("s-t3", "sf7", "D:/new/transcoded_hit.flac", "Transcoded (2025 Master)", "Other", "Alb", 212.5),
            // Tier 4 fuzzy punctuation-normalized title + artist token overlap + duration <= 8.0s
            make_track("s-t4", "sf8", "D:/new/completely_other.mp3", "Starlight [Live]", "Artist Alpha", "Alb", 256.0),
            // Single candidate for 1-to-1 test
            make_track("s-once", "sf9", "D:/new/unique_once.flac", "Once Only", "Solo", "Alb", 100.0),
        ],
    )
    .unwrap();

    let missing_inputs = vec![
        MissingPlaylistEntry {
            entry_id: "e-t1".into(),
            track_id: "old-t1".into(),
            portable_path: "d:/old/EXACT_NAME.FLAC".into(),
            file_name: "EXACT_NAME.FLAC".into(),
            title: "Diff".into(),
            artist: "Diff".into(),
            duration_sec: 199.0,
            is_imported: false,
        },
        MissingPlaylistEntry {
            entry_id: "e-t1d".into(),
            track_id: "old-t1d".into(),
            portable_path: "d:/old/shared.flac".into(),
            file_name: "shared.flac".into(),
            title: "Shared Long".into(),
            artist: "Art".into(),
            duration_sec: 241.0,
            is_imported: false,
        },
        MissingPlaylistEntry {
            entry_id: "e-amb".into(),
            track_id: "old-amb".into(),
            portable_path: "d:/old/collide.flac".into(),
            file_name: "collide.flac".into(),
            title: "Collide".into(),
            artist: "Art".into(),
            duration_sec: 180.0,
            is_imported: false,
        },
        MissingPlaylistEntry {
            entry_id: "e-t2".into(),
            track_id: "old-t2".into(),
            portable_path: "d:/old/old_file_02.mp3".into(),
            file_name: "old_file_02.mp3".into(),
            title: "café del mar".into(),
            artist: "ENERGY 52".into(),
            duration_sec: 300.0,
            is_imported: false,
        },
        MissingPlaylistEntry {
            entry_id: "e-t3".into(),
            track_id: "old-t3".into(),
            portable_path: "d:/old/transcoded_hit.wav".into(),
            file_name: "transcoded_hit.wav".into(),
            title: "Old Title".into(),
            artist: "Old Artist".into(),
            duration_sec: 210.0,
            is_imported: false,
        },
        MissingPlaylistEntry {
            entry_id: "e-t4".into(),
            track_id: "old-t4".into(),
            portable_path: "d:/old/unmatched_name.wav".into(),
            file_name: "unmatched_name.wav".into(),
            title: "Starlight (Live)".into(),
            artist: "Artist Alpha / Guest Singer".into(),
            duration_sec: 250.0,
            is_imported: false,
        },
        MissingPlaylistEntry {
            entry_id: "e-once-1".into(),
            track_id: "old-once-1".into(),
            portable_path: "d:/old/unique_once.flac".into(),
            file_name: "unique_once.flac".into(),
            title: "Once Only".into(),
            artist: "Solo".into(),
            duration_sec: 100.0,
            is_imported: false,
        },
        MissingPlaylistEntry {
            entry_id: "e-once-2".into(),
            track_id: "old-once-2".into(),
            portable_path: "d:/old/unique_once.flac".into(),
            file_name: "unique_once.flac".into(),
            title: "Once Only".into(),
            artist: "Solo".into(),
            duration_sec: 100.0,
            is_imported: false,
        },
        MissingPlaylistEntry {
            entry_id: "e-unres".into(),
            track_id: "old-unres".into(),
            portable_path: "d:/old/nowhere.flac".into(),
            file_name: "nowhere.flac".into(),
            title: "Does Not Exist".into(),
            artist: "Nobody".into(),
            duration_sec: 333.0,
            is_imported: false,
        },
    ];

    let plan = resolve_repair_plan(
        &scratch,
        "pl-test",
        "Test Playlist",
        "manual",
        1,
        "D:/new",
        &missing_inputs,
    )
    .unwrap();

    assert_eq!(plan.scanned_files, 9);
    assert_eq!(plan.missing_count, 9);
    assert_eq!(plan.relocations.len(), 6);
    assert_eq!(plan.ambiguous.len(), 1);
    assert_eq!(plan.unresolved.len(), 2);

    let find_reloc = |eid: &str| {
        plan.relocations
            .iter()
            .find(|r| r.entry_id == eid)
            .expect(eid)
    };
    assert_eq!(find_reloc("e-t1").to_track_id, "s-t1");
    assert_eq!(find_reloc("e-t1").match_reason, RepairMatchReason::ExactFilename);
    assert_eq!(find_reloc("e-t1d").to_track_id, "s-t1d-b");
    assert_eq!(find_reloc("e-t1d").match_reason, RepairMatchReason::ExactFilename);
    assert_eq!(find_reloc("e-t2").to_track_id, "s-t2");
    assert_eq!(find_reloc("e-t2").match_reason, RepairMatchReason::TitleArtistDuration);
    assert_eq!(find_reloc("e-t3").to_track_id, "s-t3");
    assert_eq!(find_reloc("e-t3").match_reason, RepairMatchReason::FileStemDuration);
    assert_eq!(find_reloc("e-t4").to_track_id, "s-t4");
    assert_eq!(find_reloc("e-t4").match_reason, RepairMatchReason::FuzzyMetadata);
    assert_eq!(find_reloc("e-once-1").to_track_id, "s-once");

    // Ambiguous entry never auto-relocated.
    assert_eq!(plan.ambiguous[0].entry_id, "e-amb");
    assert_eq!(plan.ambiguous[0].candidate_count, 2);

    // 1-to-1 consumption: second entry using unique_once.flac is unresolved, alongside e-unres.
    let unres_ids: Vec<&str> = plan.unresolved.iter().map(|u| u.entry_id.as_str()).collect();
    assert_eq!(unres_ids, vec!["e-once-2", "e-unres"]);

    // 2) Full DB round-trip: collect_missing_entries (including check_disk), CAS StaleRevision,
    //    and atomic commit for BOTH manual and imported playlists!
    let main_db = TwilightDb::open_in_memory().unwrap();
    let existing_str = existing_disk_file.to_string_lossy().to_string();
    let missing_str = missing_disk_file.to_string_lossy().to_string();
    upsert_tracks(
        &main_db,
        &[
            make_track("live-present", "fk-p", &existing_str, "Present", "Art", "Alb", 120.0),
            make_track("live-disk-gone", "fk-g", &missing_str, "Moved Away", "Art", "Alb", 200.0),
        ],
    )
    .unwrap();

    // Manual playlist: 1 valid on disk, 1 in DB but missing on disk, 1 deleted from DB (unresolved).
    upsert_playlist(
        &main_db,
        "pl-m",
        "Manual Repair",
        "manual",
        "",
        None,
        false,
        None,
        None,
        &[
            PlaylistItemInput {
                entry_id: Some("me-ok".into()),
                track_id: "live-present".into(),
                source: "local".into(),
                file_path: existing_str.clone(),
                snapshot_json: Some(json!({"id":"live-present","title":"Present","artist":"Art","filePath":existing_str,"duration":120.0}).to_string()),
                added_at: 1000,
            },
            PlaylistItemInput {
                entry_id: Some("me-moved".into()),
                track_id: "live-disk-gone".into(),
                source: "local".into(),
                file_path: missing_str.clone(),
                snapshot_json: Some(json!({"id":"live-disk-gone","title":"Moved Away","artist":"Art","filePath":missing_str,"duration":200.0}).to_string()),
                added_at: 1000,
            },
            PlaylistItemInput {
                entry_id: Some("me-unres".into()),
                track_id: "deleted-forever".into(),
                source: "local".into(),
                file_path: "D:/gone/forever.flac".into(),
                snapshot_json: Some(json!({"id":"deleted-forever","title":"Forever Gone","artist":"Ghost","filePath":"d:/gone/forever.flac","duration":180.0}).to_string()),
                added_at: 1000,
            },
        ],
    )
    .unwrap();

    // Imported playlist: 1 missing entry + 1 unresolved entry.
    upsert_playlist(
        &main_db,
        "pl-i",
        "Imported Repair",
        "imported",
        "",
        None,
        false,
        None,
        None,
        &[],
    )
    .unwrap();
    main_db
        .write(|tx| {
            let imp_e1 = json!({
                "entryId": "ie-fix",
                "position": 0,
                "raw": {"title": "Moved Away", "artist": "Art", "filePath": "D:/old/moved_away.flac", "duration": 200.0},
                "original": {"title": "Moved Away", "artist": "Art", "locations": ["D:/old/moved_away.flac"], "duration": 200.0},
                "resolution": {"state": "missing"}
            });
            let imp_e2 = json!({
                "entryId": "ie-keep-unres",
                "position": 1,
                "raw": {"title": "No Match", "artist": "Nobody", "filePath": "D:/old/no_match.flac"},
                "original": {"title": "No Match", "artist": "Nobody"},
                "resolution": {"state": "missing"}
            });
            tx.execute(
                "INSERT INTO playlist_items(playlist_id, position, entry_id, track_id, source, portable_path, portable_path_rev, snapshot_json, added_at, external_entry_json)
                 VALUES ('pl-i', 0, 'ie-fix', 'ie-fix', 'playlist-import', 'd:/old/moved_away.flac', '', NULL, 1000, ?1),
                        ('pl-i', 1, 'ie-keep-unres', 'ie-keep-unres', 'playlist-import', 'd:/old/no_match.flac', '', NULL, 1000, ?2)",
                params![imp_e1.to_string(), imp_e2.to_string()],
            )?;
            Ok(())
        })
        .unwrap();

    // check_disk=false sees only DB-missing entry for pl-m; check_disk=true sees BOTH moved_away + forever!
    let (_, _, _, m_missing_no_disk) = collect_missing_entries(&main_db, "pl-m", false).unwrap();
    assert_eq!(m_missing_no_disk.len(), 1);
    assert_eq!(m_missing_no_disk[0].entry_id, "me-unres");

    let (m_name, m_kind, m_rev, m_missing) = collect_missing_entries(&main_db, "pl-m", true).unwrap();
    assert_eq!(m_name, "Manual Repair");
    assert_eq!(m_kind, "manual");
    assert_eq!(m_missing.len(), 2);

    let repairable = list_playlists_with_missing_entries(&main_db, true).unwrap();
    assert_eq!(repairable.len(), 2);

    // Build scratch DB containing moved_away.flac in new folder.
    let repair_scratch = TwilightDb::open_in_memory().unwrap();
    upsert_tracks(
        &repair_scratch,
        &[make_track(
            "new-moved-id",
            "fk-new",
            "D:/relocated/moved_away.flac",
            "Moved Away",
            "Art",
            "Alb",
            200.0,
        )],
    )
    .unwrap();

    let mut manual_plan = resolve_repair_plan(
        &repair_scratch,
        "pl-m",
        &m_name,
        &m_kind,
        m_rev,
        "D:/relocated",
        &m_missing,
    )
    .unwrap();
    assert_eq!(manual_plan.relocations.len(), 1);
    assert_eq!(manual_plan.unresolved.len(), 1);

    // CAS StaleRevision check rejects mismatched revision without modifying DB.
    manual_plan.playlist_revision = m_rev + 99;
    assert!(matches!(
        commit_repair_plan(&main_db, &manual_plan),
        Err(DbError::StaleRevision { expected, actual }) if expected == m_rev + 99 && actual == m_rev
    ));

    // Correct revision commits atomically and preserves unresolved item!
    manual_plan.playlist_revision = m_rev;
    let browse_before = get_browse_revision(&main_db, "playlists").unwrap();
    let manual_repaired = commit_repair_plan(&main_db, &manual_plan).unwrap();
    assert_eq!(manual_repaired, 1);
    assert!(get_browse_revision(&main_db, "playlists").unwrap() > browse_before);

    let manual_items = get_playlist_items(&main_db, "pl-m").unwrap();
    assert_eq!(manual_items.len(), 3); // unresolved preserved!
    assert_eq!(manual_items[0].track_id, "live-present");
    assert_eq!(manual_items[1].track_id, "new-moved-id");
    assert_eq!(manual_items[1].portable_path, "d:/relocated/moved_away.flac");
    assert_eq!(manual_items[2].track_id, "deleted-forever");

    let new_m_rev: i64 = main_db
        .read(|c| c.query_row("SELECT revision FROM playlists WHERE id = 'pl-m'", [], |r| r.get(0)).map_err(Into::into))
        .unwrap();
    assert_eq!(new_m_rev, m_rev + 1);

    // Now test imported playlist repair + commit (preserving `raw` and `original`!).
    let (i_name, i_kind, i_rev, i_missing) = collect_missing_entries(&main_db, "pl-i", true).unwrap();
    assert_eq!(i_kind, "imported");
    assert_eq!(i_missing.len(), 2);
    assert!(i_missing.iter().all(|e| e.is_imported));

    let imp_plan = resolve_repair_plan(
        &repair_scratch,
        "pl-i",
        &i_name,
        &i_kind,
        i_rev,
        "D:/relocated",
        &i_missing,
    )
    .unwrap();
    assert_eq!(imp_plan.relocations.len(), 1);
    assert_eq!(imp_plan.unresolved.len(), 1);

    let imp_repaired = commit_repair_plan(&main_db, &imp_plan).unwrap();
    assert_eq!(imp_repaired, 1);

    let imp_items = get_playlist_items(&main_db, "pl-i").unwrap();
    assert_eq!(imp_items.len(), 2); // unresolved preserved!
    assert_eq!(imp_items[0].track_id, "new-moved-id");
    assert_eq!(imp_items[0].source, "local");
    assert_eq!(imp_items[0].portable_path, "d:/relocated/moved_away.flac");

    let patched_ext: Value =
        serde_json::from_str(imp_items[0].external_entry_json.as_deref().unwrap()).unwrap();
    assert_eq!(patched_ext["resolution"]["state"], "local");
    assert_eq!(patched_ext["resolution"]["trackId"], "new-moved-id");
    assert_eq!(patched_ext["resolution"]["reason"], "repair_folder");
    assert_eq!(patched_ext["resolution"]["confidence"], 1.0);
    assert_eq!(patched_ext["resolution"]["trackSnapshot"]["id"], "new-moved-id");
    // Original & raw preserved intact!
    assert_eq!(patched_ext["raw"]["title"], "Moved Away");
    assert_eq!(patched_ext["raw"]["filePath"], "D:/old/moved_away.flac");
    assert_eq!(patched_ext["original"]["title"], "Moved Away");

    // Unresolved entry untouched.
    let unres_ext: Value =
        serde_json::from_str(imp_items[1].external_entry_json.as_deref().unwrap()).unwrap();
    assert_eq!(unres_ext["resolution"]["state"], "missing");
    assert_eq!(imp_items[1].entry_id, "ie-keep-unres");
}

#[test]
fn playlist_repair_post_commit_convergence_dedup_revision_imported_entry_rev_and_placeholder_guard() {
    let dir = tempfile::tempdir().unwrap();
    let relocated_file = dir.path().join("relocated_song.flac");
    std::fs::write(&relocated_file, b"stub audio").unwrap();
    let relocated_str = relocated_file.to_string_lossy().to_string();

    let main_db = TwilightDb::open_in_memory().unwrap();

    // 1. Scratch-DB post-commit convergence for BOTH manual and imported playlists!
    upsert_playlist(
        &main_db,
        "pl-m-conv",
        "Manual Conv",
        "manual",
        "",
        None,
        false,
        None,
        None,
        &[PlaylistItemInput {
            entry_id: Some("me-1".into()),
            track_id: "old-track-1".into(),
            source: "local".into(),
            file_path: "D:/gone/relocated_song.flac".into(),
            snapshot_json: Some(
                json!({
                    "id": "old-track-1",
                    "title": "Relocated Song",
                    "artist": "Real Artist",
                    "filePath": "d:/gone/relocated_song.flac",
                    "duration": 180.0
                })
                .to_string(),
            ),
            added_at: 1000,
        }],
    )
    .unwrap();

    upsert_playlist(
        &main_db,
        "pl-i-conv",
        "Imported Conv",
        "imported",
        "",
        None,
        false,
        None,
        None,
        &[],
    )
    .unwrap();
    main_db
        .write(|tx| {
            let ext = json!({
                "entryId": "ie-1",
                "revision": 3,
                "position": 0,
                "raw": {
                    "title": "Relocated Song",
                    "artist": "Real Artist",
                    "filePath": "D:/gone/relocated_song.flac",
                    "duration": 180.0
                },
                "resolution": {"state": "missing"}
            });
            tx.execute(
                "INSERT INTO playlist_items(playlist_id, position, entry_id, track_id, source, portable_path, portable_path_rev, snapshot_json, added_at, external_entry_json)
                 VALUES ('pl-i-conv', 0, 'ie-1', 'ie-1', 'playlist-import', 'd:/gone/relocated_song.flac', '', NULL, 1000, ?1)",
                params![ext.to_string()],
            )?;
            Ok(())
        })
        .unwrap();

    // Scratch DB holds relocated_file (NOT inserted into main_db.tracks!).
    let scratch = TwilightDb::open_in_memory().unwrap();
    upsert_tracks(
        &scratch,
        &[make_track(
            "scratch-track-1",
            "sfk-1",
            &relocated_str,
            "Relocated Song",
            "Real Artist",
            "Album",
            180.0,
        )],
    )
    .unwrap();

    // Repair manual playlist
    let (m_name, m_kind, m_rev, m_missing) =
        collect_missing_entries(&main_db, "pl-m-conv", true).unwrap();
    assert_eq!(m_missing.len(), 1);
    let m_plan = resolve_repair_plan(
        &scratch,
        "pl-m-conv",
        &m_name,
        &m_kind,
        m_rev,
        &dir.path().to_string_lossy(),
        &m_missing,
    )
    .unwrap();
    assert_eq!(commit_repair_plan(&main_db, &m_plan).unwrap(), 1);

    // Repair imported playlist and verify external_entry_json.revision incremented 3 -> 4!
    let (i_name, i_kind, i_rev, i_missing) =
        collect_missing_entries(&main_db, "pl-i-conv", true).unwrap();
    assert_eq!(i_missing.len(), 1);
    let i_plan = resolve_repair_plan(
        &scratch,
        "pl-i-conv",
        &i_name,
        &i_kind,
        i_rev,
        &dir.path().to_string_lossy(),
        &i_missing,
    )
    .unwrap();
    assert_eq!(commit_repair_plan(&main_db, &i_plan).unwrap(), 1);

    let imp_items = get_playlist_items(&main_db, "pl-i-conv").unwrap();
    let imp_ext: Value =
        serde_json::from_str(imp_items[0].external_entry_json.as_deref().unwrap()).unwrap();
    assert_eq!(imp_ext["revision"], 4);

    // Post-commit convergence: BOTH manual & imported now report 0 missing with check_disk = true!
    assert!(
        collect_missing_entries(&main_db, "pl-m-conv", true)
            .unwrap()
            .3
            .is_empty()
    );
    assert!(
        collect_missing_entries(&main_db, "pl-i-conv", true)
            .unwrap()
            .3
            .is_empty()
    );
    assert!(list_playlists_with_missing_entries(&main_db, true).unwrap().is_empty());

    // Self-relocation guard: candidate with identical normalized path is skipped.
    let self_plan = resolve_repair_plan(
        &scratch,
        "pl-m-conv",
        "Manual Conv",
        "manual",
        m_rev + 1,
        &dir.path().to_string_lossy(),
        &[MissingPlaylistEntry {
            entry_id: "me-self".into(),
            track_id: "scratch-track-1".into(),
            portable_path: relocated_str.clone(),
            file_name: "relocated_song.flac".into(),
            title: "Relocated Song".into(),
            artist: "Real Artist".into(),
            duration_sec: 180.0,
            is_imported: false,
        }],
    )
    .unwrap();
    assert!(self_plan.relocations.is_empty());
    assert_eq!(self_plan.unresolved.len(), 1);

    // 2. Dedup-only commit bumps playlists.revision & browse_revisions("playlists")!
    upsert_playlist(
        &main_db,
        "pl-dedup",
        "Dedup Only",
        "manual",
        "",
        None,
        false,
        None,
        None,
        &[
            PlaylistItemInput {
                entry_id: Some("de-live".into()),
                track_id: "scratch-track-1".into(),
                source: "local".into(),
                file_path: relocated_str.clone(),
                snapshot_json: Some(json!({"id":"scratch-track-1","filePath":relocated_str}).to_string()),
                added_at: 1000,
            },
            PlaylistItemInput {
                entry_id: Some("de-missing-dup".into()),
                track_id: "old-dup".into(),
                source: "local".into(),
                file_path: "D:/gone/relocated_song.flac".into(),
                snapshot_json: Some(json!({"id":"old-dup","filePath":"d:/gone/relocated_song.flac"}).to_string()),
                added_at: 1001,
            },
        ],
    )
    .unwrap();

    let (d_name, d_kind, d_rev, d_missing) =
        collect_missing_entries(&main_db, "pl-dedup", true).unwrap();
    assert_eq!(d_missing.len(), 1);
    let d_plan = resolve_repair_plan(
        &scratch,
        "pl-dedup",
        &d_name,
        &d_kind,
        d_rev,
        &dir.path().to_string_lossy(),
        &d_missing,
    )
    .unwrap();
    assert_eq!(d_plan.relocations.len(), 1);
    let browse_before = get_browse_revision(&main_db, "playlists").unwrap();
    let dedup_repaired = commit_repair_plan(&main_db, &d_plan).unwrap();
    assert_eq!(dedup_repaired, 0, "dedup-only deletes colliding entry without incrementing repaired");
    let d_rev_after: i64 = main_db
        .read(|c| {
            c.query_row("SELECT revision FROM playlists WHERE id = 'pl-dedup'", [], |r| r.get(0))
                .map_err(Into::into)
        })
        .unwrap();
    assert_eq!(d_rev_after, d_rev + 1);
    assert!(get_browse_revision(&main_db, "playlists").unwrap() > browse_before);
    assert_eq!(get_playlist_items(&main_db, "pl-dedup").unwrap().len(), 1);

    // 3. Placeholder metadata guard in Tier 2 & Tier 4: "Unknown" / "Unknown Artist" must NEVER match!
    let placeholder_scratch = TwilightDb::open_in_memory().unwrap();
    upsert_tracks(
        &placeholder_scratch,
        &[make_track(
            "unk-cand",
            "sfk-unk",
            "D:/folder/random_untagged_01.flac",
            "Unknown",
            "Unknown Artist",
            "Unknown Album",
            200.0,
        )],
    )
    .unwrap();
    let ph_plan = resolve_repair_plan(
        &placeholder_scratch,
        "pl-ph",
        "Placeholder Test",
        "manual",
        1,
        "D:/folder",
        &[MissingPlaylistEntry {
            entry_id: "e-ph".into(),
            track_id: "old-ph".into(),
            portable_path: "D:/old/completely_different_name.mp3".into(),
            file_name: "completely_different_name.mp3".into(),
            title: "Unknown".into(),
            artist: "Unknown Artist".into(),
            duration_sec: 200.0,
            is_imported: false,
        }],
    )
    .unwrap();
    assert!(ph_plan.relocations.is_empty());
    assert!(ph_plan.ambiguous.is_empty());
    assert_eq!(ph_plan.unresolved.len(), 1);
}

#[test]
fn clear_ignored_decisions_is_atomic_and_checks_revision() {
    let db = TwilightDb::open_in_memory().unwrap();
    let s1 = write_decisions(
        &db,
        None,
        &[
            InboxDecisionUpsert {
                issue_key: "cover:t1".into(),
                fingerprint: "fp1".into(),
                status: InboxStatus::Ignored,
                order_seq: 1,
            },
            InboxDecisionUpsert {
                issue_key: "tags:t2".into(),
                fingerprint: "fp2".into(),
                status: InboxStatus::Done,
                order_seq: 2,
            },
        ],
        &[],
        1000,
    )
    .unwrap();

    // Stale revision fails atomically without deleting ignored entries.
    assert!(matches!(
        clear_ignored_decisions(&db, Some(s1.revision - 1), 1001),
        Err(DbError::StaleRevision { .. })
    ));

    let s2 = clear_ignored_decisions(&db, Some(s1.revision), 1002).unwrap();
    assert!(s2.revision > s1.revision);
    assert!(!s2.decisions.contains_key("cover:t1"));
    assert_eq!(s2.decisions.get("tags:t2").unwrap().status, InboxStatus::Done);
}
