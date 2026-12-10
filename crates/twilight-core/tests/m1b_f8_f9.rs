use twilight_core::exploration::{
    CANONICAL_CREDIT_ROLES, ExplorationKind, ExplorationRelationKind, ExplorationService,
    credit_role_label, normalize_credit_role,
};
use twilight_core::focus::{FocusNode, FocusQuery, FocusService, FocusSortField};
use twilight_core::genres::GenresService;
use twilight_db::TwilightDb;
use twilight_db::library::{TrackInput, upsert_tracks};

#[test]
fn core_services_wrap_focus_exploration_credits_sources_and_genres() {
    let db = TwilightDb::open_in_memory().unwrap();
    let focus = FocusService::new(db.clone());
    let exploration = ExplorationService::new(db.clone());
    let genres = GenresService::new(db.clone());

    genres.seed_builtins().unwrap();

    upsert_tracks(
        &db,
        &[
            TrackInput {
                id: "core-t1".into(),
                file_key: "fk-core-1".into(),
                source: "local".into(),
                title: "Starlight".into(),
                artist: "Aurora".into(),
                album: "Dawn".into(),
                genre: "DreamPop".into(),
                year: Some(2023),
                codec: "FLAC".into(),
                sample_rate: Some(48_000),
                bits_per_sample: Some(24),
                duration: 240.0,
                is_lossless: true,
                is_favorite: true,
                rating_steps: Some(9),
                file_path: "D:/Music/starlight.flac".into(),
                ..Default::default()
            },
            TrackInput {
                id: "core-t2".into(),
                file_key: "fk-core-2".into(),
                source: "local".into(),
                title: "Afterglow".into(),
                artist: "Aurora".into(),
                album: "Dawn".into(),
                genre: "Ambient".into(),
                year: Some(2021),
                codec: "WAV".into(),
                sample_rate: Some(44_100),
                bits_per_sample: Some(16),
                duration: 180.0,
                is_lossless: true,
                is_favorite: false,
                rating_steps: Some(5),
                file_path: "D:/Music/afterglow.wav".into(),
                ..Default::default()
            },
        ],
    )
    .unwrap();

    // GenresService end-to-end
    let unmapped = genres.unmapped().unwrap();
    assert!(unmapped.iter().any(|u| u.normalized == "dreampop"));

    let dream = genres
        .create_and_map_alias(
            "local",
            "DreamPop",
            "梦幻流行",
            "Dream Pop",
            Some("genre:pop"),
        )
        .unwrap();
    assert_eq!(dream.parent_ids, vec!["genre:pop"]);
    assert!(genres.set_genre_parent("genre:pop", Some(&dream.id)).is_err());

    let pop_tracks = genres.resolve_track_ids_for_genre("genre:pop", true).unwrap();
    assert_eq!(pop_tracks, vec!["core-t1"]);

    let (ev, sel) = genres.get_target_evidence("source", "core-t1").unwrap();
    assert!(!ev.is_empty());
    assert!(!sel.overridden);
    let ov = genres
        .set_target_override("source", "core-t1", Some(&["genre:ambient".into()]))
        .unwrap();
    assert!(ov.overridden);
    assert_eq!(
        genres
            .resolve_track_ids_for_genre("genre:ambient", false)
            .unwrap()
            .len(),
        2
    );
    let cleared = genres
        .set_target_override("source", "core-t1", None)
        .unwrap();
    assert!(!cleared.overridden);

    let extra = genres
        .create_genre("Shoegaze", "Shoegaze", "fuzzy", std::slice::from_ref(&dream.id))
        .unwrap();
    let updated = genres
        .update_genre(&extra.id, "Shoegaze Rock", "Shoegaze", "updated", None)
        .unwrap();
    assert_eq!(updated.name, "Shoegaze Rock");
    let merged = genres.merge_genres(&extra.id, &dream.id).unwrap();
    assert_eq!(merged.id, dream.id);
    assert!(genres.delete_genre(&dream.id, Some("genre:pop")).unwrap());

    // FocusService end-to-end
    let q = FocusQuery {
        root: Some(FocusNode::All {
            children: vec![
                FocusNode::Genre {
                    genre_id: "genre:pop".into(),
                },
                FocusNode::Rating {
                    min_steps: Some(8),
                    max_steps: None,
                },
            ],
        }),
        sort: FocusSortField::Rating,
        sort_desc: true,
        ..Default::default()
    };
    let page = focus.query(&q).unwrap();
    assert_eq!(page.total, 1);
    assert_eq!(page.items[0].id, "core-t1");
    assert_eq!(focus.matching_track_ids(&q).unwrap(), vec!["core-t1"]);

    let facets = focus.facets(&FocusQuery::default()).unwrap();
    assert!(facets.providers.iter().any(|b| b.key == "local" && b.count == 2));
    focus
        .record_history(None, r#"{"type":"all","children":[]}"#)
        .unwrap();

    // ExplorationService + Credits + TrackSourcePicker end-to-end
    assert!(exploration.state().unwrap().ready);
    assert_eq!(CANONICAL_CREDIT_ROLES.len(), 12);
    assert_eq!(normalize_credit_role("primary"), "primary_artist");
    assert_eq!(credit_role_label("composer"), "作曲");

    let artists = exploration
        .query_entities(Some(ExplorationKind::Artist), "aurora", true, 0, 10)
        .unwrap();
    assert_eq!(artists.total, 1);
    let aurora_id = artists.items[0].entity.id.clone();

    let detail = exploration.get_detail(&aurora_id).unwrap();
    assert!(detail.item.is_some());
    assert!(detail.relations.len() >= 2);

    let rels = exploration
        .list_relations(
            &aurora_id,
            "outgoing",
            Some(ExplorationRelationKind::Credits),
            None,
            0,
            10,
        )
        .unwrap();
    assert_eq!(rels.total, 2);

    let part = exploration.list_participation(&aurora_id, 0, 10).unwrap();
    assert!(part.total >= 2);

    let perf = exploration
        .save_performance(
            "work:starlight",
            None,
            "Acoustic Session",
            &["recording:core-t1".into()],
        )
        .unwrap();
    assert!(exploration.delete_performance(&perf.entity.id).unwrap());

    let credit = exploration
        .save_track_credit("core-t1", "producer", "Brian Eno", &["ambient synth".into()])
        .unwrap();
    assert_eq!(credit.role, "producer");
    let credits = exploration.list_track_credits("core-t1").unwrap();
    assert!(credits.iter().any(|c| c.person_name == "Brian Eno"));
    assert!(
        exploration
            .delete_track_credit("core-t1", credit.ord, "producer")
            .unwrap()
    );

    let sources = exploration.list_track_sources("core-t1").unwrap();
    assert_eq!(sources.len(), 1);
    assert!(sources[0].is_current);
    assert_eq!(sources[0].codec, "FLAC");
}
