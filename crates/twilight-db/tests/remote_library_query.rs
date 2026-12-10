use serde_json::{Value, json};
use twilight_db::{
    TwilightDb,
    library::{TrackInput, get_track_by_id, upsert_tracks},
    remote_library::query_plan,
};

fn track(id: &str, title: &str, path: &str) -> TrackInput {
    TrackInput {
        id: id.into(),
        source: "local".into(),
        title: title.into(),
        artist: "Echo".into(),
        album: "Album".into(),
        file_path: path.into(),
        codec: "flac".into(),
        is_lossless: true,
        ..Default::default()
    }
}

fn ids(db: &TwilightDb, query: &Value) -> Vec<String> {
    query_plan(db, query, None)
        .unwrap()
        .0
        .into_iter()
        .map(|(_, track)| track["id"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn group_query_keeps_the_original_banned_source_penalty() {
    let db = TwilightDb::open_in_memory().unwrap();
    let mut banned = track("a", "Night", "D:/Music/a.flac");
    banned.source_payload_json = Some(json!({"banned":true}).to_string());
    upsert_tracks(&db, &[banned, track("b", "Night", "D:/Music/b.flac")]).unwrap();

    let query = json!({"search":"Night","sort":"unifiedSearch"});
    assert_eq!(ids(&db, &query), ["b", "a"]);
    let (plan, selected) = query_plan(&db, &query, Some("a")).unwrap();
    assert_eq!(selected, 1);
    assert_eq!(plan[selected].1["banned"], true);

    // An empty unified query still uses the original metadata order, without
    // applying a personal relevance score when there is no search term.
    assert_eq!(ids(&db, &json!({"sort":"unifiedSearch"})), ["a", "b"]);
}

#[test]
fn group_query_corrects_inside_the_requested_scope_despite_an_external_filename_match() {
    let db = TwilightDb::open_in_memory().unwrap();
    let mut inside = track("inside", "Hello", "D:/Scoped/hello.flac");
    inside.sample_rate = Some(96_000);
    inside.bits_per_sample = Some(24);
    let mut outside = track("outside", "Noise", "D:/Other/helo.mp3");
    outside.artist = "Other".into();
    outside.album = "Elsewhere".into();
    outside.codec = "mp3".into();
    outside.is_lossless = false;
    outside.sample_rate = Some(44_100);
    outside.bits_per_sample = Some(16);
    upsert_tracks(&db, &[inside, outside]).unwrap();
    let album = get_track_by_id(&db, "inside").unwrap().unwrap().album_key;
    let base = json!({"search":"helo","sort":"unifiedSearch","searchFileName":true});

    // Without a scope restriction the exact filename match must win.
    assert_eq!(ids(&db, &base), ["outside"]);
    for scope in [
        json!({"artist":"Echo"}),
        json!({"albumId":album}),
        json!({"filters":{"lossless":true}}),
        json!({"filters":{"sampleRate":96000}}),
        json!({"filters":{"bitDepth":24}}),
        json!({"folder":"D:/Scoped"}),
        json!({"ids":["inside"]}),
    ] {
        let mut query = base.clone();
        query
            .as_object_mut()
            .unwrap()
            .extend(scope.as_object().unwrap().clone());
        assert_eq!(ids(&db, &query), ["inside"], "scope: {scope}");
    }
    let literal = json!({"search":"helo","sort":"unifiedSearch","searchFileName":true,"artist":"Echo","searchLiteral":true});
    assert!(matches!(
        query_plan(&db, &literal, None),
        Err(twilight_db::DbError::NotFound(_))
    ));
}

#[test]
fn group_query_prefers_only_the_exact_canonical_source_identity() {
    let db = TwilightDb::open_in_memory().unwrap();
    let first = track("a", "Night", "D:/Music/Shared.flac");
    let mut second = track("b", "Night", "D:/Music/Shared.flac");
    second.cue_start_sec = Some(0.);
    second.cue_end_sec = Some(60.);
    second.source_payload_json = Some(json!({"subTrack":"chapter-1"}).to_string());
    let mut third = track("c", "Night", "D:/Music/Shared.flac");
    third.cue_start_sec = Some(60.);
    third.cue_end_sec = Some(120.);
    third.source_payload_json = Some(json!({"subTrack":"chapter-2"}).to_string());
    upsert_tracks(&db, &[first, second, third]).unwrap();

    let canonical =
        r#"["local","d:/music/shared.flac","chapter-2",{"startSeconds":60,"endSeconds":120}]"#;
    assert_eq!(
        ids(
            &db,
            &json!({"search":"Night","sort":"unifiedSearch","preferredSources":[canonical]})
        ),
        ["c", "a", "b"]
    );
    let portable = get_track_by_id(&db, "c").unwrap().unwrap().portable_path;
    for non_matching in [
        "c",
        portable.as_str(),
        "D:/Music/Shared.flac",
        r#"["local","d:/music/shared.flac","chapter-1",{"startSeconds":60,"endSeconds":120}]"#,
        r#"["ncm","c"]"#,
    ] {
        assert_eq!(
            ids(
                &db,
                &json!({"search":"Night","sort":"unifiedSearch","preferredSources":[non_matching]})
            ),
            ["a", "b", "c"],
            "preference: {non_matching}"
        );
    }
}
