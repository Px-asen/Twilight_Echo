use serde_json::{Value, json};
use twilight_db::{
    TwilightDb,
    music_identity::ncm_artist::{self, NcmCredit, NcmKnown, NcmQuery, NcmScope, NcmSong},
};

const ALL: NcmScope = NcmScope {
    new_imports: true,
    history: true,
};
const WEAK: (&[&str], &[&str]) = (&["name", "duration"], &["artist_credit"]);
const FULL: (&[&str], &[&str]) = (&["name", "artist_credit", "duration"], &[]);

fn exec(db: &TwilightDb, sql: &str) {
    db.write(|c| {
        c.execute_batch(sql)?;
        Ok(())
    })
    .unwrap()
}
fn col(db: &TwilightDb, sql: &str) -> Option<String> {
    db.read(|c| {
        Ok(c.query_row(sql, [], |r| r.get::<_, Option<String>>(0))
            .unwrap_or(None))
    })
    .unwrap()
}
fn ncm_ref(db: &TwilightDb, target: &str) -> Option<String> {
    col(
        db,
        &format!(
            "SELECT value FROM metadata_identity_refs WHERE provider='ncm' AND kind='artist' AND target_id='{target}'"
        ),
    )
}
/// An artist entry, confirmed to `target` when one is given.
fn artist(db: &TwilightDb, entity: &str, name: &str, target: Option<&str>) {
    let mut sql = format!(
        "INSERT INTO catalog_entities VALUES('{entity}','artist','{name}','{name}','source');
         INSERT INTO metadata_identification_schedule(entity_id,origin) VALUES('{entity}','new');"
    );
    if let Some(t) = target {
        sql += &format!(
            "INSERT OR IGNORE INTO identity_targets VALUES('{t}','internal','artist','{t}','{name}');
             INSERT INTO metadata_identity_links VALUES('l{entity}','{entity}','artist',1,'{t}','confirmed');"
        );
    }
    exec(db, &sql);
}
/// A recording `r{id}` on the release "Album", credited to `artists`; `extra` adds to or
/// replaces fields of its source payload, whose title is `id` otherwise.
fn recording(db: &TwilightDb, id: &str, artists: &[&str], extra: Value) {
    let mut payload =
        json!({"title":id,"artists":artists.iter().map(|a| json!({"name":a})).collect::<Vec<_>>()});
    for (k, v) in extra.as_object().into_iter().flatten() {
        payload[k] = v.clone();
    }
    let mut sql = format!(
        "INSERT OR IGNORE INTO catalog_entities VALUES('a1','release','Album','','source');
         INSERT INTO catalog_entities VALUES('r{id}','recording','{id}','','source');
         INSERT INTO catalog_sources VALUES('s{id}','[\"qq\",\"s{id}\"]','qq','qq:s{id}','r{id}','a1','ka1','{payload}','indexed');
         INSERT INTO catalog_memberships VALUES('lib','s{id}');"
    );
    for a in artists {
        sql += &format!("INSERT INTO catalog_source_artists VALUES('s{id}','{a}');");
    }
    exec(db, &sql);
}
/// The owner's match of recording `r{id}` to the NetEase `songs`, titled `name` on NetEase.
fn candidate(
    db: &TwilightDb,
    id: &str,
    songs: &[&str],
    (matches, conflicts): (&[&str], &[&str]),
    name: Option<&str>,
) {
    let refs: Vec<Value> = songs
        .iter()
        .map(|s| json!({"provider":"ncm","kind":"recording","idType":"native","value":format!("ncm:{s}")}))
        .collect();
    let mut candidate = json!({"provider":"ncm","references":refs,"suppressed":false,
        "evidence":{"origin":"search","matches":matches,"conflicts":conflicts}});
    if let Some(name) = name {
        candidate["name"] = json!(name);
    }
    exec(
        db,
        &format!(
            "INSERT INTO metadata_identity_candidates(id,entity_id,kind,candidate_key,state,revision,payload)
               VALUES('k{id}','r{id}','recording','key{id}','candidate',1,'{candidate}');"
        ),
    );
}
/// A recording credited to `artists` that the owner matched to the NetEase `songs`.
fn song(db: &TwilightDb, id: &str, artists: &[&str], songs: &[&str], evidence: (&[&str], &[&str])) {
    recording(db, id, artists, json!({}));
    candidate(db, id, songs, evidence, None);
}
fn credit(id: &str, name: &str) -> NcmCredit {
    NcmCredit {
        id: id.to_string(),
        name: name.to_string(),
        aliases: vec![],
    }
}
fn credits(list: &[(&str, &[(&str, &str)])]) -> NcmKnown {
    NcmKnown {
        songs: list
            .iter()
            .map(|(song, c)| {
                let credits = c.iter().map(|(id, name)| credit(id, name)).collect();
                (
                    song.to_string(),
                    NcmSong {
                        credits,
                        ..Default::default()
                    },
                )
            })
            .collect(),
        searched: Default::default(),
    }
}
/// A song NetEase's search returned.
fn found(title: &str, seconds: u64, album: &str, credits: Vec<NcmCredit>) -> NcmSong {
    NcmSong {
        credits,
        title: Some(title.to_string()),
        duration_ms: Some(seconds * 1000),
        album: Some(album.to_string()),
    }
}
fn matches(db: &TwilightDb, entity: &str) -> Vec<String> {
    let receipt: Value = serde_json::from_str(
        &col(
            db,
            &format!(
                "SELECT payload FROM metadata_identity_candidates WHERE entity_id='{entity}' AND state='confirmed'"
            ),
        )
        .unwrap(),
    )
    .unwrap();
    receipt["evidence"]["matches"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect()
}
/// Alice is confirmed to `A` and credited on two recordings the owner matched to NetEase.
fn library() -> TwilightDb {
    let db = TwilightDb::open_in_memory().unwrap();
    artist(&db, "alice", "Alice", Some("A"));
    song(&db, "1", &["alice"], &["501"], WEAK);
    song(&db, "2", &["alice"], &["502"], WEAK);
    db
}

#[test]
fn credits_on_two_matched_songs_attach_the_netease_artist() {
    let db = library();
    assert_eq!(ncm_artist::songs(&db, ALL).unwrap(), vec!["501", "502"]);
    let known = credits(&[
        ("501", &[("9001", "Alice"), ("9002", "Bob")]),
        ("502", &[("9001", "ＡＬＩＣＥ ")]),
    ]);
    let report = ncm_artist::confirm(&db, ALL, &known, 10).unwrap();
    assert_eq!(
        (report.confirmed, report.attached, report.skipped),
        (0, 1, 0)
    );
    assert_eq!(ncm_ref(&db, "A").as_deref(), Some("9001"));
    let receipt: Value = serde_json::from_str(
        &col(&db, "SELECT payload FROM metadata_identity_candidates WHERE entity_id='alice' AND state='confirmed'").unwrap(),
    )
    .unwrap();
    assert_eq!(receipt["matcherVersion"], "ncm-song-credits-v2");
    assert_eq!(
        receipt["evidence"]["verification"]["method"],
        "ncm_song_credits"
    );
    assert!(
        receipt["evidence"]["matches"]
            .as_array()
            .unwrap()
            .contains(&json!("distinct_recordings"))
    );
    // Settled: the identity carries the reference, so nothing is asked for again.
    assert!(ncm_artist::songs(&db, ALL).unwrap().is_empty());
    let again = ncm_artist::confirm(&db, ALL, &known, 11).unwrap();
    assert_eq!((again.attached, again.skipped), (0, 0));
}

#[test]
fn one_song_needs_a_match_on_the_whole_credit() {
    let db = TwilightDb::open_in_memory().unwrap();
    artist(&db, "alice", "Alice", Some("A"));
    song(&db, "1", &["alice"], &["501"], WEAK);
    let known = credits(&[("501", &[("9001", "Alice")])]);
    ncm_artist::confirm(&db, ALL, &known, 10).unwrap();
    assert_eq!(ncm_ref(&db, "A"), None);
    song(&db, "2", &["alice"], &["502"], FULL);
    let known = credits(&[("501", &[("9001", "Alice")]), ("502", &[("9001", "Alice")])]);
    ncm_artist::confirm(&db, ALL, &known, 11).unwrap();
    assert_eq!(ncm_ref(&db, "A").as_deref(), Some("9001"));
}

#[test]
fn weak_or_unread_evidence_proves_nothing() {
    let db = library();
    // A song not read yet leaves the identity undecided.
    let partial = credits(&[("501", &[("9001", "Alice")])]);
    ncm_artist::confirm(&db, ALL, &partial, 10).unwrap();
    assert_eq!(ncm_ref(&db, "A"), None);
    // Only a credit under the identity's own spelling counts, never a similar one.
    let similar = credits(&[
        ("501", &[("9001", "Alicia")]),
        ("502", &[("9001", "Alice M")]),
    ]);
    ncm_artist::confirm(&db, ALL, &similar, 11).unwrap();
    assert_eq!(ncm_ref(&db, "A"), None);
    // Title-only matches and other disagreements do not count.
    let db = TwilightDb::open_in_memory().unwrap();
    artist(&db, "alice", "Alice", Some("A"));
    song(&db, "1", &["alice"], &["501"], (&["name"], &["duration"]));
    song(
        &db,
        "2",
        &["alice"],
        &["502"],
        (&["name", "duration"], &["name"]),
    );
    assert!(ncm_artist::songs(&db, ALL).unwrap().is_empty());
}

#[test]
fn two_netease_artists_under_one_spelling_are_a_conflict() {
    let db = library();
    let known = credits(&[("501", &[("9001", "Alice")]), ("502", &[("9003", "Alice")])]);
    let report = ncm_artist::confirm(&db, ALL, &known, 10).unwrap();
    assert_eq!((report.attached, report.skipped), (0, 1));
    assert_eq!(ncm_ref(&db, "A"), None);
}

#[test]
fn an_id_claimed_by_two_identities_proves_neither() {
    let db = library();
    artist(&db, "alice2", "Alice", Some("B"));
    song(&db, "3", &["alice2"], &["503"], FULL);
    let known = credits(&[
        ("501", &[("9001", "Alice")]),
        ("502", &[("9001", "Alice")]),
        ("503", &[("9001", "Alice")]),
    ]);
    let report = ncm_artist::confirm(&db, ALL, &known, 10).unwrap();
    assert_eq!((report.attached, report.skipped), (0, 2));
    assert_eq!((ncm_ref(&db, "A"), ncm_ref(&db, "B")), (None, None));
    // Nor is an ID another identity already carries moved to this one.
    let db = library();
    exec(
        &db,
        "INSERT INTO identity_targets VALUES('C','internal','artist','C','Alice');
         INSERT INTO metadata_identity_refs VALUES('ncm','artist','native','9001','C');",
    );
    let known = credits(&[("501", &[("9001", "Alice")]), ("502", &[("9001", "Alice")])]);
    ncm_artist::confirm(&db, ALL, &known, 10).unwrap();
    assert_eq!(ncm_ref(&db, "A"), None);
}

#[test]
fn unresolved_entries_and_user_decisions_are_left_alone() {
    let db = TwilightDb::open_in_memory().unwrap();
    artist(&db, "alice", "Alice", None);
    song(&db, "1", &["alice"], &["501"], FULL);
    song(&db, "2", &["alice"], &["502"], FULL);
    let known = credits(&[("501", &[("9001", "Alice")]), ("502", &[("9001", "Alice")])]);
    let report = ncm_artist::confirm(&db, ALL, &known, 10).unwrap();
    assert_eq!((report.confirmed, report.attached), (0, 0));
    assert_eq!(
        col(
            &db,
            "SELECT state FROM metadata_identity_links WHERE entity_id='alice'"
        ),
        None
    );
    // A reference the user detached from this entry is not attached again.
    let db = library();
    exec(
        &db,
        "INSERT INTO metadata_identity_suppressions VALUES('alice','artist','ncm','native','9001','detached',1);",
    );
    let report = ncm_artist::confirm(&db, ALL, &known, 10).unwrap();
    assert_eq!((report.attached, report.skipped), (0, 1));
    assert_eq!(ncm_ref(&db, "A"), None);
}

#[test]
fn a_different_netease_link_from_musicbrainz_wins() {
    let db = library();
    exec(
        &db,
        r#"INSERT INTO metadata_facts VALUES('A','platform.ncm','introduction','und','{"field":"introduction","attribution":{"externalId":"7777"}}');"#,
    );
    let known = credits(&[("501", &[("9001", "Alice")]), ("502", &[("9001", "Alice")])]);
    let report = ncm_artist::confirm(&db, ALL, &known, 10).unwrap();
    assert_eq!((report.attached, report.skipped), (0, 1));
    assert_eq!(ncm_ref(&db, "A"), None);
}

#[test]
fn only_enabled_scopes_are_identified() {
    let db = library();
    let off = NcmScope {
        new_imports: false,
        history: false,
    };
    assert!(ncm_artist::songs(&db, off).unwrap().is_empty());
    let known = credits(&[("501", &[("9001", "Alice")]), ("502", &[("9001", "Alice")])]);
    ncm_artist::confirm(&db, off, &known, 10).unwrap();
    assert_eq!(ncm_ref(&db, "A"), None);
}

#[test]
fn ids_are_plain_numbers() {
    for ok in ["1", "9001", "1234567890123456"] {
        assert!(ncm_artist::native_id(ok), "{ok}");
    }
    for bad in ["", "0", "012", "12a", "ncm:1", "12345678901234567"] {
        assert!(!ncm_artist::native_id(bad), "{bad}");
    }
}

#[test]
fn artist_page_skips_netease_placeholder_photos() {
    use twilight_db::album_browse::collection_artwork::platform_portrait_shown as shown;
    let real = "https://p1.music.126.net/abc==/109951168000000000.jpg";
    let grey = "https://p3.music.126.net/6y-UleORITEDbvrOLV0Q8A==/5639395138885805.jpg";
    let grey2 = "https://p4.music.126.net/x==/18686200114669622.jpg";
    assert!(shown("platform.ncm", real));
    assert!(!shown("platform.ncm", grey));
    assert!(!shown("platform.ncm", grey2));
    // Other sources keep their own checks.
    assert!(shown("commons", grey));
}

#[test]
fn the_musicbrainz_name_of_the_identity_counts_as_its_own() {
    let db = TwilightDb::open_in_memory().unwrap();
    artist(&db, "cam", "Camellia", Some("C"));
    song(&db, "1", &["cam"], &["601"], WEAK);
    song(&db, "2", &["cam"], &["602"], WEAK);
    let name = |mbid: &str, value: &str| {
        json!({"field":"name","value":value,"language":"und",
            "attribution":{"provider":"musicbrainz","externalId":mbid}})
        .to_string()
    };
    exec(
        &db,
        &format!(
            "INSERT INTO metadata_identity_refs VALUES('musicbrainz','artist','mbid','m-cam','C');
             INSERT INTO metadata_facts VALUES('C','musicbrainz','name','und','{}');",
            name("m-cam", "かめりあ")
        ),
    );
    let known = credits(&[
        ("601", &[("999238", "かめりあ"), ("15021", "ななひら")]),
        ("602", &[("999238", "かめりあ")]),
    ]);
    let report = ncm_artist::confirm(&db, ALL, &known, 10).unwrap();
    assert_eq!((report.attached, report.skipped), (1, 0));
    assert_eq!(ncm_ref(&db, "C").as_deref(), Some("999238"));
}

#[test]
fn a_musicbrainz_name_from_a_link_the_identity_no_longer_has_does_not_count() {
    let db = TwilightDb::open_in_memory().unwrap();
    artist(&db, "cam", "Camellia", Some("C"));
    song(&db, "1", &["cam"], &["601"], WEAK);
    song(&db, "2", &["cam"], &["602"], WEAK);
    let fact = json!({"field":"name","value":"かめりあ","language":"und",
        "attribution":{"provider":"musicbrainz","externalId":"m-old"}})
    .to_string();
    exec(
        &db,
        &format!(
            "INSERT INTO metadata_identity_refs VALUES('musicbrainz','artist','mbid','m-cam','C');
             INSERT INTO metadata_facts VALUES('C','musicbrainz','name','und','{fact}');"
        ),
    );
    let known = credits(&[
        ("601", &[("999238", "かめりあ")]),
        ("602", &[("999238", "かめりあ")]),
    ]);
    let report = ncm_artist::confirm(&db, ALL, &known, 10).unwrap();
    assert_eq!((report.attached, report.skipped), (0, 0));
    assert_eq!(ncm_ref(&db, "C"), None);
}

#[test]
fn titles_are_compared_without_featured_artists() {
    for (a, b) in [
        ("グランドエスケープ (feat. 三浦透子)", "グランドエスケープ"),
        ("腐れ外道とチョコレゐト feat.初音ミク (feat. 初音ミク)", "腐れ外道とチョコレゐト"),
        ("Song [ft. X] ", "song"),
        ("Song （feat. X）", "Song featuring X"),
    ] {
        assert_eq!(ncm_artist::title_key(a), ncm_artist::title_key(b), "{a}");
    }
    for (a, b) in [("Song (Remix)", "Song"), ("Defeat", "De"), ("feat. X", "")] {
        assert_ne!(ncm_artist::title_key(a), ncm_artist::title_key(b), "{a}");
    }
}

#[test]
fn an_owner_match_disputing_only_a_featured_artist_part_counts() {
    let db = TwilightDb::open_in_memory().unwrap();
    artist(&db, "pino", "Pinocchio", Some("P"));
    let weak = (&["duration"][..], &["name", "artist_credit"][..]);
    recording(
        &db,
        "1",
        &["pino"],
        json!({"title":"腐れ外道とチョコレゐト feat.初音ミク (feat. 初音ミク)"}),
    );
    candidate(&db, "1", &["801"], weak, Some("腐れ外道とチョコレゐト"));
    recording(&db, "2", &["pino"], json!({"title":"Song (feat. Miku)"}));
    candidate(&db, "2", &["802"], weak, Some("Song"));
    // A title that differs past the featured part is another song, and a length that did not
    // agree rules a match out whatever the title.
    recording(&db, "3", &["pino"], json!({"title":"Third"}));
    candidate(&db, "3", &["803"], weak, Some("Third (Remix)"));
    recording(&db, "4", &["pino"], json!({"title":"Fourth"}));
    candidate(&db, "4", &["804"], (&[], &["name", "duration"]), Some("Fourth"));
    assert_eq!(ncm_artist::songs(&db, ALL).unwrap(), vec!["801", "802"]);
    let known = credits(&[
        ("801", &[("9101", "Pinocchio")]),
        ("802", &[("9101", "Pinocchio"), ("9102", "Miku")]),
    ]);
    let report = ncm_artist::confirm(&db, ALL, &known, 10).unwrap();
    assert_eq!((report.attached, report.skipped), (1, 0));
    assert_eq!(ncm_ref(&db, "P").as_deref(), Some("9101"));
}

#[test]
fn a_netease_alias_spelled_like_the_credit_counts() {
    let db = library();
    let mut known = credits(&[("501", &[]), ("502", &[])]);
    for s in known.songs.values_mut() {
        s.credits = vec![NcmCredit {
            id: "9001".into(),
            name: "アリス".into(),
            aliases: vec!["Ａｌｉｃｅ".into()],
        }];
    }
    let report = ncm_artist::confirm(&db, ALL, &known, 10).unwrap();
    assert_eq!((report.attached, report.skipped), (1, 0));
    assert_eq!(ncm_ref(&db, "A").as_deref(), Some("9001"));
}

/// RADWIMPS is credited on one recording the owner found no NetEase song for.
fn searched_library() -> TwilightDb {
    let db = TwilightDb::open_in_memory().unwrap();
    artist(&db, "rad", "RADWIMPS", Some("R"));
    recording(
        &db,
        "1",
        &["rad"],
        json!({"title":"グランドエスケープ (feat. 三浦透子)","duration":180.4,"album":"天気の子 - Single"}),
    );
    db
}

#[test]
fn recordings_without_an_owner_match_are_searched_for() {
    let db = searched_library();
    assert_eq!(
        ncm_artist::queries(&db, ALL).unwrap(),
        vec![NcmQuery {
            recording: "r1".into(),
            keywords: "グランドエスケープ RADWIMPS".into(),
        }]
    );
    // Only recordings with a length can be checked against a search result.
    recording(&db, "2", &["rad"], json!({"title":"No Length"}));
    for i in 3..=6 {
        recording(&db, &i.to_string(), &["rad"], json!({"duration":200}));
    }
    let wanted: Vec<String> = ncm_artist::queries(&db, ALL)
        .unwrap()
        .into_iter()
        .map(|q| q.recording)
        .collect();
    assert_eq!(wanted, vec!["r1", "r3", "r4"]);
    // Every identity gets its first search before any gets a second.
    artist(&db, "bob", "Bob", Some("B"));
    recording(&db, "7", &["bob"], json!({"duration":100}));
    recording(&db, "8", &["bob"], json!({"duration":100}));
    let wanted: Vec<String> = ncm_artist::queries(&db, ALL)
        .unwrap()
        .into_iter()
        .map(|q| q.recording)
        .collect();
    assert_eq!(wanted, vec!["r7", "r1", "r8", "r3", "r4"]);
    // An identity some source already gave a picture waits until the others are searched for.
    exec(
        &db,
        "INSERT INTO metadata_facts VALUES('B','apple','artwork','und','{}');",
    );
    let wanted: Vec<String> = ncm_artist::queries(&db, ALL)
        .unwrap()
        .into_iter()
        .map(|q| q.recording)
        .collect();
    assert_eq!(wanted, vec!["r1", "r3", "r4", "r7", "r8"]);
    // Two recordings the owner matched settle the question without a search.
    let db = library();
    recording(&db, "3", &["alice"], json!({"duration":200}));
    assert!(ncm_artist::queries(&db, ALL).unwrap().is_empty());
    // And so does a reference the identity carries.
    let db = searched_library();
    exec(
        &db,
        "INSERT INTO metadata_identity_refs VALUES('ncm','artist','native','9201','R');",
    );
    assert!(ncm_artist::queries(&db, ALL).unwrap().is_empty());
}

#[test]
fn one_searched_song_on_the_library_album_attaches() {
    let db = searched_library();
    let mut known = NcmKnown::default();
    known
        .searched
        .insert("r1".into(), vec!["701".into(), "702".into()]);
    known.songs.insert(
        "701".into(),
        found(
            "グランドエスケープ",
            181,
            "天気の子",
            vec![credit("9201", "RADWIMPS"), credit("9202", "三浦透子")],
        ),
    );
    // Another RADWIMPS under the same name, on a version that is not this recording.
    known.songs.insert(
        "702".into(),
        found(
            "グランドエスケープ (Movie edit) feat.三浦透子",
            181,
            "天気の子",
            vec![credit("9299", "RADWIMPS")],
        ),
    );
    let report = ncm_artist::confirm(&db, ALL, &known, 10).unwrap();
    assert_eq!((report.attached, report.skipped), (1, 0));
    assert_eq!(ncm_ref(&db, "R").as_deref(), Some("9201"));
    let m = matches(&db, "rad");
    assert!(m.contains(&"recording_album".into()) && !m.contains(&"distinct_recordings".into()));
}

#[test]
fn a_searched_song_must_agree_on_title_length_and_album() {
    let rad = || vec![credit("9201", "RADWIMPS")];
    for song in [
        found("グランドエスケープ", 181, "Other Album", rad()),
        found("グランドエスケープ", 184, "天気の子", rad()),
        found("Grand Escape", 181, "天気の子", rad()),
        NcmSong {
            title: None,
            ..found("", 181, "天気の子", rad())
        },
    ] {
        let db = searched_library();
        let mut known = NcmKnown::default();
        known.searched.insert("r1".into(), vec!["701".into()]);
        known.songs.insert("701".into(), song.clone());
        ncm_artist::confirm(&db, ALL, &known, 10).unwrap();
        assert_eq!(ncm_ref(&db, "R"), None, "{song:?}");
    }
    // A song found for one recording says nothing about another.
    let db = searched_library();
    let mut known = NcmKnown::default();
    known.searched.insert("r9".into(), vec!["701".into()]);
    known.songs.insert(
        "701".into(),
        found("グランドエスケープ", 181, "天気の子", rad()),
    );
    ncm_artist::confirm(&db, ALL, &known, 10).unwrap();
    assert_eq!(ncm_ref(&db, "R"), None);
}

#[test]
fn two_searched_recordings_attach_without_an_album() {
    let db = searched_library();
    recording(
        &db,
        "2",
        &["rad"],
        json!({"title":"前前前世","duration":285,"album":"君の名は。"}),
    );
    let mut known = NcmKnown::default();
    known.searched.insert("r1".into(), vec!["701".into()]);
    known.searched.insert("r2".into(), vec!["702".into()]);
    let rad = || vec![credit("9201", "RADWIMPS")];
    known.songs.insert(
        "701".into(),
        found("グランドエスケープ", 180, "Best Of", rad()),
    );
    known
        .songs
        .insert("702".into(), found("前前前世 (movie ver.)", 285, "Best Of", rad()));
    ncm_artist::confirm(&db, ALL, &known, 10).unwrap();
    assert_eq!(ncm_ref(&db, "R"), None);
    known
        .songs
        .insert("702".into(), found("前前前世", 286, "Best Of", rad()));
    ncm_artist::confirm(&db, ALL, &known, 11).unwrap();
    assert_eq!(ncm_ref(&db, "R").as_deref(), Some("9201"));
    assert!(matches(&db, "rad").contains(&"distinct_recordings".into()));
}

#[test]
fn a_name_with_an_alias_in_brackets_is_the_same_artist() {
    let db = TwilightDb::open_in_memory().unwrap();
    artist(&db, "chroma", "黒魔 (Chroma)", Some("C"));
    song(&db, "1", &["chroma"], &["501"], WEAK);
    song(&db, "2", &["chroma"], &["502"], WEAK);
    artist(&db, "ryo", "ryo", Some("R"));
    song(&db, "3", &["ryo"], &["503"], WEAK);
    song(&db, "4", &["ryo"], &["504"], WEAK);
    // A character with the voice actor in brackets is not the voice actor, nor the
    // character alone.
    artist(&db, "kaguya", "かぐや (CV: 夏吉ゆうこ)", Some("K"));
    song(&db, "5", &["kaguya"], &["505"], WEAK);
    song(&db, "6", &["kaguya"], &["506"], WEAK);
    let known = credits(&[
        ("501", &[("9001", "黒魔")]),
        ("502", &[("9001", "黒魔")]),
        // What the brackets hold, on its own, is not the artist: here it is the group.
        ("503", &[("9101", "ryo (supercell)"), ("9102", "supercell")]),
        ("504", &[("9101", "ryo（supercell）")]),
        ("505", &[("9201", "かぐや"), ("9202", "夏吉ゆうこ")]),
        ("506", &[("9201", "かぐや"), ("9202", "夏吉ゆうこ")]),
    ]);
    let report = ncm_artist::confirm(&db, ALL, &known, 10).unwrap();
    assert_eq!((report.attached, report.skipped), (2, 0));
    assert_eq!(ncm_ref(&db, "C").as_deref(), Some("9001"));
    assert_eq!(ncm_ref(&db, "R").as_deref(), Some("9101"));
    assert_eq!(ncm_ref(&db, "K"), None);
    // NetEase is searched for the name it credits, without the brackets.
    let db = TwilightDb::open_in_memory().unwrap();
    artist(&db, "chroma", "黒魔 (Chroma)", Some("C"));
    recording(&db, "1", &["chroma"], json!({"title":"Song","duration":200}));
    assert_eq!(ncm_artist::queries(&db, ALL).unwrap()[0].keywords, "song 黒魔");
}
