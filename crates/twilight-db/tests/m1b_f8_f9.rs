use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::params;
use twilight_db::{
    DbError, PreferenceState, TwilightDb,
    exploration_store::{
        CANONICAL_CREDIT_ROLES, ExplorationKind, ExplorationRelationKind, credit_role_label,
        delete_performance, delete_track_credit, get_detail, get_state, list_participation,
        list_relations, list_track_credits, list_track_sources, lookup_reference,
        normalize_credit_role, query_entities, save_performance, save_track_credit,
    },
    focus_store::{
        FocusEntityKind, FocusNode, FocusQuery, FocusSortField, FocusSourceFilter,
        compute_focus_facets, delete_preset, evaluate_focus_query, evaluate_focus_track_ids,
        list_presets, record_focus_history, rename_preset, save_preset_checked,
    },
    genre_store::{
        create_and_map_alias, create_genre, delete_genre, get_target_evidence, list_tree,
        list_unmapped, map_scoped_alias, merge_genres, resolve_track_ids_for_genre,
        set_genre_parent, set_target_override, update_genre,
    },
    library::{TrackInput, upsert_tracks},
    personal::{
        assign_tag, build_target_key, create_or_get_tag, seed_builtin_genres, set_preference,
        upsert_version_group_source,
    },
};

fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn read_rev(db: &TwilightDb, scope: &str) -> i64 {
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

fn seed_focus_library(db: &TwilightDb) {
    let now = now_epoch_ms();
    let day_ms: i64 = 86_400_000;
    upsert_tracks(
        db,
        &[
            TrackInput {
                id: "t1".into(),
                file_key: "fk-1".into(),
                source: "local".into(),
                title: "Neon Drive".into(),
                artist: "Night Runner".into(),
                album: "Midnight Pulse".into(),
                genre: "Synthwave; Electronic".into(),
                composer: "Kai Synth".into(),
                year: Some(2022),
                duration: 215.0,
                sample_rate: Some(96_000),
                bits_per_sample: Some(24),
                bitrate: Some(2800),
                codec: "FLAC".into(),
                is_lossless: true,
                is_hi_res: true,
                file_path: "D:/Music/Electronic/neon_drive.flac".into(),
                added_at: now - 10 * day_ms,
                last_played_at: now - 2 * day_ms,
                is_favorite: true,
                rating_steps: Some(9),
                ..Default::default()
            },
            TrackInput {
                id: "t2".into(),
                file_key: "fk-2".into(),
                source: "local".into(),
                title: "Dark Corridor".into(),
                artist: "Shadow Pulse".into(),
                album: "Void Runner".into(),
                genre: "DarkSynth".into(),
                year: Some(2024),
                duration: 190.0,
                sample_rate: Some(44_100),
                bits_per_sample: Some(16),
                bitrate: Some(1411),
                codec: "WAV".into(),
                is_lossless: true,
                is_hi_res: false,
                file_path: "D:/Music/Electronic/dark_corridor.wav".into(),
                added_at: now - 5 * day_ms,
                last_played_at: now - 40 * day_ms,
                is_favorite: false,
                rating_steps: Some(6),
                ..Default::default()
            },
            TrackInput {
                id: "t3".into(),
                file_key: "fk-3".into(),
                source: "ncm".into(),
                source_track_id: Some("ncm-9001".into()),
                title: "夜曲 Nocturne".into(),
                artist: "周杰伦".into(),
                album: "十一月的萧邦".into(),
                genre: "Pop, Classical".into(),
                year: Some(2005),
                duration: 226.0,
                sample_rate: Some(44_100),
                bitrate: Some(320),
                codec: "MP3".into(),
                is_lossless: false,
                is_hi_res: false,
                file_path: "ncm://song/9001.mp3".into(),
                added_at: now - 20 * day_ms,
                last_played_at: 0,
                is_favorite: false,
                rating_steps: None,
                ..Default::default()
            },
            TrackInput {
                id: "t4".into(),
                file_key: "fk-4".into(),
                source: "local".into(),
                title: "Blue Train".into(),
                artist: "John Coltrane".into(),
                album: "Blue Train".into(),
                genre: "Jazz".into(),
                year: None,
                duration: 640.0,
                sample_rate: Some(2_822_400),
                bits_per_sample: Some(1),
                codec: "DSD".into(),
                is_lossless: true,
                is_hi_res: true,
                file_path: "D:/Music/Jazz/blue_train.dsf".into(),
                added_at: now - day_ms,
                last_played_at: now - day_ms,
                is_favorite: false,
                rating_steps: Some(10),
                ..Default::default()
            },
        ],
    )
    .unwrap();
}

#[test]
fn focus_evaluator_handles_all_ast_nodes_nesting_contradictions_facets_and_random_seed() {
    let db = TwilightDb::open_in_memory().unwrap();
    seed_builtin_genres(&db).unwrap();
    seed_focus_library(&db);

    // Build Electronic -> Synthwave -> DarkSynth DAG
    let synth = create_genre(
        &db,
        "Synthwave",
        "Synthwave",
        "",
        &["genre:electronic".into()],
    )
    .unwrap();
    let _dark = create_genre(
        &db,
        "DarkSynth",
        "DarkSynth",
        "",
        std::slice::from_ref(&synth.id),
    )
    .unwrap();

    // Set direct personal_rating_values (without mirror) on t3 via recording_key
    db.write(|tx| {
        tx.execute(
            "INSERT INTO personal_rating_values(target_key, steps, updated_at, revision)
             VALUES (?1, 8, 100, 1)",
            params![build_target_key("entity", "track", "t3")],
        )?;
        // Classification on t4
        tx.execute(
            "INSERT INTO classification_dimension_values(target_key, dimension, value, source, confidence, updated_at)
             VALUES (?1, 'mood', 'LateNight', 'user', 1.0, 100)",
            params![build_target_key("entity", "track", "t4")],
        )?;
        // Missing physical file for t2 availability testing
        tx.execute(
            "INSERT INTO physical_files(file_key, abs_path, portable_path, portable_path_rev, dir_path, file_name, ext, missing_since, updated_at)
             VALUES ('fk-2', 'D:/Music/Electronic/dark_corridor.wav', 'd:/Music/Electronic/dark_corridor.wav', 'vaw', 'd:/Music/Electronic', 'dark_corridor.wav', 'wav', 999, 100)",
            [],
        )?;
        Ok(())
    })
    .unwrap();

    // Assign tag to t1 via catalog_sources recording entity, and t2 via direct track key
    let tag_id = create_or_get_tag(&db, "Night Drive", Some("#3b82f6")).unwrap();
    db.write(|tx| {
        tx.execute(
            "INSERT INTO catalog_entities(id, kind, title, artist, identity)
             VALUES ('cat-rec-1', 'recording', 'Neon Drive', 'Night Runner', 'source')",
            [],
        )?;
        tx.execute(
            "INSERT INTO catalog_sources(id, source_key, provider, track_id, recording_id, release_id, album_key, payload, availability)
             VALUES ('cat-src-1', 'sk-t1', 'local', 't1', 'cat-rec-1', NULL, NULL, '{}', 'indexed')",
            [],
        )?;
        Ok(())
    })
    .unwrap();
    assign_tag(&db, &tag_id, &build_target_key("entity", "recording", "cat-rec-1")).unwrap();
    assign_tag(&db, &tag_id, &build_target_key("entity", "track", "t2")).unwrap();

    // Ban t2 directly, and ban John Coltrane's artist key (so t4 is auto-playback blocked!)
    set_preference(
        &db,
        &build_target_key("entity", "track", "t2"),
        PreferenceState::Ban,
        "test",
    )
    .unwrap();
    let coltrane_key: String = db
        .read(|c| {
            c.query_row(
                "SELECT artist_key FROM track_artist_credits WHERE track_id = 't4' LIMIT 1",
                [],
                |r| r.get(0),
            )
            .map_err(Into::into)
        })
        .unwrap();
    set_preference(
        &db,
        &build_target_key("entity", "artist", &coltrane_key),
        PreferenceState::Ban,
        "test",
    )
    .unwrap();

    // 1. Empty All matches all 4; empty Any matches 0.
    let all_empty = evaluate_focus_query(
        &db,
        &FocusQuery {
            root: Some(FocusNode::All { children: vec![] }),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(all_empty.total, 4);
    assert_eq!(all_empty.items.len(), 4);

    let any_empty = evaluate_focus_query(
        &db,
        &FocusQuery {
            root: Some(FocusNode::Any { children: vec![] }),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(any_empty.total, 0);
    assert!(any_empty.items.is_empty());

    // 2. Contradictory Rating rules MUST return total: 0, items: []
    let contradictory = evaluate_focus_query(
        &db,
        &FocusQuery {
            root: Some(FocusNode::All {
                children: vec![
                    FocusNode::Rating {
                        min_steps: Some(10),
                        max_steps: None,
                    },
                    FocusNode::Rating {
                        min_steps: None,
                        max_steps: Some(2),
                    },
                ],
            }),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(contradictory.total, 0);
    assert!(contradictory.items.is_empty());

    // 3. Rating COALESCE lookup (t3 has NULL in tracks.rating_steps but 8 in personal_rating_values)
    let rated_8_plus = evaluate_focus_track_ids(
        &db,
        &FocusQuery {
            root: Some(FocusNode::Rating {
                min_steps: Some(8),
                max_steps: None,
            }),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(rated_8_plus.len(), 3); // t1 (9), t3 (8 via prv), t4 (10)
    assert!(rated_8_plus.contains(&"t3".to_string()));
    assert!(!rated_8_plus.contains(&"t2".to_string()));

    // 4. Genre descendant expansion (Electronic -> Synthwave -> DarkSynth matches t1 AND t2)
    let elec_ids = evaluate_focus_track_ids(
        &db,
        &FocusQuery {
            root: Some(FocusNode::Genre {
                genre_id: "genre:electronic".into(),
            }),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(elec_ids, vec!["t1", "t2"]);

    // Override t2 to Jazz -> t2 no longer matches Electronic, now matches Jazz!
    set_target_override(&db, "source", "t2", Some(&["genre:jazz".into()])).unwrap();
    let elec_after_override = evaluate_focus_track_ids(
        &db,
        &FocusQuery {
            root: Some(FocusNode::Genre {
                genre_id: "genre:electronic".into(),
            }),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(elec_after_override, vec!["t1"]);
    let jazz_after_override = evaluate_focus_track_ids(
        &db,
        &FocusQuery {
            root: Some(FocusNode::Genre {
                genre_id: "genre:jazz".into(),
            }),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(jazz_after_override.contains(&"t2".to_string()));
    assert!(jazz_after_override.contains(&"t4".to_string()));
    // Clear override for subsequent checks
    set_target_override(&db, "source", "t2", None).unwrap();

    // 5. Tag matching (catalog recording key for t1 + direct track key for t2)
    let tagged = evaluate_focus_track_ids(
        &db,
        &FocusQuery {
            root: Some(FocusNode::Tag { tag_id }),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(tagged, vec!["t1", "t2"]);

    // 6. Preference ("favorite", "ban", "none") & AutomaticPlaybackBlocked
    let favs = evaluate_focus_track_ids(
        &db,
        &FocusQuery {
            root: Some(FocusNode::Preference {
                state: "favorite".into(),
            }),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(favs, vec!["t1"]);

    let banned = evaluate_focus_track_ids(
        &db,
        &FocusQuery {
            root: Some(FocusNode::Preference {
                state: "ban".into(),
            }),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(banned, vec!["t2"]);

    let neutral = evaluate_focus_track_ids(
        &db,
        &FocusQuery {
            root: Some(FocusNode::Preference {
                state: "none".into(),
            }),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(neutral, vec!["t3", "t4"]);

    let blocked = evaluate_focus_track_ids(
        &db,
        &FocusQuery {
            root: Some(FocusNode::AutomaticPlaybackBlocked { blocked: true }),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(blocked, vec!["t2", "t4"]); // t2 banned directly, t4 banned via artist

    // 7. Year bounded excludes NULL (t4), NOT(Year) includes NULL (t4)!
    let recent_years = evaluate_focus_track_ids(
        &db,
        &FocusQuery {
            root: Some(FocusNode::Year {
                min: Some(2020),
                max: Some(2025),
            }),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(recent_years, vec!["t1", "t2"]);

    let not_recent = evaluate_focus_track_ids(
        &db,
        &FocusQuery {
            root: Some(FocusNode::Not {
                child: Box::new(FocusNode::Year {
                    min: Some(2020),
                    max: Some(2025),
                }),
            }),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(not_recent, vec!["t3", "t4"]); // includes NULL year t4!

    // 8. Source filters (provider, kind=flac/dsd/hires/lossless, source_id, availability)
    let hires = evaluate_focus_track_ids(
        &db,
        &FocusQuery {
            root: Some(FocusNode::Source {
                filter: FocusSourceFilter {
                    kind: Some("hires".into()),
                    ..Default::default()
                },
            }),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(hires, vec!["t1", "t4"]);

    let dsd = evaluate_focus_track_ids(
        &db,
        &FocusQuery {
            root: Some(FocusNode::Source {
                filter: FocusSourceFilter {
                    kind: Some("dsd".into()),
                    ..Default::default()
                },
            }),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(dsd, vec!["t4"]);

    let ncm_by_id = evaluate_focus_track_ids(
        &db,
        &FocusQuery {
            root: Some(FocusNode::Source {
                filter: FocusSourceFilter {
                    provider: Some("ncm".into()),
                    source_id: Some("ncm-9001".into()),
                    ..Default::default()
                },
            }),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(ncm_by_id, vec!["t3"]);

    let missing_only = evaluate_focus_track_ids(
        &db,
        &FocusQuery {
            root: Some(FocusNode::Source {
                filter: FocusSourceFilter {
                    availability: Some("missing".into()),
                    ..Default::default()
                },
            }),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(missing_only, vec!["t2"]);

    // 9. LastPlayed & NotPlayedWithinDays
    let played_last_7 = evaluate_focus_track_ids(
        &db,
        &FocusQuery {
            root: Some(FocusNode::LastPlayed { days: 7 }),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(played_last_7, vec!["t1", "t4"]);

    let stale_30 = evaluate_focus_track_ids(
        &db,
        &FocusQuery {
            root: Some(FocusNode::NotPlayedWithinDays { days: 30 }),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(stale_30, vec!["t2", "t3"]);

    // 10. Classification
    let mood_late = evaluate_focus_track_ids(
        &db,
        &FocusQuery {
            root: Some(FocusNode::Classification {
                dimension: "mood".into(),
                value: "latenight".into(),
            }),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(mood_late, vec!["t4"]);

    // 11. Text (pinyin + CJK + SQL injection safety)
    let pinyin_match = evaluate_focus_track_ids(
        &db,
        &FocusQuery {
            root: Some(FocusNode::Text {
                query: "zjl".into(), // pinyin initials of 周杰伦
            }),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(pinyin_match, vec!["t3"]);

    let injection_probe = evaluate_focus_track_ids(
        &db,
        &FocusQuery {
            root: Some(FocusNode::Text {
                query: "'; DROP TABLE tracks; --".into(),
            }),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(injection_probe.is_empty());

    // 12. Deep nested All / Any / Not
    let nested = evaluate_focus_track_ids(
        &db,
        &FocusQuery {
            root: Some(FocusNode::All {
                children: vec![
                    FocusNode::Any {
                        children: vec![
                            FocusNode::Genre {
                                genre_id: "genre:electronic".into(),
                            },
                            FocusNode::Genre {
                                genre_id: "genre:jazz".into(),
                            },
                        ],
                    },
                    FocusNode::Not {
                        child: Box::new(FocusNode::AutomaticPlaybackBlocked { blocked: true }),
                    },
                ],
            }),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(nested, vec!["t1"]);

    // 13. Deterministic Random sorting + pagination
    let rnd_a = evaluate_focus_query(
        &db,
        &FocusQuery {
            sort: FocusSortField::Random,
            random_seed: Some("seed-42".into()),
            offset: 0,
            limit: 4,
            ..Default::default()
        },
    )
    .unwrap();
    let rnd_b = evaluate_focus_query(
        &db,
        &FocusQuery {
            sort: FocusSortField::Random,
            random_seed: Some("seed-42".into()),
            offset: 0,
            limit: 4,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(rnd_a.items, rnd_b.items);
    let rnd_paged = evaluate_focus_query(
        &db,
        &FocusQuery {
            sort: FocusSortField::Random,
            random_seed: Some("seed-42".into()),
            offset: 1,
            limit: 2,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(rnd_paged.total, 4);
    assert_eq!(rnd_paged.items, rnd_a.items[1..3]);

    // 14. Rating sort descending
    let by_rating = evaluate_focus_query(
        &db,
        &FocusQuery {
            sort: FocusSortField::Rating,
            sort_desc: true,
            ..Default::default()
        },
    )
    .unwrap();
    let rated_ids: Vec<&str> = by_rating.items.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(rated_ids, vec!["t4", "t1", "t3", "t2"]);

    // 15. Release entity kind grouping
    let releases = evaluate_focus_query(
        &db,
        &FocusQuery {
            entity_kind: FocusEntityKind::Release,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(releases.total, 4);

    // 16. Facets over all tracks
    let facets = compute_focus_facets(&db, &FocusQuery::default()).unwrap();
    assert!(facets.providers.iter().any(|b| b.key == "local" && b.count == 3));
    assert!(facets.providers.iter().any(|b| b.key == "ncm" && b.count == 1));
    assert!(facets.tags.iter().any(|b| b.label == "Night Drive" && b.count == 2));
    assert!(facets.years.iter().any(|b| b.key == "2022" && b.count == 1));
    assert!(facets.genres.iter().any(|b| b.key == "genre:jazz" && b.count == 1));

    // 17. Focus history + preset validation edge cases
    assert!(record_focus_history(&db, None, "not-json").is_err());
    record_focus_history(&db, Some("preset-1"), r#"{"type":"all","children":[]}"#).unwrap();
    let hist_count: i64 = db
        .read(|c| {
            c.query_row("SELECT COUNT(*) FROM personal_focus_history", [], |r| r.get(0))
                .map_err(Into::into)
        })
        .unwrap();
    assert_eq!(hist_count, 1);

    // Preset empty/duplicate/stale-revision checks
    assert!(matches!(
        save_preset_checked(&db, "p-empty", "   ", "", "{}", 0, false, None),
        Err(DbError::InvalidArgument(_))
    ));
    let p1 = save_preset_checked(&db, "p1", "Late Night", "desc", "{}", 0, true, None).unwrap();
    assert!(matches!(
        save_preset_checked(&db, "p2", "  late   night ", "", "{}", 1, false, None),
        Err(DbError::InvalidArgument(_))
    ));
    assert!(matches!(
        save_preset_checked(&db, "p1", "Late Night", "v2", "{}", 0, true, Some(99)),
        Err(DbError::StaleRevision { .. })
    ));
    let renamed = rename_preset(&db, "p1", "Midnight Focus", p1.name_revision).unwrap();
    assert_eq!(renamed.name_revision, 2);
    assert_eq!(list_presets(&db).unwrap().len(), 1);
    assert!(delete_preset(&db, "p1", Some(p1.query_revision)).unwrap());
}

#[test]
fn exploration_local_synthesis_relations_performances_credits_and_sources() {
    let db = TwilightDb::open_in_memory().unwrap();
    assert!(!get_state(&db).unwrap().ready);

    upsert_tracks(
        db_ref(&db),
        &[
            TrackInput {
                id: "trk-1".into(),
                file_key: "fk-trk-1".into(),
                source: "local".into(),
                title: "Moonlight Sonata".into(),
                artist: "Clara Schumann / Ludwig van Beethoven".into(),
                album: "Sonatas Vol. 1".into(),
                composer: "Ludwig van Beethoven".into(),
                codec: "FLAC".into(),
                sample_rate: Some(96_000),
                bits_per_sample: Some(24),
                duration: 340.0,
                file_path: "D:/Music/Classical/moonlight_96k.flac".into(),
                extra_tags_json: Some(r#"{"customKey":"preserve-me"}"#.into()),
                ..Default::default()
            },
            TrackInput {
                id: "trk-1-mp3".into(),
                file_key: "fk-trk-1-mp3".into(),
                source: "local".into(),
                title: "Moonlight Sonata".into(),
                artist: "Clara Schumann / Ludwig van Beethoven".into(),
                album: "Sonatas Vol. 1".into(),
                codec: "MP3".into(),
                sample_rate: Some(44_100),
                bitrate: Some(320),
                duration: 340.0,
                file_path: "D:/Music/Classical/moonlight_320.mp3".into(),
                ..Default::default()
            },
        ],
    )
    .unwrap();
    assert!(get_state(&db).unwrap().ready);

    // 1. Local synthesis immediately yields Artists, Recordings, Releases
    let all_entities = query_entities(&db, None, "", true, 0, 50).unwrap();
    assert!(
        all_entities
            .items
            .iter()
            .any(|i| i.entity.kind == ExplorationKind::Artist)
    );
    assert!(
        all_entities
            .items
            .iter()
            .any(|i| i.entity.kind == ExplorationKind::Recording && i.entity.id == "recording:trk-1")
    );
    assert!(
        all_entities
            .items
            .iter()
            .any(|i| i.entity.kind == ExplorationKind::Release)
    );

    // Search + kind filter
    let clara_search =
        query_entities(&db, Some(ExplorationKind::Artist), "clara", true, 0, 10).unwrap();
    assert_eq!(clara_search.total, 1);
    let clara_id = clara_search.items[0].entity.id.clone();

    // Detail + relations (Credits, Releases, Collaborators)
    let clara_detail = get_detail(&db, &clara_id).unwrap();
    assert!(clara_detail.item.is_some());
    assert!(
        clara_detail
            .relations
            .iter()
            .any(|r| r.kind == ExplorationRelationKind::Credits && r.target_id == "recording:trk-1")
    );
    assert!(
        clara_detail
            .relations
            .iter()
            .any(|r| r.kind == ExplorationRelationKind::Collaborators)
    );

    // list_relations filters
    let outgoing_credits = list_relations(
        &db,
        &clara_id,
        "outgoing",
        Some(ExplorationRelationKind::Credits),
        Some("primary_artist"),
        0,
        10,
    )
    .unwrap();
    assert!(outgoing_credits.total >= 1);

    // list_participation
    let participation = list_participation(&db, &clara_id, 0, 20).unwrap();
    assert!(
        participation
            .items
            .iter()
            .any(|i| i.entity.id == "recording:trk-1")
    );

    // 2. Stored work item + external reference lookup + library_only filtering
    db.write(|tx| {
        tx.execute(
            "INSERT INTO music_exploration_items(id, kind, target_key, title, subtitle, score, metadata_json, updated_at)
             VALUES ('work:op27-2', 'work', '[\"entity\",\"work\",\"work:op27-2\"]', 'Piano Sonata No. 14', 'Op. 27 No. 2', 10.0, '{\"inLibrary\":false}', 100)",
            [],
        )?;
        tx.execute(
            "INSERT INTO music_exploration_refs(provider, kind, id_type, value, entity_id)
             VALUES ('musicbrainz', 'work', 'mbid', 'mbid-moonlight-14', 'work:op27-2')",
            [],
        )?;
        Ok(())
    })
    .unwrap();

    // Catalog-only work hidden when library_only = true, visible when false
    assert_eq!(
        query_entities(&db, Some(ExplorationKind::Work), "Sonata", true, 0, 10)
            .unwrap()
            .total,
        0
    );
    assert_eq!(
        query_entities(&db, Some(ExplorationKind::Work), "Sonata", false, 0, 10)
            .unwrap()
            .total,
        1
    );

    let looked_up = lookup_reference(&db, "musicbrainz", "mbid", "mbid-moonlight-14")
        .unwrap()
        .expect("reference should resolve");
    assert_eq!(looked_up.entity.id, "work:op27-2");
    assert_eq!(looked_up.references.len(), 1);

    // 3. save_performance + update + participation expansion + delete_performance
    assert!(save_performance(&db, "work:op27-2", None, "   ", &[]).is_err());
    let perf = save_performance(
        &db,
        "work:op27-2",
        None,
        "1962 Live Vienna",
        &["recording:trk-1".into()],
    )
    .unwrap();
    let perf_id = perf.entity.id.clone();

    // Update existing performance
    let updated_perf = save_performance(
        &db,
        "work:op27-2",
        Some(&perf_id),
        "1962 Live Vienna (Remaster)",
        &["recording:trk-1".into(), "recording:trk-1-mp3".into()],
    )
    .unwrap();
    assert_eq!(updated_perf.entity.id, perf_id);
    assert_eq!(updated_perf.entity.title, "1962 Live Vienna (Remaster)");

    let work_rels = list_relations(
        &db,
        "work:op27-2",
        "outgoing",
        Some(ExplorationRelationKind::Performances),
        None,
        0,
        10,
    )
    .unwrap();
    assert_eq!(work_rels.total, 1);
    assert_eq!(work_rels.items[0].target_id, perf_id);

    let work_part = list_participation(&db, "work:op27-2", 0, 20).unwrap();
    assert!(
        work_part
            .items
            .iter()
            .any(|i| i.entity.id == "recording:trk-1")
    );

    assert!(delete_performance(&db, &perf_id).unwrap());
    assert!(!delete_performance(&db, &perf_id).unwrap());
    assert!(get_detail(&db, &perf_id).unwrap().item.is_none());

    // 4. F9 Structured 12-role Track Credits
    assert_eq!(CANONICAL_CREDIT_ROLES.len(), 12);
    assert_eq!(CANONICAL_CREDIT_ROLES[0], ("primary_artist", "主要艺人"));
    assert_eq!(CANONICAL_CREDIT_ROLES[11], ("other", "其他关系"));
    assert_eq!(normalize_credit_role("primary"), "primary_artist");
    assert_eq!(normalize_credit_role("Vocalist"), "vocal");
    assert_eq!(normalize_credit_role("Mixing Engineer"), "mix");
    assert_eq!(normalize_credit_role("unmapped_xyz"), "other");
    assert_eq!(credit_role_label("recording_engineer"), "录音工程");

    // Initial credits contain primary artists from track_artist_credits + synthesized composer
    let initial_credits = list_track_credits(&db, "trk-1").unwrap();
    assert!(
        initial_credits
            .iter()
            .any(|c| c.role == "primary_artist" && c.person_name == "Clara Schumann")
    );
    assert!(
        initial_credits
            .iter()
            .any(|c| c.role == "composer" && c.person_name == "Ludwig van Beethoven")
    );

    // Save structured credits with attributes; verify validation & metadata revision bump
    assert!(save_track_credit(&db, "trk-1", "lyricist", "  ", &[]).is_err());
    assert!(save_track_credit(&db, "nonexistent", "lyricist", "Someone", &[]).is_err());

    let meta_before = read_rev(&db, "metadata");
    let saved_inst = save_track_credit(
        &db,
        "trk-1",
        "instrument",
        "Martha Argerich",
        &["grand piano".into(), "solo".into()],
    )
    .unwrap();
    let saved_eng = save_track_credit(
        &db,
        "trk-1",
        "mastering",
        "Bob Ludwig",
        &["DSD remaster".into()],
    )
    .unwrap();
    assert!(read_rev(&db, "metadata") > meta_before);

    let after_save = list_track_credits(&db, "trk-1").unwrap();
    let inst_row = after_save
        .iter()
        .find(|c| c.person_name == "Martha Argerich")
        .expect("saved instrument credit should persist");
    assert_eq!(inst_row.role, "instrument");
    assert_eq!(inst_row.attributes, vec!["grand piano", "solo"]);

    // Verify existing unrelated JSON keys in track_ext.extra_tags_json were NOT clobbered!
    let extra_raw: String = db
        .read(|c| {
            c.query_row(
                "SELECT extra_tags_json FROM track_ext WHERE track_id = 'trk-1'",
                [],
                |r| r.get(0),
            )
            .map_err(Into::into)
        })
        .unwrap();
    let extra_val: serde_json::Value = serde_json::from_str(&extra_raw).unwrap();
    assert_eq!(extra_val["customKey"], "preserve-me");

    // Delete credits (including primary via "primary_artist")
    assert!(delete_track_credit(&db, "trk-1", saved_inst.ord, "instrument").unwrap());
    assert!(delete_track_credit(&db, "trk-1", saved_eng.ord, "mastering").unwrap());
    assert!(delete_track_credit(&db, "trk-1", 0, "primary_artist").unwrap());
    let after_delete = list_track_credits(&db, "trk-1").unwrap();
    assert!(!after_delete.iter().any(|c| c.person_name == "Martha Argerich"));
    assert!(!after_delete.iter().any(|c| c.person_name == "Bob Ludwig"));
    // customKey still intact after delete!
    let extra_raw_after: String = db
        .read(|c| {
            c.query_row(
                "SELECT extra_tags_json FROM track_ext WHERE track_id = 'trk-1'",
                [],
                |r| r.get(0),
            )
            .map_err(Into::into)
        })
        .unwrap();
    let extra_val_after: serde_json::Value = serde_json::from_str(&extra_raw_after).unwrap();
    assert_eq!(extra_val_after["customKey"], "preserve-me");

    // 5. F6 list_track_sources (multi-source sibling tracks + version_group_sources)
    let rec_key: String = db
        .read(|c| {
            c.query_row(
                "SELECT recording_key FROM tracks WHERE id = 'trk-1'",
                [],
                |r| r.get(0),
            )
            .map_err(Into::into)
        })
        .unwrap();
    upsert_version_group_source(
        &db,
        "vg-moonlight",
        &rec_key,
        "Moonlight Sonata",
        "Clara Schumann",
        "sk:local:flac",
        Some("trk-1"),
        "local",
        99.0,
        true,
        r#"{"codec":"FLAC","sampleRate":96000,"bitDepth":24}"#,
    )
    .unwrap();
    upsert_version_group_source(
        &db,
        "vg-moonlight",
        &rec_key,
        "Moonlight Sonata",
        "Clara Schumann",
        "sk:ncm:12345",
        None,
        "ncm",
        50.0,
        true,
        r#"{"codec":"MP3","bitrate":320,"duration":340.0}"#,
    )
    .unwrap();

    let sources = list_track_sources(&db, "trk-1").unwrap();
    assert_eq!(sources.len(), 3); // trk-1 (FLAC), trk-1-mp3 (MP3), ncm:12345
    assert!(sources[0].is_current);
    assert!(sources[0].is_preferred);
    assert_eq!(sources[0].track_id, "trk-1");
    assert!(sources.iter().any(|s| s.track_id == "trk-1-mp3"));
    assert!(sources.iter().any(|s| s.provider == "ncm"));
}

fn db_ref(db: &TwilightDb) -> &TwilightDb {
    db
}

#[test]
fn genre_workspace_crud_cycle_guard_merge_unmapped_mapping_and_overrides() {
    let db = TwilightDb::open_in_memory().unwrap();
    seed_builtin_genres(&db).unwrap();

    upsert_tracks(
        &db,
        &[
            TrackInput {
                id: "g-t1".into(),
                title: "Retro Wave".into(),
                artist: "Artist G".into(),
                album: "Neon Album".into(),
                genre: "Synthwave; Vaporwave / Rock".into(),
                file_path: "D:/Music/g1.flac".into(),
                ..Default::default()
            },
            TrackInput {
                id: "g-t2".into(),
                title: "Dream State".into(),
                artist: "Artist G".into(),
                album: "Neon Album".into(),
                genre: "Vaporwave, City Pop".into(),
                file_path: "D:/Music/g2.flac".into(),
                ..Default::default()
            },
        ],
    )
    .unwrap();

    // 1. Unmapped discovery from raw tracks.genre with real occurrence_count
    let unmapped = list_unmapped(&db).unwrap();
    assert!(
        unmapped
            .iter()
            .any(|u| u.normalized == "vaporwave" && u.occurrence_count == 2)
    );
    assert!(
        unmapped
            .iter()
            .any(|u| u.normalized == "synthwave" && u.occurrence_count == 1)
    );
    assert!(
        unmapped
            .iter()
            .any(|u| u.normalized == "city pop" && u.occurrence_count == 1)
    );
    // Built-in "Rock" is NOT unmapped
    assert!(!unmapped.iter().any(|u| u.normalized == "rock"));

    // 2. Create genres + Cycle guard (A -> A and A -> B -> C -> A)
    assert!(create_genre(&db, "   ", "", "", &[]).is_err());
    let rev_before = read_rev(&db, "genres");
    let a = create_genre(&db, "Node A", "Node A", "desc A", &[]).unwrap();
    let b = create_genre(&db, "Node B", "Node B", "desc B", std::slice::from_ref(&a.id)).unwrap();
    let c = create_genre(&db, "Node C", "Node C", "desc C", std::slice::from_ref(&b.id)).unwrap();
    assert!(a.user_modified);
    assert!(read_rev(&db, "genres") > rev_before);

    // Self cycle rejected BEFORE mutating edges
    assert!(matches!(
        update_genre(
            &db,
            &a.id,
            "Node A",
            "Node A",
            "",
            Some(std::slice::from_ref(&a.id))
        ),
        Err(DbError::InvalidArgument(_))
    ));
    assert!(matches!(
        set_genre_parent(&db, &a.id, Some(&a.id)),
        Err(DbError::InvalidArgument(_))
    ));

    // 3-hop cycle A -> B -> C -> A rejected BEFORE mutating edges
    assert!(matches!(
        update_genre(
            &db,
            &a.id,
            "Node A",
            "Node A",
            "",
            Some(std::slice::from_ref(&c.id))
        ),
        Err(DbError::InvalidArgument(_))
    ));
    assert!(matches!(
        set_genre_parent(&db, &a.id, Some(&c.id)),
        Err(DbError::InvalidArgument(_))
    ));
    // Verify edges remain completely intact (C still has parent B, B still has parent A)
    let tree = list_tree(&db).unwrap();
    let node_b = tree.iter().find(|n| n.id == b.id).unwrap();
    assert_eq!(node_b.parent_ids, vec![a.id.clone()]);
    assert_eq!(node_b.child_ids, vec![c.id.clone()]);

    // 3. Map & Ignore aliases + Create-and-map
    let ignored_cp = map_scoped_alias(&db, "local", "City Pop", None, true).unwrap();
    assert!(ignored_cp.ignored);
    let unmapped_after_ignore = list_unmapped(&db).unwrap();
    assert!(
        unmapped_after_ignore
            .iter()
            .any(|u| u.normalized == "city pop" && u.ignored)
    );

    let synth = create_and_map_alias(
        &db,
        "local",
        "Synthwave",
        "合成波",
        "Synthwave",
        Some("genre:electronic"),
    )
    .unwrap();
    assert_eq!(synth.parent_ids, vec!["genre:electronic".to_string()]);
    assert!(
        !list_unmapped(&db)
            .unwrap()
            .iter()
            .any(|u| u.normalized == "synthwave")
    );

    // Descendant resolution: Electronic matches g-t1 (via Synthwave) when include_descendants=true
    let elec_with_desc = resolve_track_ids_for_genre(&db, "genre:electronic", true).unwrap();
    assert_eq!(elec_with_desc, vec!["g-t1"]);
    let elec_no_desc = resolve_track_ids_for_genre(&db, "genre:electronic", false).unwrap();
    assert!(elec_no_desc.is_empty());

    // Map Vaporwave to Synthwave ("Dream State" g-t2 sorts before "Retro Wave" g-t1)
    map_scoped_alias(&db, "local", "Vaporwave", Some(&synth.id), false).unwrap();
    assert_eq!(
        resolve_track_ids_for_genre(&db, &synth.id, false).unwrap(),
        vec!["g-t2", "g-t1"]
    );

    // 4. Evidence & Overrides (source and collection)
    let (ev_t1, sel_t1) = get_target_evidence(&db, "source", "g-t1").unwrap();
    assert!(!ev_t1.is_empty());
    assert!(!sel_t1.overridden);
    assert!(sel_t1.genre_ids.contains(&synth.id));
    assert!(sel_t1.genre_ids.contains(&"genre:rock".to_string()));

    let album_key: String = db
        .read(|c| {
            c.query_row("SELECT album_key FROM tracks WHERE id = 'g-t1'", [], |r| r.get(0))
                .map_err(Into::into)
        })
        .unwrap();
    let (ev_col, sel_col) = get_target_evidence(&db, "collection", &album_key).unwrap();
    assert!(!ev_col.is_empty());
    assert!(!sel_col.overridden);
    assert!(sel_col.genre_ids.contains(&synth.id));
    let col_ov = set_target_override(&db, "collection", &album_key, Some(&["genre:electronic".into()])).unwrap();
    assert!(col_ov.overridden);
    let col_cleared = set_target_override(&db, "collection", &album_key, None).unwrap();
    assert!(!col_cleared.overridden);

    let overridden = set_target_override(&db, "source", "g-t1", Some(&["genre:jazz".into()])).unwrap();
    assert!(overridden.overridden);
    assert_eq!(overridden.genre_ids, vec!["genre:jazz"]);
    // g-t1 now resolves to Jazz and NO LONGER to Rock!
    assert_eq!(
        resolve_track_ids_for_genre(&db, "genre:jazz", false).unwrap(),
        vec!["g-t1"]
    );
    assert!(resolve_track_ids_for_genre(&db, "genre:rock", false).unwrap().is_empty());

    // Clear override -> auto-resolution restored
    let restored = set_target_override(&db, "source", "g-t1", None).unwrap();
    assert!(!restored.overridden);
    assert!(restored.genre_ids.contains(&"genre:rock".to_string()));
    assert_eq!(
        resolve_track_ids_for_genre(&db, "genre:rock", false).unwrap(),
        vec!["g-t1"]
    );

    // Invalid target_kind rejected
    assert!(set_target_override(&db, "artist", "a1", None).is_err());

    // 5. Delete with replacement (delete B replacing with A -> C reparents to A!)
    assert!(delete_genre(&db, &b.id, Some(&b.id)).is_err());
    assert!(delete_genre(&db, &b.id, Some(&a.id)).unwrap());
    let tree_after_del = list_tree(&db).unwrap();
    assert!(!tree_after_del.iter().any(|n| n.id == b.id));
    let node_c = tree_after_del.iter().find(|n| n.id == c.id).unwrap();
    assert_eq!(node_c.parent_ids, vec![a.id.clone()]);

    // 6. Merge genres (merge synth into genre:electronic; rejects self-merge)
    assert!(merge_genres(&db, &synth.id, &synth.id).is_err());
    let merged = merge_genres(&db, &synth.id, "genre:electronic").unwrap();
    assert_eq!(merged.id, "genre:electronic");
    assert!(!list_tree(&db).unwrap().iter().any(|n| n.id == synth.id));
    // Tracks previously tagged Synthwave/Vaporwave now resolve directly to genre:electronic!
    assert_eq!(
        resolve_track_ids_for_genre(&db, "genre:electronic", false).unwrap(),
        vec!["g-t2", "g-t1"]
    );
}

#[test]
fn manual_genre_override_suppresses_entity_links_in_focus_and_genre_store() {
    let db = TwilightDb::open_in_memory().unwrap();
    seed_builtin_genres(&db).unwrap();

    upsert_tracks(
        &db,
        &[TrackInput {
            id: "ov-1".into(),
            file_key: "fk-ov-1".into(),
            source: "local".into(),
            title: "Override Test".into(),
            artist: "Tester".into(),
            album: "Test Album".into(),
            genre: "Rock".into(),
            file_path: "D:/Music/ov1.flac".into(),
            ..Default::default()
        }],
    )
    .unwrap();

    db.write(|tx| {
        tx.execute_batch(
            "INSERT INTO catalog_entities(id, kind, title, artist, identity)
             VALUES ('rec-ov-1', 'recording', 'Override Test', 'Tester', 'source');
             INSERT INTO catalog_sources(id, source_key, provider, track_id, recording_id, release_id, album_key, payload, availability)
             VALUES ('src-ov-1', 'sk-ov-1', 'local', 'ov-1', 'rec-ov-1', NULL, NULL, '{}', 'indexed');
             INSERT INTO music_genre_entity_links(target_key, genre_id, source, updated_at) VALUES
                ('[\"entity\",\"track\",\"ov-1\"]', 'genre:pop', 'user', 100),
                ('[\"entity\",\"recording\",\"rec-ov-1\"]', 'genre:classical', 'external', 100);",
        )?;
        Ok(())
    })
    .unwrap();

    // Before override: raw Rock + 'user' Pop + 'external' Classical all match in Focus and genre_store
    for gid in ["genre:rock", "genre:pop", "genre:classical"] {
        assert_eq!(resolve_track_ids_for_genre(&db, gid, false).unwrap(), vec!["ov-1"]);
        assert_eq!(
            evaluate_focus_track_ids(
                &db,
                &FocusQuery {
                    root: Some(FocusNode::Genre {
                        genre_id: gid.into(),
                    }),
                    ..Default::default()
                },
            )
            .unwrap(),
            vec!["ov-1"]
        );
    }

    // Apply manual override to Jazz -> MUST suppress raw Rock AND both 'user'/'external' entity links
    set_target_override(&db, "source", "ov-1", Some(&["genre:jazz".into()])).unwrap();

    assert_eq!(
        resolve_track_ids_for_genre(&db, "genre:jazz", false).unwrap(),
        vec!["ov-1"]
    );
    assert_eq!(
        evaluate_focus_track_ids(
            &db,
            &FocusQuery {
                root: Some(FocusNode::Genre {
                    genre_id: "genre:jazz".into(),
                }),
                ..Default::default()
            },
        )
        .unwrap(),
        vec!["ov-1"]
    );

    for suppressed in ["genre:rock", "genre:pop", "genre:classical"] {
        assert!(
            resolve_track_ids_for_genre(&db, suppressed, false)
                .unwrap()
                .is_empty(),
            "genre_store must suppress {suppressed} when manual override exists"
        );
        assert!(
            evaluate_focus_track_ids(
                &db,
                &FocusQuery {
                    root: Some(FocusNode::Genre {
                        genre_id: suppressed.into(),
                    }),
                    ..Default::default()
                },
            )
            .unwrap()
            .is_empty(),
            "FocusNode::Genre must suppress {suppressed} when manual override exists"
        );
    }

    // Explicit empty override suppresses ALL genres
    set_target_override(&db, "source", "ov-1", Some(&[])).unwrap();
    for suppressed in ["genre:jazz", "genre:rock", "genre:pop", "genre:classical"] {
        assert!(resolve_track_ids_for_genre(&db, suppressed, false).unwrap().is_empty());
        assert!(
            evaluate_focus_track_ids(
                &db,
                &FocusQuery {
                    root: Some(FocusNode::Genre {
                        genre_id: suppressed.into(),
                    }),
                    ..Default::default()
                },
            )
            .unwrap()
            .is_empty()
        );
    }

    // Clearing override restores raw + entity-linked genres
    set_target_override(&db, "source", "ov-1", None).unwrap();
    for restored in ["genre:rock", "genre:pop", "genre:classical"] {
        assert_eq!(resolve_track_ids_for_genre(&db, restored, false).unwrap(), vec!["ov-1"]);
    }
}

#[test]
fn focus_save_preset_checked_validates_id_json_and_bumps_name_revision() {
    let db = TwilightDb::open_in_memory().unwrap();

    // Empty / whitespace preset id rejected
    assert!(matches!(
        save_preset_checked(&db, "", "Valid Name", "", "{}", 0, false, None),
        Err(DbError::InvalidArgument(_))
    ));
    assert!(matches!(
        save_preset_checked(&db, "   ", "Valid Name", "", "{}", 0, false, None),
        Err(DbError::InvalidArgument(_))
    ));

    // Invalid / empty AST JSON rejected
    assert!(matches!(
        save_preset_checked(&db, "p-bad-json", "Valid Name", "", "", 0, false, None),
        Err(DbError::InvalidArgument(_))
    ));
    assert!(matches!(
        save_preset_checked(&db, "p-bad-json", "Valid Name", "", "{not valid json", 0, false, None),
        Err(DbError::InvalidArgument(_))
    ));

    // Create preset
    let p1 = save_preset_checked(
        &db,
        "p-rev",
        "Alpha Focus",
        "initial",
        r#"{"type":"all","children":[]}"#,
        0,
        false,
        None,
    )
    .unwrap();
    assert_eq!(p1.name_revision, 1);
    assert_eq!(p1.query_revision, 1);

    // Update query/description WITHOUT changing name -> query_revision bumps, name_revision unchanged
    let p2 = save_preset_checked(
        &db,
        "p-rev",
        "Alpha Focus",
        "updated query",
        r#"{"type":"any","children":[]}"#,
        1,
        true,
        Some(1),
    )
    .unwrap();
    assert_eq!(p2.name_revision, 1);
    assert_eq!(p2.query_revision, 2);

    // Update WITH a changed name -> BOTH name_revision and query_revision bump and persist!
    let p3 = save_preset_checked(
        &db,
        "p-rev",
        "Beta Focus",
        "renamed via save",
        r#"{"type":"any","children":[]}"#,
        1,
        true,
        Some(2),
    )
    .unwrap();
    assert_eq!(p3.name_revision, 2);
    assert_eq!(p3.query_revision, 3);

    let persisted = list_presets(&db).unwrap();
    assert_eq!(persisted.len(), 1);
    assert_eq!(persisted[0].name, "Beta Focus");
    assert_eq!(persisted[0].name_revision, 2);
    assert_eq!(persisted[0].query_revision, 3);

    // Stale name_revision rejected by rename_preset because ON CONFLICT updated name_revision
    assert!(matches!(
        rename_preset(&db, "p-rev", "Gamma Focus", 1),
        Err(DbError::StaleRevision {
            expected: 1,
            actual: 2
        })
    ));
    let renamed = rename_preset(&db, "p-rev", "Gamma Focus", 2).unwrap();
    assert_eq!(renamed.name_revision, 3);
}

#[test]
fn list_track_sources_upgrades_canonical_id_guards_empty_recording_key_and_filters_provider() {
    let db = TwilightDb::open_in_memory().unwrap();

    upsert_tracks(
        &db,
        &[
            TrackInput {
                id: "src-trk-1".into(),
                file_key: "fk-src-1".into(),
                source: "local".into(),
                title: "Canonical Song".into(),
                artist: "Artist X".into(),
                album: "Album X".into(),
                codec: "FLAC".into(),
                sample_rate: Some(96_000),
                bits_per_sample: Some(24),
                duration: 210.0,
                file_path: "D:/Music/canonical.flac".into(),
                ..Default::default()
            },
            TrackInput {
                id: "src-trk-empty".into(),
                file_key: "fk-empty".into(),
                source: "local".into(),
                title: "No Rec Key".into(),
                artist: "Artist Y".into(),
                album: "Album Y".into(),
                codec: "MP3".into(),
                duration: 180.0,
                file_path: "D:/Music/empty.mp3".into(),
                ..Default::default()
            },
        ],
    )
    .unwrap();

    // Clear recording_key on src-trk-empty to test empty recording_key guard in Step 3
    db.write(|tx| {
        tx.execute("UPDATE tracks SET recording_key = '' WHERE id = 'src-trk-empty'", [])?;
        tx.execute_batch(
            "INSERT INTO version_groups(group_id, recording_key, primary_source_key, title, artist, updated_at)
             VALUES ('vg-empty-key', '', 'sk:unrelated', 'Unrelated', 'Other', 100);
             INSERT INTO version_group_sources(group_id, source_key, track_id, source, quality_score, is_available, metadata_json, updated_at)
             VALUES ('vg-empty-key', 'sk:unrelated', NULL, 'ncm', 50.0, 1, '{\"codec\":\"MP3\"}', 100);

             INSERT INTO catalog_entities(id, kind, title, artist, identity) VALUES
                ('cat-rec-local', 'recording', 'Canonical Song', 'Artist X', 'source'),
                ('cat-rec-other', 'recording', 'Wrong Provider Song', 'Artist Z', 'source');
             INSERT INTO catalog_sources(id, source_key, provider, track_id, recording_id, release_id, album_key, payload, availability) VALUES
                ('cs-local-1', 'sk:local:canonical', 'local', 'src-trk-1', 'cat-rec-local', NULL, NULL, '{\"codec\":\"FLAC\"}', 'indexed'),
                ('cs-ncm-collision', 'sk:ncm:collision', 'ncm', 'src-trk-1', 'cat-rec-other', NULL, NULL, '{\"codec\":\"MP3\"}', 'indexed'),
                ('cs-ncm-wrong-sib', 'sk:ncm:wrong-sib', 'ncm', 'other-ncm-id', 'cat-rec-other', NULL, NULL, '{\"codec\":\"MP3\",\"title\":\"Should Not Leak\"}', 'indexed');",
        )?;
        Ok(())
    })
    .unwrap();

    // 1. Empty recording_key must NOT join unrelated version_groups with recording_key = ''
    let empty_sources = list_track_sources(&db, "src-trk-empty").unwrap();
    assert_eq!(empty_sources.len(), 1);
    assert_eq!(empty_sources[0].track_id, "src-trk-empty");
    assert!(!empty_sources.iter().any(|s| s.source_id == "sk:unrelated"));

    // 2. Canonical catalog source_id replaces raw file_key, AND wrong-provider binding does NOT leak!
    let cat_sources = list_track_sources(&db, "src-trk-1").unwrap();
    assert_eq!(cat_sources.len(), 1);
    assert_eq!(cat_sources[0].track_id, "src-trk-1");
    assert_eq!(cat_sources[0].source_id, "cs-local-1");
    assert!(!cat_sources.iter().any(|s| s.source_id == "cs-ncm-wrong-sib"));

    // 3. Version group source_key also upgrades raw file_key when present (takes canonical precedence)
    let rec_key: String = db
        .read(|c| {
            c.query_row(
                "SELECT recording_key FROM tracks WHERE id = 'src-trk-1'",
                [],
                |r| r.get(0),
            )
            .map_err(Into::into)
        })
        .unwrap();
    upsert_version_group_source(
        &db,
        "vg-canonical",
        &rec_key,
        "Canonical Song",
        "Artist X",
        "sk:vg:canonical",
        Some("src-trk-1"),
        "local",
        100.0,
        true,
        r#"{"codec":"FLAC","sampleRate":96000,"bitDepth":24}"#,
    )
    .unwrap();
    let vg_sources = list_track_sources(&db, "src-trk-1").unwrap();
    assert_eq!(vg_sources.len(), 1);
    assert_eq!(vg_sources[0].source_id, "sk:vg:canonical");
    assert!(vg_sources[0].is_preferred);
}
