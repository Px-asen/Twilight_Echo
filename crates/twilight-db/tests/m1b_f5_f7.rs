use rusqlite::params;
use twilight_db::{
    DbError, PreferenceState, TwilightDb,
    library::{PhysicalFileInput, TrackInput, get_track_by_id, upsert_physical_files, upsert_tracks},
    music_preferences::{
        self,
        exclusions::{
            add_exclusion, clear_exclusions, list_exclusions, remove_exclusion,
            remove_tracks_from_library,
        },
        get_track_preference, list_preference_items, set_track_preference,
    },
    music_ratings::{
        self, list_rated_items, local_track_detail, set_local_track_rating, set_track_rating,
    },
    music_tags::{
        self, Mutation, assign_tracks_to_tag, create_tag_local, delete_tag_local, list_all_tags,
        list_tags_for_track, list_track_ids_for_tag, list_track_tag_ids_map, merge_tags,
        rename_tag_local, set_tag_color,
    },
    personal::get_playlist_items,
};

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

fn seed_tracks_and_catalog(db: &TwilightDb) {
    upsert_physical_files(
        db,
        &[
            PhysicalFileInput {
                file_key: "fk-1".into(),
                abs_path: r"D:\Music\Rock\Track1.flac".into(),
                size: 1000,
                mtime_ms: 100,
                ..Default::default()
            },
            PhysicalFileInput {
                file_key: "fk-2".into(),
                abs_path: r"D:\Music\Rock\Track2.flac".into(),
                size: 1000,
                mtime_ms: 100,
                ..Default::default()
            },
            PhysicalFileInput {
                file_key: "fk-3".into(),
                abs_path: r"D:\Music\Jazz\Track3.flac".into(),
                size: 1000,
                mtime_ms: 100,
                ..Default::default()
            },
        ],
    )
    .unwrap();

    upsert_tracks(
        db,
        &[
            TrackInput {
                id: "trk-1".into(),
                file_key: "fk-1".into(),
                source: "local".into(),
                title: "Alpha Rock".into(),
                artist: "Band One".into(),
                album: "Album Rock".into(),
                duration: 180.0,
                file_path: r"D:\Music\Rock\Track1.flac".into(),
                cover_ref: Some("cover://rock1.jpg".into()),
                ..Default::default()
            },
            TrackInput {
                id: "trk-2".into(),
                file_key: "fk-2".into(),
                source: "local".into(),
                title: "Beta Rock".into(),
                artist: "Band One".into(),
                album: "Album Rock".into(),
                duration: 200.0,
                file_path: r"D:\Music\Rock\Track2.flac".into(),
                ..Default::default()
            },
            TrackInput {
                id: "trk-3".into(),
                file_key: "fk-3".into(),
                source: "local".into(),
                title: "Gamma Jazz".into(),
                artist: "Quartet Two".into(),
                album: "Album Jazz".into(),
                duration: 240.0,
                file_path: r"D:\Music\Jazz\Track3.flac".into(),
                cover_ref: Some("cover://jazz3.jpg".into()),
                ..Default::default()
            },
        ],
    )
    .unwrap();

    db.write(|tx| {
        tx.execute_batch(
            "INSERT INTO catalog_entities(id, kind, title, artist, identity) VALUES
                ('rec-1', 'recording', 'Alpha Rock', 'Band One', 'source'),
                ('rel-1', 'release', 'Album Rock', 'Band One', 'source'),
                ('rel-2', 'release', 'Album Jazz', 'Quartet Two', 'source');
             INSERT INTO catalog_sources(id, source_key, provider, track_id, recording_id, release_id, album_key, payload, availability) VALUES
                ('src-1', 'sk-1', 'local', 'trk-1', 'rec-1', 'rel-1', 'ak-1', '{}', 'indexed');
             INSERT INTO catalog_memberships(owner, source_id) VALUES ('local', 'src-1');",
        )?;
        Ok(())
    })
    .unwrap();
}

#[test]
fn exclusions_crud_normalization_case_insensitivity_and_revisions() {
    let db = TwilightDb::open_in_memory().unwrap();
    assert!(list_exclusions(&db).unwrap().is_empty());

    assert!(add_exclusion(&db, "   ", "user").is_err());

    let rev0 = read_rev(&db, "library");
    let rec1 = add_exclusion(&db, r"D:\Music\Rock\Track1.flac", "").unwrap();
    assert_eq!(rec1.path, "d:/Music/Rock/Track1.flac");
    assert_eq!(rec1.reason, "user");
    let rev1 = read_rev(&db, "library");
    assert!(rev1 > rev0);

    // Case-insensitive upsert deduplicates existing entry instead of leaving duplicates
    let rec1_dup = add_exclusion(&db, "d:/music/rock/track1.flac/", "manual_remove").unwrap();
    assert_eq!(rec1_dup.path, "d:/music/rock/track1.flac");
    assert_eq!(rec1_dup.reason, "manual_remove");
    assert_eq!(list_exclusions(&db).unwrap().len(), 1);

    let _rec2 = add_exclusion(&db, r"D:\Music\Jazz\", "folder_ignore").unwrap();
    let list = list_exclusions(&db).unwrap();
    assert_eq!(list.len(), 2);

    // Remove by differently cased Windows backslash path
    let rev_before_rem = read_rev(&db, "library");
    assert!(remove_exclusion(&db, r"D:\MUSIC\ROCK\TRACK1.FLAC").unwrap());
    assert!(read_rev(&db, "library") > rev_before_rem);
    assert!(!remove_exclusion(&db, r"D:\Music\Nonexistent.flac").unwrap());
    assert_eq!(list_exclusions(&db).unwrap().len(), 1);

    let rev_before_clear = read_rev(&db, "library");
    assert_eq!(clear_exclusions(&db).unwrap(), 1);
    assert!(read_rev(&db, "library") > rev_before_clear);
    let rev_after_clear = read_rev(&db, "library");
    assert_eq!(clear_exclusions(&db).unwrap(), 0);
    assert_eq!(read_rev(&db, "library"), rev_after_clear);
}

#[test]
fn remove_tracks_from_library_updates_aggregates_cleans_orphans_and_exclusions() {
    let db = TwilightDb::open_in_memory().unwrap();
    seed_tracks_and_catalog(&db);

    // Empty / missing inputs are safe no-ops
    let empty_res = remove_tracks_from_library(&db, &[], true, "user").unwrap();
    assert_eq!(empty_res.removed_count, 0);
    let missing_res =
        remove_tracks_from_library(&db, &["no-such-track".into()], true, "user").unwrap();
    assert_eq!(missing_res.removed_count, 0);

    let rev_before = read_rev(&db, "library");
    let res1 = remove_tracks_from_library(&db, &["trk-1".into()], true, "user_removed").unwrap();
    assert_eq!(res1.removed_count, 1);
    assert_eq!(res1.removed_track_ids, vec!["trk-1"]);
    assert_eq!(res1.excluded_paths, vec!["d:/Music/Rock/Track1.flac"]);
    assert!(read_rev(&db, "library") > rev_before);

    // Track removed, exclusion added, physical file & catalog source cleaned up, Album Rock count = 1
    assert!(get_track_by_id(&db, "trk-1").unwrap().is_none());
    assert!(get_track_by_id(&db, "trk-2").unwrap().is_some());
    assert_eq!(list_exclusions(&db).unwrap().len(), 1);

    db.read(|c| {
        let pf_count: i64 = c.query_row(
            "SELECT count(*) FROM physical_files WHERE file_key = 'fk-1'",
            [],
            |r| r.get(0),
        )?;
        assert_eq!(pf_count, 0);
        let pf2_count: i64 = c.query_row(
            "SELECT count(*) FROM physical_files WHERE file_key = 'fk-2'",
            [],
            |r| r.get(0),
        )?;
        assert_eq!(pf2_count, 1);
        let cs_count: i64 = c.query_row(
            "SELECT count(*) FROM catalog_sources WHERE track_id = 'trk-1'",
            [],
            |r| r.get(0),
        )?;
        assert_eq!(cs_count, 0);
        let album_rock_count: i64 = c.query_row(
            "SELECT track_count FROM albums WHERE title = 'Album Rock'",
            [],
            |r| r.get(0),
        )?;
        assert_eq!(album_rock_count, 1);
        let artist_one_count: i64 = c.query_row(
            "SELECT track_count FROM artists WHERE name = 'Band One'",
            [],
            |r| r.get(0),
        )?;
        assert_eq!(artist_one_count, 1);
        Ok(())
    })
    .unwrap();

    // Removing sole track of Album Jazz prunes album & artist completely; add_to_exclusions=false leaves exclusions unchanged
    let res2 = remove_tracks_from_library(&db, &["trk-3".into()], false, "user").unwrap();
    assert_eq!(res2.removed_count, 1);
    assert!(res2.excluded_paths.is_empty());
    assert_eq!(list_exclusions(&db).unwrap().len(), 1);

    db.read(|c| {
        let jazz_albums: i64 = c.query_row(
            "SELECT count(*) FROM albums WHERE title = 'Album Jazz'",
            [],
            |r| r.get(0),
        )?;
        let jazz_artists: i64 = c.query_row(
            "SELECT count(*) FROM artists WHERE name = 'Quartet Two'",
            [],
            |r| r.get(0),
        )?;
        assert_eq!((jazz_albums, jazz_artists), (0, 0));
        Ok(())
    })
    .unwrap();
}

#[test]
fn personal_tags_local_crud_color_merge_and_cascade_delete() {
    let db = TwilightDb::open_in_memory().unwrap();
    seed_tracks_and_catalog(&db);

    // Reject empty/whitespace names & bad hex colors
    assert!(create_tag_local(&db, "   ", None).is_err());
    assert!(create_tag_local(&db, "Valid", Some("red")).is_err());
    assert!(create_tag_local(&db, "Valid", Some("#12345")).is_err());
    assert!(create_tag_local(&db, "Valid", Some("#GGGGGG")).is_err());

    let t1 = create_tag_local(&db, "  ＮIGHT\u{3000}Drive ", Some("#EF4444")).unwrap();
    assert_eq!(t1.name, "NIGHT Drive");
    assert_eq!(t1.color.as_deref(), Some("#ef4444"));

    // Duplicate normalized name rejected
    assert!(create_tag_local(&db, "night drive", None).is_err());

    // Rename with optimistic revision check
    assert!(matches!(
        rename_tag_local(&db, &t1.id, "Late Night", Some(t1.name_revision + 1)),
        Err(DbError::StaleRevision { .. })
    ));
    let t1_renamed =
        rename_tag_local(&db, &t1.id, "Late Night", Some(t1.name_revision)).unwrap();
    assert_eq!(t1_renamed.name, "Late Night");
    assert!(t1_renamed.name_revision > t1.name_revision);

    // Color update bumps 'tags' revision only when changed
    let tags_rev0 = read_rev(&db, "tags");
    let t1_colored = set_tag_color(&db, &t1.id, Some("#3B82F6")).unwrap();
    assert_eq!(t1_colored.color.as_deref(), Some("#3b82f6"));
    let tags_rev1 = read_rev(&db, "tags");
    assert!(tags_rev1 > tags_rev0);
    let _noop = set_tag_color(&db, &t1.id, Some("#3b82f6")).unwrap();
    assert_eq!(read_rev(&db, "tags"), tags_rev1);
    let cleared = set_tag_color(&db, &t1.id, None).unwrap();
    assert_eq!(cleared.color, None);

    // Mutation::SetColor works through music_tags::apply as well
    let via_mut = music_tags::apply(
        &db,
        "rel-1",
        &Mutation::SetColor {
            id: t1.id.clone(),
            color: Some("#22c55e".into()),
        },
    )
    .unwrap()
    .unwrap();
    assert_eq!(via_mut.color.as_deref(), Some("#22c55e"));

    // Merge tags atomically deduplicates assignments and removes source
    let t2 = create_tag_local(&db, "Chill", Some("#8b5cf6")).unwrap();
    assert!(merge_tags(&db, &t1.id, &t1.id).is_err());

    assign_tracks_to_tag(&db, &t1.id, &["trk-1".into(), "trk-2".into()], true).unwrap();
    assign_tracks_to_tag(&db, &t2.id, &["trk-2".into(), "trk-3".into()], true).unwrap();

    let merged = merge_tags(&db, &t2.id, &t1.id).unwrap();
    assert_eq!(merged.id, t1.id);
    assert_eq!(merged.member_count, 3);
    assert_eq!(list_all_tags(&db).unwrap().len(), 1);
    let merged_tracks = list_track_ids_for_tag(&db, &t1.id).unwrap();
    assert_eq!(merged_tracks, vec!["trk-1", "trk-2", "trk-3"]);

    // Verify 0 orphan assignments for deleted source tag
    let source_orphans: i64 = db
        .read(|c| {
            c.query_row(
                "SELECT count(*) FROM personal_tag_assignments WHERE tag_id = ?1",
                [&t2.id],
                |r| r.get(0),
            )
            .map_err(Into::into)
        })
        .unwrap();
    assert_eq!(source_orphans, 0);

    // Delete cascades all assignments cleanly
    assert!(delete_tag_local(&db, &t1.id).unwrap());
    assert!(!delete_tag_local(&db, &t1.id).unwrap());
    let total_assignments: i64 = db
        .read(|c| {
            c.query_row("SELECT count(*) FROM personal_tag_assignments", [], |r| {
                r.get(0)
            })
            .map_err(Into::into)
        })
        .unwrap();
    assert_eq!(total_assignments, 0);
}

#[test]
fn personal_tags_bulk_assign_hybrid_indexed_and_unindexed_tracks() {
    let db = TwilightDb::open_in_memory().unwrap();
    seed_tracks_and_catalog(&db);

    let tag = create_tag_local(&db, "Focus Mix", Some("#06b6d4")).unwrap();

    // trk-1 is indexed (catalog_sources -> rec-1); trk-2 is unindexed (tracks only)
    let added =
        assign_tracks_to_tag(&db, &tag.id, &["trk-1".into(), "trk-2".into()], true).unwrap();
    assert_eq!(added, 2);
    // Idempotent repeat returns 0 changes
    assert_eq!(
        assign_tracks_to_tag(&db, &tag.id, &["trk-1".into(), "trk-2".into()], true).unwrap(),
        0
    );

    // Verify target_key format stored: recording for trk-1, track for trk-2
    let keys: Vec<String> = db
        .read(|c| {
            let mut st = c.prepare(
                "SELECT target_key FROM personal_tag_assignments WHERE tag_id = ?1 ORDER BY target_key",
            )?;
            Ok(st
                .query_map([&tag.id], |r| r.get(0))?
                .collect::<Result<Vec<_>, _>>()?)
        })
        .unwrap();
    assert_eq!(
        keys,
        vec![
            r#"["entity","recording","rec-1"]"#,
            r#"["entity","track","trk-2"]"#,
        ]
    );

    // Both lookup directions match both indexed and unindexed tracks
    assert_eq!(
        list_track_ids_for_tag(&db, &tag.id).unwrap(),
        vec!["trk-1", "trk-2"]
    );
    assert_eq!(list_tags_for_track(&db, "trk-1").unwrap().len(), 1);
    assert_eq!(list_tags_for_track(&db, "trk-2").unwrap().len(), 1);
    assert!(list_tags_for_track(&db, "trk-3").unwrap().is_empty());

    let map = list_track_tag_ids_map(
        &db,
        &["trk-1".into(), "trk-2".into(), "trk-3".into()],
    )
    .unwrap();
    assert_eq!(map.get("trk-1"), Some(&vec![tag.id.clone()]));
    assert_eq!(map.get("trk-2"), Some(&vec![tag.id.clone()]));
    assert!(!map.contains_key("trk-3"));

    // Unassign both cleanly
    let removed =
        assign_tracks_to_tag(&db, &tag.id, &["trk-1".into(), "trk-2".into()], false).unwrap();
    assert_eq!(removed, 2);
    assert!(list_track_ids_for_tag(&db, &tag.id).unwrap().is_empty());
    assert!(list_tags_for_track(&db, "trk-1").unwrap().is_empty());
    assert!(list_tags_for_track(&db, "trk-2").unwrap().is_empty());
}

#[test]
fn track_ratings_unindexed_fallback_and_list_rated_items() {
    let db = TwilightDb::open_in_memory().unwrap();
    assert_eq!(
        list_rated_items(&db, None, None, "rating_desc", 0, 20).unwrap(),
        (0, Vec::new())
    );

    seed_tracks_and_catalog(&db);

    // Unindexed track trk-2 can be rated via fallback, enforcing bounds & optimistic concurrency
    let detail2 = local_track_detail(&db, "trk-2").unwrap();
    assert_eq!(detail2.kind, "track");
    assert!(detail2.value.is_none());

    assert!(set_local_track_rating(&db, "trk-2", Some(&detail2.token), Some(0), 100).is_err());
    assert!(set_local_track_rating(&db, "trk-2", Some(&detail2.token), Some(11), 100).is_err());
    assert!(set_local_track_rating(&db, "missing-track", None, Some(5), 100).is_err());

    let saved2 = set_track_rating(&db, "trk-2", Some(&detail2.token), Some(6), 100).unwrap();
    assert_eq!(saved2.value.as_ref().unwrap().steps, Some(6));
    assert_eq!(get_track_by_id(&db, "trk-2").unwrap().unwrap().rating_steps, Some(6));

    // Stale token rejected
    assert!(matches!(
        set_track_rating(&db, "trk-2", Some(&detail2.token), Some(8), 110),
        Err(DbError::StaleRevision { .. })
    ));

    // Indexed track trk-1 (recording) rated 10, unindexed trk-3 rated 4, release rel-1 rated 8
    set_track_rating(&db, "trk-1", None, Some(10), 200).unwrap();
    set_track_rating(&db, "trk-3", None, Some(4), 300).unwrap();
    let rel_detail = music_ratings::detail(&db, "rel-1").unwrap();
    music_ratings::set(&db, "rel-1", &rel_detail.token, Some(8), 250).unwrap();

    // Sort rating_desc
    let (total, desc) = list_rated_items(&db, None, None, "rating_desc", 0, 10).unwrap();
    assert_eq!(total, 4);
    assert_eq!(
        desc.iter().map(|i| i.steps).collect::<Vec<_>>(),
        vec![10, 8, 6, 4]
    );
    assert_eq!(desc[0].track_id.as_deref(), Some("trk-1"));
    assert_eq!(desc[0].title, "Alpha Rock");
    assert_eq!(desc[0].cover_url.as_deref(), Some("cover://rock1.jpg"));
    assert_eq!(desc[1].kind, "release");
    assert_eq!(desc[1].track_id, None);

    // Sort rating_asc & updated_desc
    let (_, asc) = list_rated_items(&db, None, None, "rating_asc", 0, 10).unwrap();
    assert_eq!(
        asc.iter().map(|i| i.steps).collect::<Vec<_>>(),
        vec![4, 6, 8, 10]
    );
    let (_, recent) = list_rated_items(&db, None, None, "updated_desc", 0, 10).unwrap();
    assert_eq!(
        recent.iter().map(|i| i.updated_at).collect::<Vec<_>>(),
        vec![300, 250, 200, 100]
    );

    // Min steps + kind filter + paging
    let (hi_total, hi) = list_rated_items(&db, Some(8), None, "rating_desc", 0, 1).unwrap();
    assert_eq!(hi_total, 2);
    assert_eq!(hi.len(), 1);
    assert_eq!(hi[0].steps, 10);

    let (rel_total, rels) =
        list_rated_items(&db, None, Some("release"), "rating_desc", 0, 10).unwrap();
    assert_eq!(rel_total, 1);
    assert_eq!(rels[0].entity_id, "rel-1");

    // Clearing rating excludes tombstone from list_rated_items
    set_track_rating(&db, "trk-3", None, None, 400).unwrap();
    let (after_clear, _) = list_rated_items(&db, None, None, "rating_desc", 0, 10).unwrap();
    assert_eq!(after_clear, 3);
}

#[test]
fn track_preferences_mutual_exclusivity_favorites_playlist_sync_and_browse() {
    let db = TwilightDb::open_in_memory().unwrap();
    assert_eq!(
        list_preference_items(&db, None, None, 0, 20).unwrap(),
        (0, Vec::new())
    );

    seed_tracks_and_catalog(&db);

    assert_eq!(get_track_preference(&db, "trk-1").unwrap(), PreferenceState::None);
    assert!(set_track_preference(&db, "missing-track", PreferenceState::Favorite, 100).is_err());

    // Favorite mirrors tracks.is_favorite and creates/populates pl_favorites atomically
    let fav = set_track_preference(&db, "trk-1", PreferenceState::Favorite, 100).unwrap();
    assert_eq!(fav.state, PreferenceState::Favorite);
    assert_eq!(fav.revision, 1);
    assert_eq!(
        get_track_preference(&db, "trk-1").unwrap(),
        PreferenceState::Favorite
    );
    assert!(get_track_by_id(&db, "trk-1").unwrap().unwrap().is_favorite);
    let fav_items = get_playlist_items(&db, "pl_favorites").unwrap();
    assert_eq!(fav_items.len(), 1);
    assert_eq!(fav_items[0].track_id, "trk-1");

    // Ban is mutually exclusive with Favorite: clears is_favorite and removes from pl_favorites
    let ban = set_track_preference(&db, "trk-1", PreferenceState::Ban, 200).unwrap();
    assert_eq!(ban.state, PreferenceState::Ban);
    assert_eq!(ban.revision, 2);
    assert_eq!(
        get_track_preference(&db, "trk-1").unwrap(),
        PreferenceState::Ban
    );
    assert!(!get_track_by_id(&db, "trk-1").unwrap().unwrap().is_favorite);
    assert!(get_playlist_items(&db, "pl_favorites").unwrap().is_empty());

    // Also favorite trk-2 and ban release rel-1
    set_track_preference(&db, "trk-2", PreferenceState::Favorite, 250).unwrap();
    let rel_pref = music_preferences::detail(&db, "rel-1").unwrap();
    music_preferences::set(&db, "rel-1", &rel_pref.token, PreferenceState::Ban, 300).unwrap();

    // Browse all non-none preferences
    let (total, all) = list_preference_items(&db, None, None, 0, 10).unwrap();
    assert_eq!(total, 3);
    assert_eq!(all[0].entity_id, "rel-1");
    assert_eq!(all[1].track_id.as_deref(), Some("trk-2"));
    assert_eq!(all[2].track_id.as_deref(), Some("trk-1"));

    // State filter & kind filter
    let (fav_total, favs) =
        list_preference_items(&db, Some(PreferenceState::Favorite), None, 0, 10).unwrap();
    assert_eq!(fav_total, 1);
    assert_eq!(favs[0].track_id.as_deref(), Some("trk-2"));

    let (ban_total, _) =
        list_preference_items(&db, Some(PreferenceState::Ban), Some("track"), 0, 10).unwrap();
    assert_eq!(ban_total, 1);

    // Explicitly filtering for None always returns empty
    assert_eq!(
        list_preference_items(&db, Some(PreferenceState::None), None, 0, 10).unwrap(),
        (0, Vec::new())
    );

    // Clearing to None excludes track from browse list
    set_track_preference(&db, "trk-1", PreferenceState::None, 350).unwrap();
    let (after_clear, _) = list_preference_items(&db, None, None, 0, 10).unwrap();
    assert_eq!(after_clear, 2);

    // Ensure preference history recorded all 3 transitions for trk-1
    let hist_count: i64 = db
        .read(|c| {
            c.query_row(
                "SELECT count(*) FROM personal_preference_history WHERE target_key = ?1",
                params![r#"["entity","track","trk-1"]"#],
                |r| r.get(0),
            )
            .map_err(Into::into)
        })
        .unwrap();
    assert_eq!(hist_count, 3);
}

#[test]
fn kind_filter_recording_and_track_match_both_while_other_kinds_stay_strict() {
    let db = TwilightDb::open_in_memory().unwrap();
    seed_tracks_and_catalog(&db);

    // Rate indexed trk-1 ("recording"), unindexed trk-2 ("track"), release rel-1, plus artist & work
    set_track_rating(&db, "trk-1", None, Some(10), 100).unwrap();
    set_track_rating(&db, "trk-2", None, Some(6), 110).unwrap();
    let rel_detail = music_ratings::detail(&db, "rel-1").unwrap();
    music_ratings::set(&db, "rel-1", &rel_detail.token, Some(8), 120).unwrap();

    db.write(|tx| {
        tx.execute_batch(
            "INSERT INTO catalog_entities(id, kind, title, artist, identity) VALUES
                ('art-1', 'artist', 'Band One', 'Band One', 'source'),
                ('wrk-1', 'work', 'Opus 1', 'Band One', 'source');
             INSERT INTO personal_rating_values(target_key, steps, updated_at, revision) VALUES
                ('[\"entity\",\"artist\",\"art-1\"]', 7, 130, 1),
                ('[\"entity\",\"work\",\"wrk-1\"]', 9, 140, 1);
             INSERT INTO personal_preference_values(target_key, state, updated_at, revision) VALUES
                ('[\"entity\",\"artist\",\"art-1\"]', 'favorite', 230, 1),
                ('[\"entity\",\"work\",\"wrk-1\"]', 'ban', 240, 1);",
        )?;
        Ok(())
    })
    .unwrap();

    // Ratings: "recording" (case-insensitive) and "track" both return trk-1 (recording) + trk-2 (track)
    let (rec_total, rec_items) =
        list_rated_items(&db, None, Some("recording"), "rating_desc", 0, 20).unwrap();
    assert_eq!(rec_total, 2);
    let rec_tids: Vec<&str> = rec_items
        .iter()
        .filter_map(|i| i.track_id.as_deref())
        .collect();
    assert_eq!(rec_tids, vec!["trk-1", "trk-2"]);

    let (rec_upper_total, _) =
        list_rated_items(&db, None, Some("RECORDING"), "rating_desc", 0, 20).unwrap();
    assert_eq!(rec_upper_total, 2);

    let (trk_total, trk_items) =
        list_rated_items(&db, None, Some("Track"), "rating_desc", 0, 20).unwrap();
    assert_eq!(trk_total, 2);
    assert_eq!(trk_items, rec_items);

    // Other kinds stay strictly matched
    let (rel_total, rels) =
        list_rated_items(&db, None, Some("release"), "rating_desc", 0, 20).unwrap();
    assert_eq!(rel_total, 1);
    assert_eq!(rels[0].entity_id, "rel-1");
    let (art_total, arts) =
        list_rated_items(&db, None, Some("artist"), "rating_desc", 0, 20).unwrap();
    assert_eq!(art_total, 1);
    assert_eq!(arts[0].entity_id, "art-1");
    let (wrk_total, wrks) =
        list_rated_items(&db, None, Some("work"), "rating_desc", 0, 20).unwrap();
    assert_eq!(wrk_total, 1);
    assert_eq!(wrks[0].entity_id, "wrk-1");

    // Preferences: set indexed trk-1 + unindexed trk-2 + release rel-1
    set_track_preference(&db, "trk-1", PreferenceState::Favorite, 200).unwrap();
    set_track_preference(&db, "trk-2", PreferenceState::Favorite, 210).unwrap();
    let rel_pref = music_preferences::detail(&db, "rel-1").unwrap();
    music_preferences::set(&db, "rel-1", &rel_pref.token, PreferenceState::Ban, 220).unwrap();

    let (pref_rec_total, pref_rec) =
        list_preference_items(&db, None, Some("recording"), 0, 20).unwrap();
    assert_eq!(pref_rec_total, 2);
    let pref_tids: Vec<&str> = pref_rec
        .iter()
        .filter_map(|i| i.track_id.as_deref())
        .collect();
    assert_eq!(pref_tids, vec!["trk-2", "trk-1"]);

    let (pref_trk_total, pref_trk) =
        list_preference_items(&db, None, Some("TRACK"), 0, 20).unwrap();
    assert_eq!(pref_trk_total, 2);
    assert_eq!(pref_trk, pref_rec);

    // Strict matching for release / artist / work preferences
    let (pref_rel_total, pref_rels) =
        list_preference_items(&db, None, Some("release"), 0, 20).unwrap();
    assert_eq!(pref_rel_total, 1);
    assert_eq!(pref_rels[0].entity_id, "rel-1");

    let (pref_art_total, pref_arts) =
        list_preference_items(&db, None, Some("artist"), 0, 20).unwrap();
    assert_eq!(pref_art_total, 1);
    assert_eq!(pref_arts[0].entity_id, "art-1");

    let (pref_wrk_total, pref_wrks) =
        list_preference_items(&db, None, Some("work"), 0, 20).unwrap();
    assert_eq!(pref_wrk_total, 1);
    assert_eq!(pref_wrks[0].entity_id, "wrk-1");
}

#[test]
fn set_track_preference_reconciles_catalog_recording_for_eligibility_and_focus() {
    use twilight_db::{
        focus_store::{FocusNode, FocusQuery, evaluate_focus_query, evaluate_focus_track_ids},
        music_preferences::automatic_eligibility_for_local_ids,
        music_search::track_data,
        playlist_migration::source_key,
    };

    let db = TwilightDb::open_in_memory().unwrap();
    seed_tracks_and_catalog(&db);

    // Compute exact canonical source_keys expected by frozen `eligibility.rs` and wire:
    // - trk-1 -> entity recording `rec-1`
    // - trk-2 -> identity-linked recording `rec-2` -> `ident-rec-2`
    // - trk-3 -> recording_key fallback present in `catalog_entities` (no catalog_sources row)
    let trk1_rec = get_track_by_id(&db, "trk-1").unwrap().unwrap();
    let trk2_rec = get_track_by_id(&db, "trk-2").unwrap().unwrap();
    let trk3_rec = get_track_by_id(&db, "trk-3").unwrap().unwrap();
    let (sk1, sk2) = db
        .read(|c| {
            Ok((
                source_key(&track_data(c, &trk1_rec)?)?,
                source_key(&track_data(c, &trk2_rec)?)?,
            ))
        })
        .unwrap();

    db.write(|tx| {
        tx.execute(
            "UPDATE catalog_sources SET source_key = ?1 WHERE id = 'src-1'",
            params![sk1],
        )?;
        tx.execute(
            "INSERT INTO catalog_entities(id, kind, title, artist, identity) VALUES
                ('rec-2', 'recording', 'Beta Rock', 'Band One', 'source'),
                (?1, 'recording', 'Gamma Jazz', 'Quartet Two', 'source')",
            params![trk3_rec.recording_key],
        )?;
        tx.execute(
            "INSERT INTO catalog_sources(id, source_key, provider, track_id, recording_id, release_id, album_key, payload, availability)
             VALUES ('src-2', ?1, 'local', 'trk-2', 'rec-2', 'rel-1', 'ak-1', '{}', 'indexed')",
            params![sk2],
        )?;
        tx.execute(
            "INSERT INTO identity_targets(id, provider, kind, external_id, name)
             VALUES ('ident-rec-2', 'musicbrainz', 'recording', 'mbid-rec-2', 'Beta Rock Identity')",
            [],
        )?;
        tx.execute(
            "INSERT INTO metadata_identity_links(id, entity_id, kind, revision, target_id, state)
             VALUES ('link-rec-2', 'rec-2', 'recording', 1, 'ident-rec-2', 'confirmed')",
            [],
        )?;
        Ok(())
    })
    .unwrap();

    // Initially eligible for automatic playback
    let init_elig = db
        .read(|c| automatic_eligibility_for_local_ids(c, &["trk-1".into(), "trk-2".into()]))
        .unwrap();
    assert_eq!(init_elig, vec![true, true]);

    // Favorite trk-1 -> eligible, appears in Focus Favorite, NOT in Focus Ban
    set_track_preference(&db, "trk-1", PreferenceState::Favorite, 100).unwrap();
    assert_eq!(
        db.read(|c| automatic_eligibility_for_local_ids(c, &["trk-1".into()]))
            .unwrap(),
        vec![true]
    );
    let fav_ids = evaluate_focus_track_ids(
        &db,
        &FocusQuery {
            root: Some(FocusNode::Preference {
                state: "favorite".into(),
            }),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(fav_ids, vec!["trk-1"]);

    // Ban trk-1 (entity recording) and trk-2 (identity recording) -> BOTH ineligible & cleared from Focus Favorite!
    set_track_preference(&db, "trk-1", PreferenceState::Ban, 200).unwrap();
    set_track_preference(&db, "trk-2", PreferenceState::Ban, 210).unwrap();
    let after_ban_elig = db
        .read(|c| automatic_eligibility_for_local_ids(c, &["trk-1".into(), "trk-2".into()]))
        .unwrap();
    assert_eq!(after_ban_elig, vec![false, false]);

    let fav_after_ban = evaluate_focus_track_ids(
        &db,
        &FocusQuery {
            root: Some(FocusNode::Preference {
                state: "favorite".into(),
            }),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(fav_after_ban.is_empty());

    let ban_after_ban = evaluate_focus_track_ids(
        &db,
        &FocusQuery {
            root: Some(FocusNode::Preference {
                state: "ban".into(),
            }),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(ban_after_ban, vec!["trk-1", "trk-2"]);

    // Deduplicated browse list shows each banned track once (not duplicated for track+recording)
    let (ban_browse_total, _) =
        list_preference_items(&db, Some(PreferenceState::Ban), Some("recording"), 0, 20).unwrap();
    assert_eq!(ban_browse_total, 2);

    // Clear trk-1 to None -> immediately eligible again and neutral in Focus
    set_track_preference(&db, "trk-1", PreferenceState::None, 300).unwrap();
    assert_eq!(
        db.read(|c| automatic_eligibility_for_local_ids(c, &["trk-1".into()]))
            .unwrap(),
        vec![true]
    );
    let ban_after_clear = evaluate_focus_track_ids(
        &db,
        &FocusQuery {
            root: Some(FocusNode::Preference {
                state: "ban".into(),
            }),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(ban_after_clear, vec!["trk-2"]);

    // Fallback: trk-3 has recording_key in catalog_entities -> recording key is also synchronized
    set_track_preference(&db, "trk-3", PreferenceState::Ban, 400).unwrap();
    let rec3_state: String = db
        .read(|c| {
            c.query_row(
                "SELECT state FROM personal_preference_values WHERE target_key = ?1",
                params![twilight_db::personal::build_target_key(
                    "entity",
                    "recording",
                    &trk3_rec.recording_key
                )],
                |r| r.get(0),
            )
            .map_err(Into::into)
        })
        .unwrap();
    assert_eq!(rec3_state, "ban");

    // Legacy mismatch guard in Focus IS_FAVORITE_SQL:
    // Even if an older recording-level 'favorite' row exists alongside an explicit track-level 'ban'
    // or 'none' row, Focus must NEVER treat the track as favorite.
    db.write(|tx| {
        tx.execute(
            "INSERT INTO personal_preference_values(target_key, state, updated_at, revision)
             VALUES (?1, 'favorite', 50, 1)
             ON CONFLICT(target_key) DO UPDATE SET state = 'favorite', updated_at = 50",
            params![r#"["entity","recording","rec-1"]"#],
        )?;
        tx.execute(
            "INSERT INTO personal_preference_values(target_key, state, updated_at, revision)
             VALUES (?1, 'none', 500, 10)
             ON CONFLICT(target_key) DO UPDATE SET state = 'none', updated_at = 500",
            params![r#"["entity","track","trk-1"]"#],
        )?;
        Ok(())
    })
    .unwrap();
    let page = evaluate_focus_query(&db, &FocusQuery::default()).unwrap();
    let trk1_item = page.items.iter().find(|i| i.id == "trk-1").unwrap();
    assert!(!trk1_item.is_favorite);
    let fav_with_stale_rec = evaluate_focus_track_ids(
        &db,
        &FocusQuery {
            root: Some(FocusNode::Preference {
                state: "favorite".into(),
            }),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(!fav_with_stale_rec.contains(&"trk-1".to_string()));
}
