use twilight_db::identity::{
    can_share_logical_track, get_album_identity, get_logical_track_key, library_artist_credits, local_file_artist_credits,
    normalize_portable_library_path, portable_library_root, recording_version_hint,
    split_genre_values, stable_cue_track_id, version_source_key,
};
use twilight_db::library::{TrackInput, query_window_snapshot, upsert_tracks};
use twilight_db::personal::{add_genre_edge, resolve_genre_descendants, seed_builtin_genres};
use twilight_db::pinyin::{
    build_zh_sort_key, collection_index_letter, get_pinyin_initial, get_pinyin_initials,
};
use twilight_db::search::{
    PreparedSearchFields, PreparedSearchQuery, SymSpellIndex, damerau_levenshtein_distance,
    get_max_symspell_tolerance, normalize_search_text, score_prepared_search_relevance,
};
use twilight_db::{DbError, LibraryQuery, TwilightDb};

#[test]
fn pinyin_initials_and_index_letters_match_legacy_rules() {
    assert_eq!(get_pinyin_initial('周'), Some('z'));
    assert_eq!(get_pinyin_initial('阿'), Some('a'));
    assert_eq!(get_pinyin_initial('匝'), Some('z'));
    assert_eq!(get_pinyin_initial('A'), None);

    assert_eq!(get_pinyin_initials("周杰伦"), "zjl");
    assert_eq!(get_pinyin_initials("林俊杰"), "ljj");
    assert_eq!(get_pinyin_initials("陈奕迅"), "cyx");
    assert_eq!(get_pinyin_initials("王菲"), "wf");
    assert_eq!(get_pinyin_initials("张学友"), "zxy");
    assert_eq!(get_pinyin_initials("刘德华"), "ldh");
    assert_eq!(get_pinyin_initials("告白实行委员会"), "gbsxwyh");
    assert_eq!(get_pinyin_initials("123周Jay!"), "z");
    assert_eq!(get_pinyin_initials("周 Jay 42 杰"), "zj");
    assert_eq!(get_pinyin_initials("Song Title 42 / Artist 🎵 𠀀"), "");

    assert_eq!(collection_index_letter("周杰伦"), 'Z');
    assert_eq!(collection_index_letter("Élan"), 'E');
    assert_eq!(collection_index_letter("amnesia"), 'A');
    assert_eq!(collection_index_letter("404"), '#');
    assert_eq!(collection_index_letter("   "), '#');

    let k2 = build_zh_sort_key("Track 2");
    let k10 = build_zh_sort_key("Track 10");
    assert!(
        k2 < k10,
        "numeric collation must order Track 2 before Track 10"
    );

    let kz = build_zh_sort_key("周杰伦");
    let ka = build_zh_sort_key("阿妹");
    assert!(ka < kz, "zh-Hans-CN Pinyin sort must order 阿 before 周");
}

#[test]
fn identity_credits_cue_and_paths_match_legacy_contracts() {
    assert_eq!(library_artist_credits("AC/DC"), vec!["AC/DC".to_string()]);
    assert_eq!(
        library_artist_credits("AC/DC / Metallica & Megadeth"),
        vec![
            "AC/DC".to_string(),
            "Metallica".to_string(),
            "Megadeth".to_string()
        ]
    );
    assert_eq!(
        library_artist_credits("周杰伦 ／ 费玉清"),
        vec!["周杰伦".to_string(), "费玉清".to_string()]
    );
    assert_eq!(
        split_genre_values("Post-Rock, Shoegaze; post-rock / Math Rock"),
        vec![
            "Post-Rock".to_string(),
            "Shoegaze".to_string(),
            "Math Rock".to_string()
        ]
    );

    assert_eq!(
        get_logical_track_key("local:1", "  稻香 ", "周杰伦"),
        "logic:稻香::周杰伦"
    );
    assert_eq!(get_logical_track_key("local:2", "Solo", ""), "local:2");
    assert!(can_share_logical_track(Some(240.0), Some(247.5)));
    assert!(!can_share_logical_track(Some(240.0), Some(250.0)));

    assert_eq!(
        recording_version_hint(Some("Hotel California (Live 1994 Remastered)"), None),
        "live:remastered"
    );
    assert_eq!(
        recording_version_hint(Some("晴天 (现场不插电版)"), None),
        "不插电:现场"
    );

    assert_eq!(
        normalize_portable_library_path(r"C:\Music\Flac\Track 01.flac\"),
        "c:/Music/Flac/Track 01.flac"
    );
    // A folder that is opened again keeps the slash of a whole drive.
    for (raw, prefix, root) in [
        (r"E:\", "e:", "e:/"),
        ("E:", "e:", "e:/"),
        (r"D:\Music\", "d:/Music", "d:/Music"),
        ("/mnt/music/", "/mnt/music", "/mnt/music"),
        ("/", "/", "/"),
        (" ", "", ""),
    ] {
        assert_eq!(normalize_portable_library_path(raw), prefix);
        assert_eq!(portable_library_root(raw), root);
        assert_eq!(portable_library_root(root), root);
    }
    let cue1 = stable_cue_track_id(r"D:\Music\disc.flac", r"D:\Music\disc.cue", 3);
    let cue2 = stable_cue_track_id("d:/Music/disc.flac", "d:/Music/disc.cue", 3);
    assert_eq!(cue1, cue2);
    assert!(cue1.starts_with("local:cue:"));
    assert_eq!(cue1.len(), "local:cue:".len() + 24);

    assert_eq!(
        version_source_key("ncm:123", Some("ncm"), None, Some("9988"), None, None),
        "[\"ncm\",\"9988\"]"
    );
    assert_eq!(
        get_album_identity("范特西", "周杰伦", None, None, Some(r"D:\Music\Jay")),
        "dir:d:/Music/Jay\x1f范特西"
    );
}

#[test]
fn individual_local_credits_preserve_band_names_and_album_owner_identity() {
    assert_eq!(local_file_artist_credits("蔡依林，陶喆"), ["蔡依林","陶喆"]);
    assert_eq!(local_file_artist_credits("A&B；C，D、E; F／G / H＆I,J"),
               ["A","B","C","D","E","F","G","H","I","J"]);
    assert_eq!(local_file_artist_credits("AC/DC; Earth, Wind & Fire & Guest/AC/DC"),
               ["AC/DC", "Earth, Wind & Fire", "Guest"]);
    assert_eq!(local_file_artist_credits("Ａ ＆ ac／dc/earth, wind & fire"), ["Ａ","ac／dc","earth, wind & fire"]);
    assert_eq!(local_file_artist_credits("Metallica,metallica ＆ "), ["Metallica"]);
    let solo=get_album_identity("太美丽","陶喆",None,Some("陶喆"),Some("d:/record"));
    let duet=get_album_identity("太美丽","蔡依林，陶喆",None,Some("陶喆"),Some("d:/record"));
    assert_eq!(solo,duet);
    assert_ne!(solo,get_album_identity("太美丽","陶喆",None,Some("另一位歌手"),Some("d:/record")));
    assert_eq!(get_album_identity("太美丽","陶喆",Some("007"),Some("陶喆"),Some("d:/record")), "id:007");
}

#[test]
fn symspell_bm25_and_fts5_search_ranking() {
    assert_eq!(
        normalize_search_text("Track-01 (Remastered)!"),
        "track01remastered"
    );
    assert_eq!(get_max_symspell_tolerance("ai"), 0);
    assert_eq!(get_max_symspell_tolerance("2024"), 0);
    assert_eq!(get_max_symspell_tolerance("周杰伦"), 0);
    assert_eq!(get_max_symspell_tolerance("music"), 1);
    assert_eq!(get_max_symspell_tolerance("symphony"), 2);
    assert_eq!(damerau_levenshtein_distance("bohemain", "bohemian", 2), 1);

    let mut sym = SymSpellIndex::new();
    sym.index_text("Bohemian Rhapsody Queen", 10);
    sym.index_text("Metallica Master Puppets", 8);
    let suggestions = sym.suggest_queries("Bohemain Rapsody");
    assert!(!suggestions.is_empty());
    assert_eq!(suggestions[0].query, "bohemian rhapsody");

    let q = PreparedSearchQuery::prepare("晴天");
    let title_hit = PreparedSearchFields::from_metadata(
        "晴天",
        "周杰伦",
        "叶惠美",
        "01.flac",
        None,
        None,
        None,
        20,
        true,
    );
    let album_hit = PreparedSearchFields::from_metadata(
        "以父之名",
        "周杰伦",
        "晴天精选",
        "02.flac",
        None,
        None,
        None,
        20,
        false,
    );
    assert!(
        score_prepared_search_relevance(&q, &title_hit)
            > score_prepared_search_relevance(&q, &album_hit)
    );

    let db = TwilightDb::open_in_memory().expect("open memory db");
    upsert_tracks(
        &db,
        &[
            TrackInput {
                id: "t1".to_string(),
                file_key: "f1".to_string(),
                source: "local".to_string(),
                title: "晴天".to_string(),
                artist: "周杰伦".to_string(),
                album: "叶惠美".to_string(),
                duration: 269.0,
                file_path: "d:/music/qingtian.flac".to_string(),
                play_count: 50,
                is_favorite: true,
                ..Default::default()
            },
            TrackInput {
                id: "t2".to_string(),
                file_key: "f2".to_string(),
                source: "local".to_string(),
                title: "Stairway to Heaven".to_string(),
                artist: "Led Zeppelin".to_string(),
                album: "Led Zeppelin IV".to_string(),
                duration: 482.0,
                file_path: "d:/music/stairway.flac".to_string(),
                ..Default::default()
            },
        ],
    )
    .expect("upsert tracks");

    // 3+ char trigram query
    let trigram_snap = query_window_snapshot(
        &db,
        &LibraryQuery {
            search: Some("Stairway".to_string()),
            ..Default::default()
        },
    )
    .expect("trigram query");
    assert_eq!(trigram_snap.total, 1);

    // 1-2 char instr fallback + Pinyin initial match ("qt" -> "晴天", "周" -> "周杰伦")
    let short_snap = query_window_snapshot(
        &db,
        &LibraryQuery {
            search: Some("周".to_string()),
            ..Default::default()
        },
    )
    .expect("1-char fallback query");
    assert_eq!(short_snap.total, 1);

    let pinyin_snap = query_window_snapshot(
        &db,
        &LibraryQuery {
            search: Some("zjl".to_string()),
            ..Default::default()
        },
    )
    .expect("pinyin trigram query");
    assert_eq!(pinyin_snap.total, 1);
}

#[test]
fn genre_dag_prevents_cycles_and_resolves_descendants() {
    let db = TwilightDb::open_in_memory().expect("open db");
    seed_builtin_genres(&db).expect("seed builtin genres");
    db.write(|tx| {
        tx.execute(
            "INSERT INTO music_genres(id, slug, name, is_builtin, description, created_at, updated_at)
             VALUES ('genre:post-rock', 'post-rock', 'Post-Rock', 0, '', 0, 0),
                    ('genre:math-rock', 'math-rock', 'Math Rock', 0, '', 0, 0)",
            [],
        )?;
        Ok(())
    })
    .expect("insert custom genres");

    add_genre_edge(&db, "genre:rock", "genre:post-rock").expect("edge 1");
    add_genre_edge(&db, "genre:post-rock", "genre:math-rock").expect("edge 2");

    let descendants = resolve_genre_descendants(&db, "genre:rock").expect("descendants");
    assert_eq!(
        descendants,
        vec![
            "genre:rock".to_string(),
            "genre:metal".to_string(),
            "genre:post-rock".to_string(),
            "genre:punk".to_string(),
            "genre:math-rock".to_string()
        ]
    );

    let cycle = add_genre_edge(&db, "genre:math-rock", "genre:rock");
    assert!(matches!(cycle, Err(DbError::InvalidArgument(_))));
}
