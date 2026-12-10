#![cfg(feature = "full")]

use std::fs;
use std::path::Path;

use twilight_app::library_context::TrackContext;
use twilight_app::library_projection::populate_library;
use twilight_core::exploration::{CANONICAL_CREDIT_ROLES, ExplorationKind, ExplorationService};
use twilight_core::focus::{FocusNode, FocusQuery, FocusService};
use twilight_core::genres::GenresService;
use twilight_core::library_view::{LibraryView, folder_summaries, index_letter_counts};
use twilight_core::ratings::{PreferencesService, RatingsService};
use twilight_core::tags::TagsService;
use twilight_core::twilight_db::library::{
    LibraryQuery, TrackInput, TrackPatch, get_track_by_id, patch_track, upsert_tracks,
};
use twilight_core::twilight_db::music_preferences::exclusions::list_exclusions;
use twilight_core::twilight_db::personal::PreferenceState;
use twilight_core::{AppCore, AppCorePaths, TwilightRuntime, TwilightRuntimeConfig};
use twilight_pages::local_pages::LocalPagesViewModel;
use twilight_ui::ContextMenuEntry;

/// Write a valid RIFF PCM 16-bit 44.1 kHz stereo WAV containing strictly zero-amplitude silence
/// (`amplitude = 0`, `freqHz = 0`).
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
    buf.extend_from_slice(&1u16.to_le_bytes()); // PCM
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

fn action_id(entry: &ContextMenuEntry) -> Option<&str> {
    match entry {
        ContextMenuEntry::Action { id, .. } => Some(id.as_ref()),
        _ => None,
    }
}

fn submenu_id(entry: &ContextMenuEntry) -> Option<&str> {
    match entry {
        ContextMenuEntry::Submenu { id, .. } => Some(id.as_ref()),
        _ => None,
    }
}

#[test]
fn track_context_index_locks_and_curation_commands() {
    let dir = tempfile::tempdir().unwrap();
    let wav1 = dir.path().join("FolderRock").join("alpha_silent.wav");
    let wav2 = dir.path().join("FolderRock").join("beta_silent.wav");
    write_silent_wav(&wav1, 150);
    write_silent_wav(&wav2, 150);

    let core = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();
    upsert_tracks(
        core.db(),
        &[
            TrackInput {
                id: "m1b-ctx-1".into(),
                title: "Alpha Signal".into(),
                artist: "Silent Ensemble".into(),
                album: "Zero Amplitude".into(),
                genre: "Rock".into(),
                codec: "wav".into(),
                source: "local".into(),
                file_path: wav1.to_string_lossy().into_owned(),
                duration: 180.0,
                sample_rate: Some(44_100),
                bits_per_sample: Some(16),
                ..Default::default()
            },
            TrackInput {
                id: "m1b-ctx-2".into(),
                title: "Beta Echo".into(),
                artist: "Silent Ensemble".into(),
                album: "Zero Amplitude".into(),
                genre: "Rock".into(),
                codec: "wav".into(),
                source: "local".into(),
                file_path: wav2.to_string_lossy().into_owned(),
                duration: 210.0,
                sample_rate: Some(44_100),
                bits_per_sample: Some(16),
                ..Default::default()
            },
        ],
    )
    .unwrap();

    let tags_svc = TagsService::new(core.db().clone());
    let tag = tags_svc.create_tag("Late Night", Some("#3b82f6")).unwrap();
    let view = LibraryView::open(core.db().clone(), &LibraryQuery::default()).unwrap();

    // E2E index locks for single-track context menu:
    // index 6 = favorite, index 7 = ban, index 8 = track-info, index 9 = versions, playlists LAST.
    let single = TrackContext::capture(&core, Some(&view), "m1b-ctx-1", &[]).unwrap();
    let single_entries = single.entries();
    assert_eq!(action_id(&single_entries[6]), Some("favorite"));
    assert_eq!(action_id(&single_entries[7]), Some("ban"));
    assert_eq!(action_id(&single_entries[8]), Some("track-info"));
    assert_eq!(action_id(&single_entries[9]), Some("versions"));
    assert_eq!(
        submenu_id(single_entries.last().unwrap()),
        Some("playlists"),
        "playlists submenu must remain LAST for E2E lock compatibility"
    );

    // E2E index locks for multi-track context menu:
    // index 2 = favorite, playlists LAST.
    let multi = TrackContext::capture(&core, Some(&view), "m1b-ctx-1", &[(0, 2)]).unwrap();
    let multi_entries = multi.entries();
    assert_eq!(action_id(&multi_entries[2]), Some("favorite"));
    assert_eq!(
        submenu_id(multi_entries.last().unwrap()),
        Some("playlists"),
        "playlists submenu must remain LAST in multi-track context menu"
    );

    // Execute rating (`rate:7`), ban toggle (`ban`), tag toggle (`tags:toggle:<id>`), and remove-from-library.
    let ratings_svc = RatingsService::new(core.db().clone());
    let prefs_svc = PreferencesService::new(core.db().clone());

    single.run(&core, "rate:7").unwrap();
    assert_eq!(
        ratings_svc
            .local_track_detail("m1b-ctx-1")
            .unwrap()
            .value
            .and_then(|v| v.steps),
        Some(7)
    );

    single.run(&core, "ban").unwrap();
    assert_eq!(
        prefs_svc.get_track_preference("m1b-ctx-1").unwrap(),
        PreferenceState::Ban
    );
    let banned_ctx = TrackContext::capture(&core, None, "m1b-ctx-1", &[]).unwrap();
    banned_ctx.run(&core, "ban").unwrap();
    assert_eq!(
        prefs_svc.get_track_preference("m1b-ctx-1").unwrap(),
        PreferenceState::None
    );

    let toggle_cmd = format!("tags:toggle:{}", tag.id);
    single.run(&core, &toggle_cmd).unwrap();
    assert!(
        tags_svc
            .list_tags_for_track("m1b-ctx-1")
            .unwrap()
            .iter()
            .any(|t| t.id == tag.id)
    );
    let tagged_ctx = TrackContext::capture(&core, None, "m1b-ctx-1", &[]).unwrap();
    tagged_ctx.run(&core, &toggle_cmd).unwrap();
    assert!(tags_svc.list_tags_for_track("m1b-ctx-1").unwrap().is_empty());

    // The menu can start confirmation but cannot perform the removal on its own.
    assert!(single.run(&core, "remove-from-library").is_err());
    assert!(get_track_by_id(core.db(), "m1b-ctx-1").unwrap().is_some());
    let shown = TrackContext::capture(&core, None, "m1b-ctx-1", &[]).unwrap();
    let files = twilight_core::twilight_db::library_removal::capture(core.db(), &shown.tracks).unwrap();
    assert_eq!(files.len(),1);
    assert_eq!(twilight_core::twilight_db::library_removal::exclude_batch(core.db(), &files).unwrap(),vec![Ok(1)]);
    assert!(get_track_by_id(core.db(), "m1b-ctx-1").unwrap().is_none());
    assert!(wav1.exists(), "remove-from-library must keep audio file on disk");
    let exclusions = list_exclusions(core.db()).unwrap();
    assert_eq!(exclusions.len(), 1);

    core.shutdown().unwrap();
}

#[test]
fn focus_ast_evaluation_contradictory_range_and_preset_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let core = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();

    upsert_tracks(
        core.db(),
        &[
            TrackInput {
                id: "f-1".into(),
                title: "Neon Drive".into(),
                artist: "Synth Master".into(),
                album: "Night Run".into(),
                genre: "Synthwave".into(),
                codec: "flac".into(),
                year: Some(2022),
                source: "local".into(),
                file_path: "D:/music/f1.flac".into(),
                duration: 240.0,
                ..Default::default()
            },
            TrackInput {
                id: "f-2".into(),
                title: "Velvet Smoke".into(),
                artist: "Blue Quartet".into(),
                album: "Midnight Jazz".into(),
                genre: "Jazz".into(),
                codec: "wav".into(),
                year: Some(2020),
                source: "local".into(),
                file_path: "D:/music/f2.wav".into(),
                duration: 300.0,
                ..Default::default()
            },
            TrackInput {
                id: "f-3".into(),
                title: "Granite Riff".into(),
                artist: "Iron Echo".into(),
                album: "Amplifier".into(),
                genre: "Rock".into(),
                codec: "flac".into(),
                year: Some(2024),
                source: "local".into(),
                file_path: "D:/music/f3.flac".into(),
                duration: 195.0,
                ..Default::default()
            },
        ],
    )
    .unwrap();

    let ratings = RatingsService::new(core.db().clone());
    ratings.set_track_rating("f-1", None, Some(8), 1_700_000_001).unwrap();
    ratings.set_track_rating("f-2", None, Some(6), 1_700_000_002).unwrap();
    ratings.set_track_rating("f-3", None, Some(3), 1_700_000_003).unwrap();

    let focus = FocusService::new(core.db().clone());

    // Compound AST: (rating >= 7) AND (year >= 2021) AND NOT (genre = Rock) -> matches only f-1.
    let compound = FocusQuery {
        root: Some(FocusNode::All {
            children: vec![
                FocusNode::Rating {
                    min_steps: Some(7),
                    max_steps: None,
                },
                FocusNode::Year {
                    min: Some(2021),
                    max: None,
                },
                FocusNode::Not {
                    child: Box::new(FocusNode::Genre {
                        genre_id: "Rock".into(),
                    }),
                },
            ],
        }),
        ..Default::default()
    };
    let ids = focus.matching_track_ids(&compound).unwrap();
    assert_eq!(ids, vec!["f-1".to_string()]);
    let facets = focus.facets(&compound).unwrap();
    assert!(!facets.years.is_empty());

    // Contradictory rating range (min=9, max=4) must cleanly evaluate to 0 tracks with zero panic.
    let contradictory = FocusQuery {
        root: Some(FocusNode::Rating {
            min_steps: Some(9),
            max_steps: Some(4),
        }),
        ..Default::default()
    };
    assert!(focus.matching_track_ids(&contradictory).unwrap().is_empty());
    let empty_facets = focus.facets(&contradictory).unwrap();
    assert!(empty_facets.genres.is_empty());
    assert!(empty_facets.years.is_empty());

    // Preset validation: empty/whitespace name must be rejected cleanly.
    let ast_json = serde_json::to_string(&compound.root.as_ref().unwrap()).unwrap();
    assert!(
        focus
            .saved_save("preset-empty", "   ", "", &ast_json, 0, false, None)
            .is_err(),
        "empty preset name must be rejected"
    );

    // Valid preset save -> list -> rename -> delete roundtrip.
    let saved = focus
        .saved_save(
            "preset-synth",
            "Hi-Res Synth",
            "Lossless modern synth",
            &ast_json,
            0,
            true,
            None,
        )
        .unwrap();
    assert_eq!(saved.name, "Hi-Res Synth");
    assert_eq!(focus.saved_list().unwrap().len(), 1);

    let renamed = focus
        .saved_rename("preset-synth", "Synth Favorites", saved.name_revision)
        .unwrap();
    assert_eq!(renamed.name, "Synth Favorites");

    assert!(focus.saved_delete("preset-synth", Some(renamed.query_revision)).unwrap());
    assert!(focus.saved_list().unwrap().is_empty());

    core.shutdown().unwrap();
}

#[test]
fn genre_hierarchy_cycle_guard_unmapped_mapping_and_overrides() {
    let dir = tempfile::tempdir().unwrap();
    let core = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();

    upsert_tracks(
        core.db(),
        &[
            TrackInput {
                id: "g-1".into(),
                title: "Cloud Drift".into(),
                artist: "Mist".into(),
                album: "Vapor".into(),
                genre: "Dreamwave".into(),
                source: "local".into(),
                file_path: "D:/music/g1.wav".into(),
                duration: 180.0,
                ..Default::default()
            },
            TrackInput {
                id: "g-2".into(),
                title: "Blue Cadence".into(),
                artist: "Miles Ahead".into(),
                album: "Horns".into(),
                genre: "Post-Bop".into(),
                source: "local".into(),
                file_path: "D:/music/g2.wav".into(),
                duration: 210.0,
                ..Default::default()
            },
        ],
    )
    .unwrap();

    let genres = GenresService::new(core.db().clone());
    genres.seed_builtins().unwrap();

    // Create parent -> child hierarchy and verify cycle guard rejects child -> parent loop.
    let root = genres
        .create_genre("Custom Root", "Custom Root", "Root test genre", &[])
        .unwrap();
    let child = genres
        .create_genre(
            "Custom Child",
            "Custom Child",
            "Child test genre",
            std::slice::from_ref(&root.id),
        )
        .unwrap();
    assert!(
        genres.set_genre_parent(&root.id, Some(&child.id)).is_err(),
        "setting descendant as parent must fail cleanly with a cycle error"
    );

    // Unmapped discovery should list both unmapped genres.
    let unmapped_before = genres.unmapped().unwrap();
    assert!(unmapped_before.iter().any(|u| u.raw_value == "Dreamwave"));
    assert!(unmapped_before.iter().any(|u| u.raw_value == "Post-Bop"));

    // Create-and-map "Dreamwave", map "Post-Bop" to existing `child` genre.
    let dream = genres
        .create_and_map_alias("local", "Dreamwave", "Dreamwave", "Dreamwave", Some(&root.id))
        .unwrap();
    genres
        .map_scoped_alias("local", "Post-Bop", Some(&child.id), false)
        .unwrap();

    let unmapped_after = genres.unmapped().unwrap();
    assert!(!unmapped_after.iter().any(|u| u.raw_value == "Dreamwave"));
    assert!(!unmapped_after.iter().any(|u| u.raw_value == "Post-Bop"));

    // Target override set -> verify -> clear roundtrip.
    let selection = genres
        .set_target_override("source", "g-1", Some(std::slice::from_ref(&dream.id)))
        .unwrap();
    assert!(selection.overridden);
    assert_eq!(selection.genre_ids, vec![dream.id.clone()]);
    let (_evidence, loaded_sel) = genres.get_target_evidence("source", "g-1").unwrap();
    assert!(loaded_sel.overridden);
    assert_eq!(loaded_sel.genre_ids, vec![dream.id]);

    let cleared = genres.set_target_override("source", "g-1", None).unwrap();
    assert!(!cleared.overridden);

    core.shutdown().unwrap();
}

#[test]
fn track_info_patch_persistence_12_role_credits_and_source_picker() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("FolderJazz").join("info_target.wav");
    write_silent_wav(&wav, 200);

    let core = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();
    upsert_tracks(
        core.db(),
        &[TrackInput {
            id: "ti-1".into(),
            title: "Original Title".into(),
            artist: "Original Artist".into(),
            album: "Original Album".into(),
            genre: "Jazz".into(),
            codec: "wav".into(),
            year: Some(2018),
            track_number: Some(1),
            source: "local".into(),
            file_path: wav.to_string_lossy().into_owned(),
            duration: 245.0,
            sample_rate: Some(44_100),
            bits_per_sample: Some(16),
            ..Default::default()
        }],
    )
    .unwrap();

    // Persist edited TrackInfo tags via `patch_track` and confirm roundtrip from SQLite.
    let patched = patch_track(
        core.db(),
        "ti-1",
        &TrackPatch {
            title: Some("Edited Midnight Suite".into()),
            artist: Some("Quartet Noir".into()),
            album: Some("After Hours".into()),
            album_artist: Some("Quartet Noir".into()),
            genre: Some("Nu-Jazz".into()),
            year: Some(Some(2025)),
            track_number: Some(Some(4)),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(patched.title, "Edited Midnight Suite");
    assert_eq!(patched.artist, "Quartet Noir");
    assert_eq!(patched.album, "After Hours");
    assert_eq!(patched.genre, "Nu-Jazz");
    assert_eq!(patched.year, Some(2025));
    assert_eq!(patched.track_number, Some(4));

    let reloaded = get_track_by_id(core.db(), "ti-1").unwrap().unwrap();
    assert_eq!(reloaded.title, "Edited Midnight Suite");
    assert_eq!(reloaded.genre, "Nu-Jazz");

    // Verify canonical 12-role credits CRUD (preserving auto-generated primary_artist credit).
    assert_eq!(CANONICAL_CREDIT_ROLES.len(), 12);
    let exploration = ExplorationService::new(core.db().clone());
    let base_credits = exploration.list_track_credits("ti-1").unwrap();
    assert!(
        base_credits
            .iter()
            .any(|c| c.role == "primary_artist" && c.person_name == "Quartet Noir")
    );
    let c1 = exploration
        .save_track_credit("ti-1", "composer", "Kenji Sato", &["Lead".into()])
        .unwrap();
    let c2 = exploration
        .save_track_credit("ti-1", "producer", "Elena Vance", &[])
        .unwrap();
    let c3 = exploration
        .save_track_credit("ti-1", "mix", "Marcus Cole", &[])
        .unwrap();

    let credits = exploration.list_track_credits("ti-1").unwrap();
    assert_eq!(credits.len(), base_credits.len() + 3);
    assert!(credits.iter().any(|c| c.role == "composer" && c.person_name == "Kenji Sato"));
    assert!(credits.iter().any(|c| c.role == "producer" && c.person_name == "Elena Vance"));
    assert!(credits.iter().any(|c| c.role == "mix" && c.person_name == "Marcus Cole"));

    assert!(
        exploration
            .delete_track_credit("ti-1", c2.ord, &c2.role)
            .unwrap()
    );
    let after_delete = exploration.list_track_credits("ti-1").unwrap();
    assert_eq!(after_delete.len(), base_credits.len() + 2);
    assert!(after_delete.iter().any(|c| c.ord == c1.ord));
    assert!(after_delete.iter().any(|c| c.ord == c3.ord));
    assert!(!after_delete.iter().any(|c| c.role == "producer"));

    // Verify TrackSourcePicker (`list_track_sources`) returns at least the local source entry.
    let sources = exploration.list_track_sources("ti-1").unwrap();
    assert!(!sources.is_empty());
    assert_eq!(sources[0].track_id, "ti-1");
    assert_eq!(sources[0].provider, "local");

    core.shutdown().unwrap();
}

#[test]
fn populate_library_hydrates_folders_letters_tags_genres_ratings_preferences_exploration_and_versions()
{
    let dir = tempfile::tempdir().unwrap();
    let rock_dir = dir.path().join("FolderRock");
    let jazz_dir = dir.path().join("FolderJazz");
    let wav_a = rock_dir.join("alpha_rock.wav");
    let wav_m = jazz_dir.join("midnight_jazz.wav");
    let wav_num = jazz_dir.join("1984_intro.wav");
    write_silent_wav(&wav_a, 120);
    write_silent_wav(&wav_m, 120);
    write_silent_wav(&wav_num, 120);

    let cfg = TwilightRuntimeConfig::isolated(dir.path(), None);
    let rt = TwilightRuntime::new(cfg).unwrap();
    let db = rt.app().db().clone();

    upsert_tracks(
        &db,
        &[
            TrackInput {
                id: "pop-1".into(),
                title: "Alpha Wave".into(),
                artist: "Aurora Band".into(),
                album: "First Light".into(),
                genre: "Rock".into(),
                codec: "wav".into(),
                source: "local".into(),
                file_path: wav_a.to_string_lossy().into_owned(),
                duration: 180.0,
                ..Default::default()
            },
            TrackInput {
                id: "pop-2".into(),
                title: "Midnight Pulse".into(),
                artist: "Blue Velvet".into(),
                album: "Night Sessions".into(),
                genre: "Jazz".into(),
                codec: "wav".into(),
                source: "local".into(),
                file_path: wav_m.to_string_lossy().into_owned(),
                duration: 240.0,
                ..Default::default()
            },
            TrackInput {
                id: "pop-3".into(),
                title: "1984 Intro".into(),
                artist: "Analog Ghost".into(),
                album: "Night Sessions".into(),
                genre: "UnmappedSynth".into(),
                codec: "wav".into(),
                source: "local".into(),
                file_path: wav_num.to_string_lossy().into_owned(),
                duration: 90.0,
                ..Default::default()
            },
        ],
    )
    .unwrap();

    // Seed personal curation rows so every M1b hydration channel has live SQLite data.
    let tags = TagsService::new(db.clone());
    let tag = tags.create_tag("Study", Some("#22c55e")).unwrap();
    tags.assign_tracks(&tag.id, &["pop-1".to_string()], true).unwrap();

    let ratings = RatingsService::new(db.clone());
    ratings
        .set_track_rating("pop-1", None, Some(9), 1_700_000_010)
        .unwrap();

    let prefs = PreferencesService::new(db.clone());
    prefs
        .set_track_preference("pop-2", PreferenceState::Favorite, 1_700_000_011)
        .unwrap();

    let focus = FocusService::new(db.clone());
    let preset_ast = serde_json::to_string(&FocusNode::Genre {
        genre_id: "Rock".into(),
    })
    .unwrap();
    focus
        .saved_save("p-rock", "Rock Focus", "", &preset_ast, 0, false, None)
        .unwrap();

    let exploration = ExplorationService::new(db.clone());
    exploration
        .save_track_credit("pop-1", "composer", "Ada Lovelace", &[])
        .unwrap();

    // Verify direct core helpers: folder_summaries + index_letter_counts.
    let summaries = folder_summaries(&db).unwrap();
    assert_eq!(summaries.len(), 2);
    let counts = index_letter_counts(&db).unwrap();
    assert_eq!(counts.get(&'A').copied(), Some(1));
    assert_eq!(counts.get(&'M').copied(), Some(1));
    assert_eq!(counts.get(&'#').copied(), Some(1));

    // Verify populate_library -> populate_curation full live projection.
    let mut model = LocalPagesViewModel::default();
    populate_library(&rt, &mut model).unwrap();

    assert_eq!(model.curation.folders.len(), 2);
    assert!(model.curation.folders.iter().any(|f| f.name == "FolderRock" && f.track_count == 1));
    assert!(model.curation.folders.iter().any(|f| f.name == "FolderJazz" && f.track_count == 2));
    assert!(model.curation.letter_counts.iter().any(|(l, c)| *l == 'A' && *c == 1));
    assert!(model.curation.letter_counts.iter().any(|(l, c)| *l == 'M' && *c == 1));
    assert!(model.curation.letter_counts.iter().any(|(l, c)| *l == '#' && *c == 1));

    assert_eq!(model.curation.tags_count, 1);
    assert_eq!(model.curation.tags.len(), 1);
    assert_eq!(model.curation.tags[0].name, "Study");
    assert_eq!(model.curation.tags[0].member_count, 1);

    assert_eq!(model.curation.focus_presets.len(), 1);
    assert_eq!(model.curation.focus_presets[0].name, "Rock Focus");

    assert!(!model.curation.genre_nodes.is_empty());
    assert_eq!(model.curation.genres_count, model.genres.len());
    assert!(
        model
            .curation
            .genre_unmapped
            .iter()
            .any(|u| u.raw_value == "UnmappedSynth")
    );

    assert_eq!(model.curation.rated_items.len(), 1);
    assert_eq!(model.curation.rated_items[0].steps, 9);

    assert_eq!(model.curation.preference_items.len(), 1);
    assert_eq!(model.curation.preference_items[0].state, "favorite");

    // Exploration entities include synthesized library artists & populate_curation hydrates them.
    let exp_artists = exploration
        .query_entities(Some(ExplorationKind::Artist), "Aurora", true, 0, 20)
        .unwrap();
    assert!(
        exp_artists
            .items
            .iter()
            .any(|item| item.entity.title == "Aurora Band")
    );
    assert!(!model.curation.exploration_results.is_empty());
}

#[test]
fn empty_metadata_context_menu_and_canonical_version_source_key_invariants() {
    use std::sync::atomic::AtomicBool;
    use twilight_core::twilight_db::{
        music_search, playlist_migration, version_catalog::Catalog,
        version_rules::{Operation, Scope},
        version_store,
    };

    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("FolderEmpty").join("05-untagged-demo.wav");
    write_silent_wav(&wav, 120);

    let core = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();
    upsert_tracks(
        core.db(),
        &[TrackInput {
            id: "m1b-empty-1".into(),
            title: "05-untagged-demo".into(),
            artist: String::new(),
            album: String::new(),
            source: "local".into(),
            file_path: wav.to_string_lossy().into_owned(),
            duration: 2.0,
            ..Default::default()
        }],
    )
    .unwrap();

    // 1. Cleared-metadata track context menu keeps index 6 = favorite, index 8 = track-info, playlists LAST.
    let ctx = TrackContext::capture(&core, None, "m1b-empty-1", &[]).unwrap();
    let entries = ctx.entries();
    assert_eq!(action_id(&entries[4]), Some("artist:"));
    assert_eq!(action_id(&entries[5]), Some("album-empty"));
    assert_eq!(action_id(&entries[6]), Some("favorite"));
    assert_eq!(action_id(&entries[7]), Some("ban"));
    assert_eq!(action_id(&entries[8]), Some("track-info"));
    assert_eq!(action_id(&entries[9]), Some("versions"));
    assert_eq!(submenu_id(entries.last().unwrap()), Some("playlists"));

    // 2. Canonical Scope::Tracks source key matches version_catalog::Catalog::load & persists PreferSource.
    let track = get_track_by_id(core.db(), "m1b-empty-1").unwrap().unwrap();
    let canonical_key = core
        .db()
        .read(|conn| {
            let val = music_search::track_data(conn, &track)?;
            playlist_migration::source_key(&val)
        })
        .unwrap();
    let catalog = Catalog::load(core.db(), Scope::Tracks, &AtomicBool::new(false)).unwrap();
    assert!(
        catalog
            .page("", None, 0)
            .items
            .iter()
            .any(|row| row.key == canonical_key),
        "canonical source key {canonical_key} must match Catalog::load row"
    );
    let snap = version_store::read(core.db()).unwrap();
    let preview = version_store::preview(
        &snap,
        Scope::Tracks,
        Operation::PreferSource,
        std::slice::from_ref(&canonical_key),
        "",
    )
    .unwrap();
    version_store::confirm(core.db(), &preview).unwrap();
    let after = Catalog::load(core.db(), Scope::Tracks, &AtomicBool::new(false)).unwrap();
    let matched = after
        .page("", None, 0)
        .items
        .into_iter()
        .find(|row| row.key == canonical_key)
        .unwrap();
    assert!(matched.description.contains("偏好来源"));

    core.shutdown().unwrap();
}
