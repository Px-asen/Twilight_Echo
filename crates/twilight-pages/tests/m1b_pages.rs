use std::sync::{Arc, Mutex};
use twilight_pages::local_pages::exploration::{
    EXPLORATION_KINDS, EXPLORATION_ROLES, exploration_kind_label, exploration_role_label,
};
use twilight_pages::local_pages::focus::{
    CurationExplorationDetail, CurationExplorationItem, CurationExplorationRelation,
    CurationFocusPresetItem, CurationFolderItem, CurationGenreNode, CurationGenreUnmapped,
    CurationPreferenceItem, CurationRatedItem, CurationTagItem, CurationVersionGroupItem,
    FOCUS_RULE_KINDS, FocusRuleDraft, default_op_for_focus_kind, focus_combinator_label,
    focus_rule_kind_label, focus_sort_label, next_focus_combinator, next_focus_rule_kind,
    next_focus_sort, next_op_for_focus_kind,
};
use twilight_pages::local_pages::song_list::{
    AZ_INDEX_BUCKETS, az_bucket_audit_id, compute_letter_counts, curation_kind_matches,
    initial_letter_bucket,
};
use twilight_pages::local_pages::tags::{
    TAG_COLOR_SWATCHES, next_tag_swatch_color, parse_tag_hex_color,
};
use twilight_pages::local_pages::{
    CurationAction, CurationModel, LibraryDetailSection, LocalPageRoute, LocalPagesAction,
    LocalPagesActions, LocalPagesView, LocalPagesViewModel, SongListDisplayMode,
};

#[test]
fn curation_model_defaults_partial_deserialize_and_full_serde_roundtrip() {
    // 1. Default model stays empty/safe with sensible effective fallbacks.
    let def = CurationModel::default();
    assert_eq!(def.active_focus_preset_id, None);
    assert_eq!(def.focus_total, 0);
    assert_eq!(def.tags_count, 0);
    assert_eq!(def.genres_count, 0);
    assert_eq!(def.status_notice, None);
    assert_eq!(def.effective_focus_combinator(), "all");
    assert_eq!(def.effective_focus_sort(), "relevance");
    assert_eq!(def.effective_rated_kind_filter(), "all");
    assert_eq!(def.effective_rated_sort(), "rating_desc");
    assert_eq!(def.effective_preference_state_filter(), "all");
    assert_eq!(def.effective_preference_kind_filter(), "all");
    assert_eq!(def.effective_exploration_kind(), "all");
    assert_eq!(def.effective_exploration_direction(), "both");
    assert_eq!(def.effective_exploration_role(), "all");
    assert_eq!(def.effective_versions_scope(), "tracks");

    // 2. Legacy 5-field JSON deserializes cleanly via #[serde(default)].
    let legacy_json = r#"{
        "activeFocusPresetId": "preset-1",
        "focusTotal": 42,
        "tagsCount": 5,
        "genresCount": 9,
        "statusNotice": "ok"
    }"#;
    let from_legacy: CurationModel =
        serde_json::from_str(legacy_json).expect("legacy CurationModel JSON must deserialize");
    assert_eq!(
        from_legacy.active_focus_preset_id.as_deref(),
        Some("preset-1")
    );
    assert_eq!(from_legacy.focus_total, 42);
    assert_eq!(from_legacy.tags_count, 5);
    assert_eq!(from_legacy.genres_count, 9);
    assert_eq!(from_legacy.status_notice.as_deref(), Some("ok"));
    assert!(from_legacy.folders.is_empty());
    assert!(from_legacy.focus_rules.is_empty());
    assert!(from_legacy.legacy_focus_ast.is_none());
    assert!(!from_legacy.legacy_focus_editable);
    assert!(from_legacy.original_focus_query.is_none());
    assert!(from_legacy.original_focus_page.is_null());
    assert!(!from_legacy.original_focus_loading);

    // 3. Full M1b populated model roundtrips losslessly with Eq.
    let populated = CurationModel {
        legacy_focus_ast: Some(serde_json::json!({"type":"all","children":[]})),
        legacy_focus_editable: true,
        original_focus_query: None,
        original_focus_page: serde_json::Value::Null,
        original_focus_loading: false,
        active_focus_preset_id: Some("p-night".into()),
        focus_total: 12,
        tags_count: 2,
        genres_count: 3,
        status_notice: Some("已更新".into()),
        folders: vec![
            CurationFolderItem {
                path: "/music/FolderRock".into(),
                name: "FolderRock".into(),
                track_count: 14,
                duration_ms: 3_600_000,
                cover_url: Some("cover://rock".into()),
            },
            CurationFolderItem {
                path: "/music/FolderJazz".into(),
                name: "FolderJazz".into(),
                track_count: 8,
                duration_ms: 1_800_000,
                cover_url: None,
            },
        ],
        active_folder: Some("/music/FolderRock".into()),
        folder_view: twilight_core::twilight_db::album_view::AlbumViewState::catalog_default(),
        folder_duration_ms: 154000,
        active_letter: Some('Z'),
        letter_counts: compute_letter_counts(["Alpha", "周杰伦", "1999"]),
        active_tag_filter_id: Some("tag-1".into()),
        track_tag_map: vec![("t1".into(), vec!["tag-1".into(), "tag-2".into()])],
        tags: vec![
            CurationTagItem {
                id: "tag-1".into(),
                name: "深夜".into(),
                color: Some("#3b82f6".into()),
                member_count: 6,
                name_revision: 2,
                members_revision: 4,
            },
            CurationTagItem {
                id: "tag-2".into(),
                name: "纯音乐".into(),
                color: None,
                member_count: 3,
                name_revision: 1,
                members_revision: 1,
            },
        ],
        tag_create_name: "新标签".into(),
        tag_create_color: Some("#ef4444".into()),
        tag_rename_id: Some("tag-2".into()),
        tag_rename_name: "器乐".into(),
        tag_delete_confirm_id: None,
        tag_merge_source_id: Some("tag-2".into()),
        rated_items: vec![CurationRatedItem {
            target_key: "entity:recording:t1".into(),
            entity_id: "t1".into(),
            track_id: Some("t1".into()),
            kind: "recording".into(),
            title: "Nocturne".into(),
            artist: "Chopin".into(),
            album: "Complete Nocturnes".into(),
            cover_url: None,
            steps: 9,
            updated_at: 1_700_000_000,
        }],
        rated_min_steps: Some(8),
        rated_kind_filter: "recording".into(),
        rated_sort: "rating_desc".into(),
        preference_items: vec![CurationPreferenceItem {
            target_key: "entity:recording:t2".into(),
            entity_id: "t2".into(),
            track_id: Some("t2".into()),
            kind: "recording".into(),
            title: "Skip Me".into(),
            artist: "Various".into(),
            album: "Mix".into(),
            cover_url: None,
            state: "ban".into(),
            updated_at: 1_700_000_100,
        }],
        preference_state_filter: "ban".into(),
        preference_kind_filter: "recording".into(),
        focus_combinator: "all".into(),
        focus_rules: vec![
            FocusRuleDraft {
                id: 1,
                group_combinator: None,
                negated: false,
                kind: "rating".into(),
                op: "gte".into(),
                value: "8".into(),
                value2: String::new(),
            },
            FocusRuleDraft {
                id: 2,
                group_combinator: Some("any".into()),
                negated: true,
                kind: "year".into(),
                op: "between".into(),
                value: "1990".into(),
                value2: "2020".into(),
            },
        ],
        focus_sort: "rating".into(),
        focus_sort_desc: true,
        focus_random_seed: "seed-42".into(),
        focus_facets_genres: vec![("g-rock".into(), "Rock".into(), 10)],
        focus_facets_tags: vec![("tag-1".into(), "深夜".into(), 6)],
        focus_facets_providers: vec![("local".into(), "本地".into(), 20)],
        focus_facets_years: vec![("2024".into(), "2024".into(), 4)],
        focus_presets: vec![CurationFocusPresetItem {
            id: "p-night".into(),
            name: "高分深夜".into(),
            description: "4星以上".into(),
            ast_json: r#"{"type":"all","children":[]}"#.into(),
            is_pinned: true,
            name_revision: 1,
            query_revision: 3,
        }],
        focus_preset_name_draft: "新建查询".into(),
        focus_error: None,
        focus_active: true,
        exploration_query: "Chopin".into(),
        exploration_kind: "artist".into(),
        exploration_library_only: true,
        exploration_results: vec![CurationExplorationItem {
            id: "art-chopin".into(),
            kind: "artist".into(),
            title: "Frédéric Chopin".into(),
            subtitle: "Composer".into(),
            in_library: true,
            source_count: 5,
        }],
        exploration_selected: Some(CurationExplorationDetail {
            id: "work-op9".into(),
            kind: "work".into(),
            title: "Nocturnes, Op. 9".into(),
            subtitle: "1832".into(),
            references: vec![("MusicBrainz".into(), "mbid-123".into())],
            relations: vec![CurationExplorationRelation {
                id: "rel-1".into(),
                relation_kind: "credit".into(),
                direction: "incoming".into(),
                role: "composer".into(),
                raw_role: "composer".into(),
                target_id: "art-chopin".into(),
                target_kind: "artist".into(),
                target_title: "Frédéric Chopin".into(),
                target_subtitle: "Romantic".into(),
                attributes: vec!["piano".into()],
                provider: "MusicBrainz".into(),
            }],
            participation: vec![CurationExplorationItem {
                id: "rec-1".into(),
                kind: "recording".into(),
                title: "Op. 9 No. 2".into(),
                subtitle: "Rubinstein".into(),
                in_library: true,
                source_count: 2,
            }],
            truncated: true,
        }),
        exploration_history: vec!["art-chopin".into()],
        exploration_relation_direction: "incoming".into(),
        exploration_relation_role: "composer".into(),
        exploration_perf_title_draft: "1965 Studio".into(),
        genre_workspace_open: true,
        genre_nodes: vec![CurationGenreNode {
            id: "g-elec".into(),
            slug: "electronic".into(),
            name: "电子".into(),
            name_en: "Electronic".into(),
            is_builtin: true,
            description: "Electronic music".into(),
            parent_ids: vec![],
            child_ids: vec!["g-synth".into()],
            track_count: 15,
            user_modified: false,
        }],
        genre_unmapped: vec![CurationGenreUnmapped {
            provider: "local".into(),
            normalized: "dreamwave".into(),
            raw_value: "Dreamwave".into(),
            ignored: false,
            occurrence_count: 3,
        }],
        genre_selected_id: Some("g-elec".into()),
        genre_new_name: "蒸汽波".into(),
        genre_new_name_en: "Vaporwave".into(),
        genre_new_parent_id: Some("g-elec".into()),
        genre_override_target_id: Some("t1".into()),
        genre_override_target_title: "Nocturne".into(),
        genre_override_evidence: vec![("source".into(), "local".into(), "Classical".into())],
        genre_override_selected_ids: vec!["g-elec".into()],
        genre_override_is_manual: true,
        genre_error: Some("检测到循环父级关系，已拒绝更改".into()),
        versions_scope: "albums".into(),
        versions_groups: vec![CurationVersionGroupItem {
            key: "vg-1".into(),
            title: "Nocturnes".into(),
            subtitle: "Chopin".into(),
            version_label: "Hi-Res 96kHz".into(),
            source_count: 2,
            providers: vec!["local".into(), "ncm".into()],
            is_preferred: true,
        }],
    };

    let json = serde_json::to_string(&populated).expect("serialize full CurationModel");
    let decoded: CurationModel =
        serde_json::from_str(&json).expect("deserialize full CurationModel");
    assert_eq!(decoded, populated);

    let loading = CurationModel {
        original_focus_query: Some(serde_json::json!({"version":1,"entity":"recording"})),
        original_focus_page: serde_json::json!({"total":51,"offset":0,"items":[]}),
        original_focus_loading: true,
        ..Default::default()
    };
    let value = serde_json::to_value(&loading).unwrap();
    assert_eq!(serde_json::from_value::<CurationModel>(value).unwrap(), loading);
}

#[test]
fn az_bucketing_covers_ascii_pinyin_digits_symbols_and_27_buckets() {
    assert_eq!(AZ_INDEX_BUCKETS.len(), 27);
    assert_eq!(AZ_INDEX_BUCKETS[0], 'A');
    assert_eq!(AZ_INDEX_BUCKETS[25], 'Z');
    assert_eq!(AZ_INDEX_BUCKETS[26], '#');

    assert_eq!(initial_letter_bucket("Ambient"), 'A');
    assert_eq!(initial_letter_bucket("bohemian"), 'B');
    assert_eq!(initial_letter_bucket("  zelda"), 'Z');
    assert_eq!(initial_letter_bucket("周杰伦"), 'Z');
    assert_eq!(initial_letter_bucket("阿桑"), 'A');
    assert_eq!(initial_letter_bucket("2046"), '#');
    assert_eq!(initial_letter_bucket("@unknown"), '#');
    assert_eq!(initial_letter_bucket(""), '#');

    assert_eq!(az_bucket_audit_id('A'), "sl-az-A");
    assert_eq!(az_bucket_audit_id('Z'), "sl-az-Z");
    assert_eq!(az_bucket_audit_id('#'), "sl-az-hash");

    let counts = compute_letter_counts(["Alpha", "aurora", "周杰伦", "Zero", "1999", "!boom"]);
    assert_eq!(counts.len(), 27);
    let get = |ch: char| counts.iter().find(|(c, _)| *c == ch).map(|(_, n)| *n);
    assert_eq!(get('A'), Some(2));
    assert_eq!(get('Z'), Some(2));
    assert_eq!(get('#'), Some(2));
    assert_eq!(get('G'), Some(0));
    assert_eq!(counts.iter().map(|(_, n)| *n).sum::<usize>(), 6);
}

#[test]
fn focus_tags_and_exploration_helpers_cover_all_canonical_variants() {
    // 11 Focus leaf types cycle completely and wrap around.
    assert_eq!(FOCUS_RULE_KINDS.len(), 11);
    let mut cur = FOCUS_RULE_KINDS[0].0;
    for step in 0..11 {
        assert!(!focus_rule_kind_label(cur).is_empty());
        let def_op = default_op_for_focus_kind(cur);
        assert!(!next_op_for_focus_kind(cur, def_op).is_empty());
        cur = next_focus_rule_kind(cur);
        if step < 10 {
            assert_ne!(cur, FOCUS_RULE_KINDS[0].0);
        }
    }
    assert_eq!(cur, FOCUS_RULE_KINDS[0].0);

    // Combinator & sort cycling.
    assert_eq!(next_focus_combinator("all"), "any");
    assert_eq!(next_focus_combinator("any"), "not");
    assert_eq!(next_focus_combinator("not"), "all");
    assert_eq!(focus_combinator_label("all"), "满足全部 (AND)");
    assert_eq!(focus_combinator_label("any"), "满足任一 (OR)");
    assert_eq!(focus_combinator_label("not"), "排除 (NOT)");

    let mut sort = "relevance";
    for _ in 0..6 {
        assert!(!focus_sort_label(sort).is_empty());
        sort = next_focus_sort(sort);
    }
    assert_eq!(sort, "relevance");

    // 8 tag swatches parse and cycle cleanly to None.
    assert_eq!(TAG_COLOR_SWATCHES.len(), 8);
    for hex in TAG_COLOR_SWATCHES {
        assert!(parse_tag_hex_color(hex).is_some());
    }
    assert!(parse_tag_hex_color("invalid").is_none());
    assert_eq!(
        next_tag_swatch_color(None).as_deref(),
        Some(TAG_COLOR_SWATCHES[0])
    );
    assert_eq!(
        next_tag_swatch_color(Some(TAG_COLOR_SWATCHES[7])),
        None
    );

    // Eight entity kinds plus all; twelve credit roles plus all.
    assert_eq!(EXPLORATION_KINDS.len(), 9);
    assert!(EXPLORATION_KINDS.contains(&("performance","演绎")));
    assert_eq!(EXPLORATION_ROLES.len(), 13);
    assert_eq!(exploration_kind_label("work"), "作品");
    assert_eq!(exploration_kind_label("instrument"), "乐器");
    assert_eq!(exploration_role_label("composer"), "作曲");
    assert_eq!(exploration_role_label("mastering"), "母带");

    // Ratings/Preferences "曲目" (`"recording"`) kind filter matches both `"recording"` and `"track"`.
    assert!(curation_kind_matches("all", "track"));
    assert!(curation_kind_matches("all", "release"));
    assert!(curation_kind_matches("recording", "recording"));
    assert!(curation_kind_matches("recording", "track"));
    assert!(!curation_kind_matches("recording", "release"));
    assert!(!curation_kind_matches("recording", "artist"));
    assert!(curation_kind_matches("release", "release"));
    assert!(!curation_kind_matches("release", "track"));
}

#[test]
fn all_curation_action_variants_dispatch_cleanly_through_local_pages_actions() {
    let recorded: Arc<Mutex<Vec<CurationAction>>> = Arc::new(Mutex::new(Vec::new()));
    let rec_c = Arc::clone(&recorded);
    let bus = LocalPagesActions::with_handler(move |action| {
        if let LocalPagesAction::Curation(ca) = action {
            rec_c.lock().unwrap().push(ca.clone());
        }
    });

    let all_actions = vec![
        CurationAction::OpenSection(LibraryDetailSection::MusicFocus),
        CurationAction::Refresh,
        CurationAction::OpenFolder(Some("/music/FolderRock".into())),
        CurationAction::SetInitialLetter(Some('R')),
        CurationAction::ToggleSelectAll,
        CurationAction::BulkQueueAdd,
        CurationAction::BulkPlayNext,
        CurationAction::BulkFavorite,
        CurationAction::BulkBan,
        CurationAction::BulkAddPlaylist,
        CurationAction::BulkRemoveFromLibrary,
        CurationAction::BulkClearSelection,
        CurationAction::OpenImportDialog,
        CurationAction::OpenVersionsDialog,
        CurationAction::FocusSetCombinator("any".into()),
        CurationAction::FocusAddRule {
            kind: "genre".into(),
        },
        CurationAction::FocusAddGroup {
            combinator: "not".into(),
        },
        CurationAction::FocusUpdateRule(FocusRuleDraft {
            id: 1,
            kind: "rating".into(),
            op: "gte".into(),
            value: "8".into(),
            ..Default::default()
        }),
        CurationAction::FocusRemoveRule(1),
        CurationAction::FocusToggleRuleNegated(1),
        CurationAction::FocusClear,
        CurationAction::FocusApplyFacet {
            kind: "genre".into(),
            value: "Rock".into(),
        },
        CurationAction::FocusSetSort {
            sort: "rating".into(),
            desc: true,
        },
        CurationAction::FocusPlay,
        CurationAction::FocusPresetNameDraft("Favs".into()),
        CurationAction::FocusSavePreset,
        CurationAction::FocusLoadPreset("p1".into()),
        CurationAction::FocusDeletePreset("p1".into()),
        CurationAction::TagCreateNameDraft("Night".into()),
        CurationAction::TagCreateColorDraft(Some("#3b82f6".into())),
        CurationAction::TagCreate,
        CurationAction::TagBeginRename(Some("tag-1".into())),
        CurationAction::TagRenameDraft("LateNight".into()),
        CurationAction::TagCommitRename,
        CurationAction::TagCycleColor("tag-1".into()),
        CurationAction::TagDeleteConfirm(Some("tag-1".into())),
        CurationAction::TagDeleteCommit("tag-1".into()),
        CurationAction::TagStartMerge(Some("tag-1".into())),
        CurationAction::TagCommitMerge {
            source_id: "tag-1".into(),
            target_id: "tag-2".into(),
        },
        CurationAction::TagAssignSelected(Some("tag-2".into())),
        CurationAction::TagToggleFilter(Some("tag-2".into())),
        CurationAction::TagPlay("tag-2".into()),
        CurationAction::RatingsSetMinSteps(Some(8)),
        CurationAction::RatingsSetKindFilter("recording".into()),
        CurationAction::RatingsSetSort("updated_desc".into()),
        CurationAction::RatingsClearTarget {
            kind: "recording".into(),
            entity_id: "t1".into(),
            track_id: Some("t1".into()),
        },
        CurationAction::PreferencesSetStateFilter("favorite".into()),
        CurationAction::PreferencesSetKindFilter("artist".into()),
        CurationAction::PreferencesToggleTrack {
            target_key: "entity:recording:t1".into(),
            entity_id: "t1".into(),
            kind: "recording".into(),
            track_id: Some("t1".into()),
            state: "favorite".into(),
        },
        CurationAction::PreferencesPlayAllFavorites,
        CurationAction::ExplorationSetQuery("Bach".into()),
        CurationAction::ExplorationSetKind("work".into()),
        CurationAction::ExplorationToggleScope,
        CurationAction::ExplorationSelectEntity("work-1".into()),
        CurationAction::ExplorationBack,
        CurationAction::ExplorationSetRelationDirection("outgoing".into()),
        CurationAction::ExplorationSetRelationRole("composer".into()),
        CurationAction::ExplorationPerfTitleDraft("1955 Mono".into()),
        CurationAction::ExplorationSavePerformance {
            work_id: "work-1".into(),
            title: "1955 Mono".into(),
        },
        CurationAction::ExplorationDeletePerformance("perf-1".into()),
        CurationAction::GenreToggleWorkspace,
        CurationAction::GenreNewNameDraft("合成器波".into()),
        CurationAction::GenreNewNameEnDraft("Synthwave".into()),
        CurationAction::GenreNewParentDraft(Some("g-elec".into())),
        CurationAction::GenreCreate,
        CurationAction::GenreSelectNode(Some("g-elec".into())),
        CurationAction::GenreReparent {
            child_id: "g-synth".into(),
            parent_id: Some("g-elec".into()),
        },
        CurationAction::GenreDelete {
            id: "g-synth".into(),
            replacement_id: Some("g-elec".into()),
        },
        CurationAction::GenreMerge {
            source_id: "g-old".into(),
            target_id: "g-elec".into(),
        },
        CurationAction::GenreMapAlias {
            provider: "local".into(),
            raw_value: "Dreamwave".into(),
            genre_id: Some("g-elec".into()),
            ignored: false,
        },
        CurationAction::GenreCreateAndMap {
            provider: "local".into(),
            raw_value: "Chiptune".into(),
            name: "Chiptune".into(),
        },
        CurationAction::GenreInspectTarget {
            target_kind: "source".into(),
            target_id: "t1".into(),
        },
        CurationAction::GenreToggleOverrideGenre("g-elec".into()),
        CurationAction::GenreClearOverride,
        CurationAction::VersionsSetScope("albums".into()),
    ];

    let expected_len = all_actions.len();
    for action in &all_actions {
        bus.dispatch(&LocalPagesAction::Curation(action.clone()));
    }
    let received = recorded.lock().unwrap();
    assert_eq!(received.len(), expected_len);
    assert_eq!(*received, all_actions);

    // Smoke-instantiate LocalPagesView across all M1b display modes & detail sections.
    for section in [
        LibraryDetailSection::Tracks,
        LibraryDetailSection::MusicFocus,
        LibraryDetailSection::MusicTags,
        LibraryDetailSection::MusicExploration,
        LibraryDetailSection::GenreBrowse,
        LibraryDetailSection::GenreWorkspace,
        LibraryDetailSection::PersonalRatings,
        LibraryDetailSection::PersonalPreferences,
        LibraryDetailSection::MusicVersions,
    ] {
        let model = LocalPagesViewModel {
            route: LocalPageRoute::SongList,
            song_display_mode: SongListDisplayMode::FolderGrid,
            detail_section: section,
            ..Default::default()
        };
        let view = LocalPagesView::new(model, LocalPagesActions::default());
        assert_eq!(view.model.detail_section, section);
    }
}
