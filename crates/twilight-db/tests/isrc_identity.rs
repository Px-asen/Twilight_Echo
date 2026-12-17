use serde_json::{Value, json};
use twilight_db::{
    TwilightDb,
    music_identity::{
        IdentityScope,
        apple::{self, AppleCredits},
        isrc::{
            self, MbAppearance, MbCredit, MbData, MbMedium, MbRecording, MbRelease, MbTrack,
            PrintMatch, Printable,
        },
    },
};

const ALL: IdentityScope = IdentityScope {
    new_imports: true,
    history: true,
};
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
fn state(db: &TwilightDb, id: &str) -> Option<String> {
    col(
        db,
        &format!("SELECT state FROM metadata_identity_links WHERE entity_id='{id}'"),
    )
}
fn target(db: &TwilightDb, id: &str) -> Option<String> {
    col(
        db,
        &format!("SELECT target_id FROM metadata_identity_links WHERE entity_id='{id}'"),
    )
}
fn mb_ref(db: &TwilightDb, id: &str) -> Option<String> {
    col(
        db,
        &format!("SELECT r.value FROM metadata_identity_refs r JOIN metadata_identity_links l ON l.target_id=r.target_id WHERE l.entity_id='{id}' AND l.state='confirmed' AND r.provider='musicbrainz'"),
    )
}
fn evidence(db: &TwilightDb, id: &str) -> Value {
    let payload = col(
        db,
        &format!("SELECT payload FROM metadata_identity_candidates WHERE entity_id='{id}' AND candidate_key LIKE '%musicbrainz%'"),
    )
    .unwrap_or_else(|| panic!("no MusicBrainz candidate for {id}"));
    serde_json::from_str::<Value>(&payload).unwrap()["evidence"].clone()
}
fn mbid(n: u32) -> String {
    format!("00000000-0000-4000-8000-{n:012}")
}

struct File<'a> {
    id: &'a str,
    rec: &'a str,
    rel: &'a str,
    isrc: Option<&'a str>,
    track: u32,
    total: u32,
    secs: f64,
    /// (credit name, artist entity)
    credits: &'a [(&'a str, &'a str)],
    /// Apple song, album and artist IDs.
    apple: Option<(&'a str, &'a str, Option<&'a str>)>,
}
fn add(db: &TwilightDb, f: File) {
    let artists: Vec<Value> = f.credits.iter().map(|(n, _)| json!({"name":n})).collect();
    let mut tags = json!({"trackTotal":{"value":f.total},"discNumber":{"value":1}});
    if let Some(code) = f.isrc {
        tags["isrcs"] = json!([code]);
    }
    if let Some((song, album, artist)) = f.apple {
        let mut a = json!({"recordingId":song,"releaseId":album,"storefrontId":"143465"});
        if let Some(x) = artist {
            a["artistId"] = json!(x);
        }
        tags["apple"] = a;
    }
    let payload = json!({"title":f.id,"duration":f.secs,"trackNumber":f.track,"artists":artists,"identityTags":tags}).to_string();
    let mut sql = format!(
        "INSERT OR IGNORE INTO catalog_entities VALUES('{rec}','recording','{id}','','source'),('{rel}','release','Album','','source');
         INSERT INTO catalog_sources VALUES('{id}','[\"qq\",\"{id}\"]','qq','qq:{id}','{rec}','{rel}','k{rel}','{payload}','indexed');
         INSERT INTO catalog_memberships VALUES('lib','{id}');
         INSERT OR IGNORE INTO metadata_identification_schedule(entity_id,origin) VALUES('{rec}','new'),('{rel}','new');",
        id = f.id,
        rec = f.rec,
        rel = f.rel,
        payload = payload.replace('\'', "''"),
    );
    for (name, entity) in f.credits {
        let key = json!(["qq", f.rec, "name", name]).to_string();
        sql += &format!(
            "INSERT OR IGNORE INTO catalog_entities VALUES('{entity}','artist','{name}','{name}','source');
             INSERT INTO catalog_source_artists VALUES('{id}','{entity}');
             INSERT INTO catalog_aliases VALUES('source.artist','{key}','{entity}');
             INSERT OR IGNORE INTO metadata_identification_schedule(entity_id,origin) VALUES('{entity}','new');",
            id = f.id,
        );
    }
    exec(db, &sql);
}
fn file<'a>(id: &'a str, rec: &'a str, rel: &'a str, isrc: &'a str, secs: f64) -> File<'a> {
    File {
        id,
        rec,
        rel,
        isrc: Some(isrc),
        track: 1,
        total: 1,
        secs,
        credits: &[],
        apple: None,
    }
}

/// Album a1 (project p1): two files with ISRCs and a third without.
fn library(apple: bool) -> TwilightDb {
    let db = TwilightDb::open_in_memory().unwrap();
    let ids = |song, artist| apple.then_some((song, "2001", artist));
    add(
        &db,
        File {
            id: "s1",
            rec: "r1",
            rel: "a1",
            isrc: Some("JPAAA2400001"),
            track: 1,
            total: 3,
            secs: 200.0,
            credits: &[("Alice", "ar1")],
            apple: ids("1001", Some("3001")),
        },
    );
    add(
        &db,
        File {
            id: "s2",
            rec: "r2",
            rel: "a1",
            isrc: Some("JPAAA2400002"),
            track: 2,
            total: 3,
            secs: 180.0,
            credits: &[("Robert", "ar2")],
            apple: ids("1002", None),
        },
    );
    add(
        &db,
        File {
            id: "s3",
            rec: "r3",
            rel: "a1",
            isrc: None,
            track: 3,
            total: 3,
            secs: 150.0,
            credits: &[("Alice", "ar3")],
            apple: ids("1003", Some("3001")),
        },
    );
    exec(
        &db,
        "INSERT INTO catalog_entities VALUES('p1','album_project','Album','','source');
         INSERT INTO catalog_release_projects VALUES('a1','p1');
         INSERT INTO metadata_identification_schedule(entity_id,origin) VALUES('p1','new');",
    );
    db
}
fn credit(n: u32, credited: &str, name: &str, aliases: &[&str]) -> MbCredit {
    MbCredit {
        id: mbid(n),
        credited: credited.into(),
        name: name.into(),
        aliases: aliases.iter().map(|a| a.to_string()).collect(),
    }
}
/// The recording sits at `position` of a one-disc release with `tracks` tracks.
fn on(release: u32, group: u32, position: u32, tracks: u32) -> MbAppearance {
    MbAppearance {
        release: mbid(release),
        group: mbid(group),
        title: "Album".into(),
        tracks,
        medium: 1,
        medium_tracks: tracks,
        position,
    }
}
fn recording(n: u32, ms: i64, code: &str, credits: Vec<MbCredit>, on: Vec<MbAppearance>) -> MbRecording {
    MbRecording {
        id: mbid(n),
        title: format!("Song {n}"),
        length: Some(ms),
        isrcs: vec![code.into()],
        credits,
        appearances: on,
    }
}
/// MusicBrainz knows a1 as two editions of release group 200 that share the first two tracks.
fn answers() -> MbData {
    let mut d = MbData::default();
    d.isrcs.insert(
        "JPAAA2400001".into(),
        vec![recording(
            1,
            200_900,
            "JPAAA2400001",
            vec![credit(10, "Alice", "Alice", &[])],
            vec![on(100, 200, 1, 3), on(101, 200, 1, 3)],
        )],
    );
    d.isrcs.insert(
        "JPAAA2400002".into(),
        vec![recording(
            2,
            179_000,
            "JPAAA2400002",
            vec![credit(11, "Bob", "Bob", &["Robert", "ボブ"])],
            vec![on(100, 200, 2, 3), on(101, 200, 2, 3)],
        )],
    );
    d
}
fn edition(n: u32, third: (u32, i64)) -> MbRelease {
    let track = |position: u32, recording: u32, ms: i64| MbTrack {
        position,
        title: format!("Song {recording}"),
        length: Some(ms),
        recording: mbid(recording),
    };
    MbRelease {
        id: mbid(n),
        title: "Album".into(),
        group: mbid(200),
        barcode: String::new(),
        apple_albums: vec![],
        media: vec![MbMedium {
            position: 1,
            tracks: vec![
                track(1, 1, 200_900),
                track(2, 2, 179_000),
                track(3, third.0, third.1),
            ],
        }],
    }
}
fn with_tracklists(mut d: MbData) -> MbData {
    // Only the first edition has the third file's track at its length.
    d.releases.insert(mbid(100), Some(edition(100, (3, 150_500))));
    d.releases.insert(mbid(101), Some(edition(101, (4, 171_000))));
    d
}

#[test]
fn isrcs_prove_recordings_and_tracklists_place_the_album() {
    let db = library(false);
    let none = MbData::default();
    let need = isrc::pending(&db, ALL, &none, 10).unwrap();
    assert_eq!(need.isrcs, ["JPAAA2400001", "JPAAA2400002"]);
    assert!(need.releases.is_empty());
    // Nothing is settled before MusicBrainz has answered.
    assert_eq!(isrc::confirm(&db, ALL, &none, 10).unwrap().confirmed, 0);

    let report = isrc::confirm(&db, ALL, &answers(), 20).unwrap();
    // r1 r2, "Alice" by credit, "Robert" by alias.
    assert_eq!((report.confirmed, report.attached, report.skipped), (4, 0, 0));
    assert_eq!(mb_ref(&db, "r1"), Some(mbid(1)));
    assert_eq!(mb_ref(&db, "r2"), Some(mbid(2)));
    assert_eq!(mb_ref(&db, "ar1"), Some(mbid(10)));
    assert_eq!(mb_ref(&db, "ar2"), Some(mbid(11)));
    assert_eq!(evidence(&db, "ar2")["matches"], json!(["artist_alias", "isrc"]));
    // The third file has no ISRC: its credit is not proven, and the album waits for the
    // candidate editions' tracklists.
    assert_eq!(state(&db, "ar3"), None);
    assert_eq!(state(&db, "a1"), None);
    assert_eq!(state(&db, "p1"), None);
    let need = isrc::pending(&db, ALL, &answers(), 10).unwrap();
    assert!(need.isrcs.is_empty());
    assert_eq!(need.releases, [mbid(100), mbid(101)]);

    let full = with_tracklists(answers());
    let report = isrc::confirm(&db, ALL, &full, 30).unwrap();
    assert_eq!((report.confirmed, report.skipped), (2, 0));
    assert_eq!(mb_ref(&db, "a1"), Some(mbid(100)));
    assert_eq!(mb_ref(&db, "p1"), Some(mbid(200)));
    assert_eq!(
        evidence(&db, "a1")["matches"],
        json!(["isrc", "track_duration", "track_position"])
    );
    let audit: Value = serde_json::from_str(
        &col(&db, "SELECT evidence FROM metadata_identity_history h JOIN metadata_identity_links l ON l.id=h.link_id WHERE l.entity_id='r1'").unwrap(),
    )
    .unwrap();
    assert_eq!(audit["decision"], json!({"mode":"automatic","rule":"musicbrainz_isrc"}));
    let detail = twilight_db::music_identity::detail(&db, "a1").unwrap();
    assert_eq!(
        detail.link.unwrap().confirmation.unwrap().rule.as_deref(),
        Some("musicbrainz_isrc_tracklist")
    );
    assert_eq!(
        col(&db, "SELECT mbid FROM metadata_subjects WHERE id='ar1'"),
        Some(mbid(10))
    );
    // Running again changes nothing and asks nothing.
    let again = isrc::confirm(&db, ALL, &full, 40).unwrap();
    assert_eq!((again.confirmed, again.attached, again.skipped), (0, 0, 0));
    assert!(isrc::pending(&db, ALL, &full, 10).unwrap().is_empty());
}

#[test]
fn lengths_and_duplicates_that_disagree_stay_unresolved() {
    let db = TwilightDb::open_in_memory().unwrap();
    add(&db, file("s4", "r4", "a4", "JPAAA2400004", 240.0));
    add(&db, file("s5", "r5", "a5", "JPAAA2400005", 100.0));
    add(&db, file("s6", "r6", "a6", "JPAAA2400006", 200.0));
    let mut d = MbData::default();
    // Fifteen seconds off: another recording carries this ISRC in MusicBrainz.
    d.isrcs.insert(
        "JPAAA2400004".into(),
        vec![recording(4, 225_000, "JPAAA2400004", vec![], vec![on(104, 204, 1, 1)])],
    );
    // Two recordings in the same place: duplicates nobody can choose between.
    d.isrcs.insert(
        "JPAAA2400005".into(),
        vec![
            recording(5, 100_500, "JPAAA2400005", vec![], vec![on(105, 205, 1, 1)]),
            recording(6, 100_200, "JPAAA2400005", vec![], vec![on(105, 205, 1, 1)]),
        ],
    );
    // A different master three and a half seconds longer is still the same recording.
    d.isrcs.insert(
        "JPAAA2400006".into(),
        vec![recording(7, 203_500, "JPAAA2400006", vec![], vec![on(106, 206, 1, 1)])],
    );
    let report = isrc::confirm(&db, ALL, &d, 10).unwrap();
    assert_eq!(state(&db, "r4"), None);
    assert_eq!(state(&db, "a4"), None);
    assert_eq!(state(&db, "r5"), None);
    assert_eq!(mb_ref(&db, "r6"), Some(mbid(7)));
    assert_eq!(report.skipped, 1);
}

#[test]
fn artist_spellings_must_match_a_credit_of_the_proven_recording() {
    let db = TwilightDb::open_in_memory().unwrap();
    add(
        &db,
        File {
            credits: &[
                ("米津玄师", "x1"),
                ("Hata Motohiro", "x2"),
                ("Juggernaut", "x3"),
                ("Meg", "x4"),
                ("Carol feat. Dan", "x5"),
                ("Erin", "x6"),
            ],
            ..file("s7", "r7", "a7", "JPAAA2400007", 200.0)
        },
    );
    let mut d = MbData::default();
    d.isrcs.insert(
        "JPAAA2400007".into(),
        vec![recording(
            8,
            200_000,
            "JPAAA2400007",
            vec![
                credit(20, "米津玄師", "米津玄師", &["Kenshi Yonezu"]),
                credit(21, "秦基博", "秦基博", &["Motohiro Hata"]),
                credit(22, "Juggernaut.", "Juggernaut.", &[]),
                credit(23, "Meg & Dia", "Meg & Dia", &[]),
                credit(24, "Carol", "Carol", &[]),
                credit(25, "Dan", "Dan", &[]),
            ],
            vec![on(107, 207, 1, 1)],
        )],
    );
    isrc::confirm(&db, ALL, &d, 10).unwrap();
    // Script, word order and punctuation aside, these are the credited names.
    assert_eq!(mb_ref(&db, "x1"), Some(mbid(20)));
    assert_eq!(mb_ref(&db, "x2"), Some(mbid(21)));
    assert_eq!(mb_ref(&db, "x3"), Some(mbid(22)));
    assert_eq!(evidence(&db, "x1")["matches"], json!(["artist_spelling", "isrc"]));
    // Part of a duo, a combined credit, and a name nobody on the recording carries.
    assert_eq!(state(&db, "x4"), None);
    assert_eq!(state(&db, "x5"), None);
    assert_eq!(state(&db, "x6"), None);
}

#[test]
fn a_name_with_an_alias_in_brackets_matches_the_name_alone() {
    let db = TwilightDb::open_in_memory().unwrap();
    add(
        &db,
        File {
            credits: &[
                ("ryo (supercell)", "y1"),
                ("黒魔", "y2"),
                ("かぐや (CV: 夏吉ゆうこ)", "y3"),
                ("Carol (feat. Dan)", "y4"),
            ],
            ..file("s8", "r8", "a8", "JPAAA2400008", 200.0)
        },
    );
    let mut d = MbData::default();
    d.isrcs.insert(
        "JPAAA2400008".into(),
        vec![recording(
            9,
            200_000,
            "JPAAA2400008",
            vec![
                credit(30, "ryo", "ryo", &[]),
                credit(31, "supercell", "supercell", &[]),
                credit(32, "黒魔 (Chroma)", "黒魔", &["Chroma"]),
                credit(33, "かぐや", "かぐや", &[]),
                credit(34, "夏吉ゆうこ", "夏吉ゆうこ", &[]),
                credit(35, "Carol", "Carol", &[]),
            ],
            vec![on(108, 208, 1, 1)],
        )],
    );
    isrc::confirm(&db, ALL, &d, 10).unwrap();
    // The name before the brackets is the artist; the group in them is not.
    assert_eq!(mb_ref(&db, "y1"), Some(mbid(30)));
    assert_eq!(evidence(&db, "y1")["matches"], json!(["artist_bracket_alias", "isrc"]));
    assert_eq!(mb_ref(&db, "y2"), Some(mbid(32)));
    // A voice actor or a featured artist in brackets makes the credit someone else's.
    assert_eq!(state(&db, "y3"), None);
    assert_eq!(state(&db, "y4"), None);
}

#[test]
fn musicbrainz_ids_attach_to_store_identities() {
    let db = library(true);
    apple::confirm(&db, ALL, &AppleCredits::new(), 10).unwrap();
    let before: Vec<_> = ["r1", "a1", "p1", "ar1", "ar3"]
        .iter()
        .map(|id| target(&db, id).unwrap_or_else(|| panic!("{id} not confirmed by Apple")))
        .collect();
    // Both "Alice" credits carry the album artist's store ID, so they share one identity.
    assert_eq!(before[3], before[4]);
    let report = isrc::confirm(&db, ALL, &with_tracklists(answers()), 20).unwrap();
    // r1 r2 a1 p1 ar1 gain MusicBrainz IDs; "Robert" is new.
    assert_eq!((report.attached, report.confirmed, report.skipped), (5, 1, 0));
    for (i, id) in ["r1", "a1", "p1", "ar1", "ar3"].iter().enumerate() {
        assert_eq!(target(&db, id).as_ref(), Some(&before[i]), "{id} kept its identity");
    }
    assert_eq!(mb_ref(&db, "p1"), Some(mbid(200)));
    // The artist's other credit reaches the same MusicBrainz entry for portraits and biographies.
    assert_eq!(mb_ref(&db, "ar3"), Some(mbid(10)));
    assert_eq!(
        col(&db, "SELECT mbid FROM metadata_subjects WHERE id='ar3'"),
        Some(mbid(10))
    );
}

#[test]
fn user_decisions_are_kept() {
    let db = library(false);
    exec(
        &db,
        &format!(
            "INSERT INTO metadata_identity_suppressions VALUES('r1','recording','musicbrainz','mbid','{}','rejected',1);
             INSERT INTO metadata_identity_links VALUES('l2','r2','recording',4,NULL,'detached');",
            mbid(1)
        ),
    );
    let report = isrc::confirm(&db, ALL, &answers(), 10).unwrap();
    assert_eq!(report.skipped, 1);
    assert_eq!(state(&db, "r1"), None);
    assert_eq!(state(&db, "r2").as_deref(), Some("detached"));
    assert_eq!(mb_ref(&db, "r2"), None);
}

#[test]
fn reads_musicbrainz_answers() {
    assert_eq!(isrc::isrc("jp-u90-18-00001").as_deref(), Some("JPU901800001"));
    assert_eq!(isrc::isrc("JPU90180000"), None);
    assert_eq!(isrc::isrc("12U901800001"), None);
    let page = json!({"count":3,"recordings":[
        {"id":"0E1C4B9E-0D0A-4B4E-9B1A-7C1E0F9A1B01","title":"Lemon","length":255_000,
         "isrcs":["JPU901800001"],
         "artist-credit":[{"name":"米津玄師","artist":{"id":"0c1b9d2a-0000-4000-8000-000000000001","name":"米津玄師",
            "aliases":[{"name":"Kenshi Yonezu"},{"name":""}]}}],
         "releases":[{"id":"1a2b3c4d-0000-4000-8000-000000000002","title":"Lemon","track-count":2,
            "release-group":{"id":"1a2b3c4d-0000-4000-8000-000000000003"},
            "media":[{"position":1,"track-count":2,"track-offset":0}]}]},
        {"id":"not-an-id","title":"x","isrcs":["JPU901800002"]}
    ]});
    let asked = ["JPU901800001".to_string(), "JPU901800002".to_string()];
    let (found, complete) = isrc::parse_isrc_search(&page, &asked).unwrap();
    // Three results, two on the page: ask again in smaller batches.
    assert!(!complete);
    assert!(found["JPU901800002"].is_empty());
    let r = &found["JPU901800001"][0];
    assert_eq!(r.id, "0e1c4b9e-0d0a-4b4e-9b1a-7c1e0f9a1b01");
    assert_eq!(r.credits[0].aliases, ["Kenshi Yonezu"]);
    assert_eq!(
        (r.appearances[0].position, r.appearances[0].medium_tracks, r.appearances[0].tracks),
        (1, 2, 2)
    );
    assert_eq!(r.appearances[0].group, "1a2b3c4d-0000-4000-8000-000000000003");

    let release = isrc::parse_release(&json!({
        "id":"1a2b3c4d-0000-4000-8000-000000000002","title":"Lemon","barcode":"04547366356130",
        "release-group":{"id":"1a2b3c4d-0000-4000-8000-000000000003"},
        "relations":[{"url":{"resource":"https://music.apple.com/jp/album/lemon/1377033245"}},
                     {"url":{"resource":"https://example.com/album/1"}}],
        "media":[{"position":1,"tracks":[
            {"position":1,"title":"Lemon","length":255_000,"recording":{"id":"0e1c4b9e-0d0a-4b4e-9b1a-7c1e0f9a1b01"}},
            {"position":2,"title":"Paper Flower","length":null,"recording":{"id":"0e1c4b9e-0d0a-4b4e-9b1a-7c1e0f9a1b02","length":198_000}}]}]
    }))
    .unwrap();
    assert_eq!(release.barcode, "4547366356130");
    assert_eq!(release.apple_albums, ["1377033245"]);
    assert_eq!(release.media[0].tracks[1].length, Some(198_000));
}

/// A local file without ISRC: track `t{id}` at `d:/m/{id}.dsf`, by "Choir" (entity `c{id}`).
fn local(db: &TwilightDb, id: &str, secs: f64, track: Option<u32>) {
    let mut payload = json!({"title":id,"duration":secs,"artists":[{"name":"Choir"}],"identityTags":{}});
    if let Some(n) = track {
        payload["trackNumber"] = json!(n);
    }
    let key = json!(["local", format!("r{id}"), "name", "Choir"]).to_string();
    exec(
        db,
        &format!(
            "INSERT INTO tracks(id,logical_track_key,recording_key,sort_title_blob,sort_artist_blob,sort_album_blob,portable_path,duration) VALUES('t{id}','k{id}','k{id}',x'',x'',x'','d:/m/{id}.dsf',{secs});
             INSERT OR IGNORE INTO catalog_entities VALUES('r{id}','recording','{id}','','source'),('c{id}','artist','Choir','Choir','source');
             INSERT INTO catalog_sources VALUES('{id}','[\"local\",\"{id}\"]','local','t{id}','r{id}',NULL,NULL,'{payload}','indexed');
             INSERT INTO catalog_memberships VALUES('lib','{id}');
             INSERT INTO catalog_source_artists VALUES('{id}','c{id}');
             INSERT INTO catalog_aliases VALUES('source.artist','{key}','c{id}');
             INSERT OR IGNORE INTO metadata_identification_schedule(entity_id,origin) VALUES('r{id}','new'),('c{id}','new');",
            payload = payload.to_string().replace('\'', "''"),
        ),
    );
}
fn printed(n: u32, ms: i64, credits: Vec<MbCredit>, on: Vec<MbAppearance>) -> MbRecording {
    MbRecording {
        isrcs: vec![],
        ..recording(n, ms, "", credits, on)
    }
}
fn hit(n: u32, score: f64) -> PrintMatch {
    PrintMatch {
        recording: mbid(n),
        score,
    }
}

#[test]
fn fingerprints_prove_recordings_of_files_without_isrcs() {
    let db = TwilightDb::open_in_memory().unwrap();
    local(&db, "f1", 172.5, None);
    // Nothing is asked while files cannot be fingerprinted.
    assert!(isrc::pending(&db, ALL, &MbData::default(), 10).unwrap().is_empty());
    let mut d = MbData {
        printing: true,
        ..MbData::default()
    };
    let need = isrc::pending(&db, ALL, &d, 10).unwrap();
    assert_eq!(
        need.prints,
        [Printable {
            source: "f1".into(),
            path: "d:/m/f1.dsf".into(),
            start: 0.0,
            end: None,
            seconds: 172.5,
        }]
    );
    // AcoustID links the audio to its own recording and, wrongly, to the next track's; a weak
    // match does not count.
    d.prints.insert("f1".into(), vec![hit(30, 0.97), hit(31, 0.93), hit(32, 0.5)]);
    let need = isrc::pending(&db, ALL, &d, 10).unwrap();
    assert!(need.prints.is_empty());
    assert_eq!(need.recordings, [mbid(30), mbid(31)]);
    assert_eq!(isrc::confirm(&db, ALL, &d, 10).unwrap().confirmed, 0);

    let choir = || vec![credit(40, "Choir", "Choir", &[])];
    d.recordings.insert(mbid(30), Some(printed(30, 173_000, choir(), vec![on(130, 230, 1, 14)])));
    d.recordings.insert(mbid(31), Some(printed(31, 241_000, choir(), vec![on(130, 230, 2, 14)])));
    let report = isrc::confirm(&db, ALL, &d, 20).unwrap();
    assert_eq!((report.confirmed, report.skipped), (2, 0));
    assert_eq!(mb_ref(&db, "rf1"), Some(mbid(30)));
    assert_eq!(mb_ref(&db, "cf1"), Some(mbid(40)));
    let e = evidence(&db, "rf1");
    assert_eq!(e["matches"], json!(["acoustid", "track_duration"]));
    assert_eq!(e["origin"], "cross_reference");
    assert_eq!(e["verification"]["method"], "musicbrainz_acoustid");
    assert_eq!(serde_json::from_str::<Value>(e["provenance"].as_str().unwrap()).unwrap()["acoustid"], json!(0.97));
    assert_eq!(evidence(&db, "cf1")["matches"], json!(["acoustid", "artist_credit"]));
    assert!(isrc::pending(&db, ALL, &d, 10).unwrap().is_empty());
}

#[test]
fn fingerprints_naming_several_recordings_need_the_file_place() {
    let db = TwilightDb::open_in_memory().unwrap();
    local(&db, "f2", 200.0, None);
    local(&db, "f3", 200.0, Some(2));
    let mut d = MbData {
        printing: true,
        ..MbData::default()
    };
    // The same audio on two recordings of equal length, one at track 2 of its release.
    for f in ["f2", "f3"] {
        d.prints.insert(f.into(), vec![hit(50, 0.95), hit(51, 0.9)]);
    }
    let choir = || vec![credit(40, "Choir", "Choir", &[])];
    d.recordings.insert(mbid(50), Some(printed(50, 200_500, choir(), vec![on(150, 250, 2, 2)])));
    d.recordings.insert(mbid(51), Some(printed(51, 199_000, choir(), vec![on(151, 251, 5, 9)])));
    let report = isrc::confirm(&db, ALL, &d, 10).unwrap();
    // Without a track number nothing tells them apart.
    assert_eq!(state(&db, "rf2"), None);
    assert_eq!(report.skipped, 1);
    assert_eq!(mb_ref(&db, "rf3"), Some(mbid(50)));
}

#[test]
fn fingerprints_of_audio_credited_to_others_prove_nothing() {
    let db = TwilightDb::open_in_memory().unwrap();
    local(&db, "f4", 226.0, Some(1));
    local(&db, "f5", 220.0, Some(1));
    let mut d = MbData {
        printing: true,
        ..MbData::default()
    };
    d.prints.insert("f4".into(), vec![hit(60, 0.95)]);
    d.prints.insert("f5".into(), vec![hit(61, 0.94)]);
    // The same audio, put out under another artist's name: the fingerprint and length agree,
    // but nothing says the file is that artist's recording or release.
    d.recordings.insert(
        mbid(60),
        Some(printed(60, 229_000, vec![credit(41, "VHS Choir", "VHS Choir", &[])], vec![on(160, 260, 1, 1)])),
    );
    // The file's artist under another writing still counts.
    d.recordings.insert(
        mbid(61),
        Some(printed(61, 220_500, vec![credit(42, "聖歌隊", "聖歌隊", &["choir"])], vec![on(161, 261, 1, 1)])),
    );
    isrc::confirm(&db, ALL, &d, 10).unwrap();
    assert_eq!(state(&db, "rf4"), None);
    assert_eq!(mb_ref(&db, "cf4"), None);
    assert_eq!(mb_ref(&db, "rf5"), Some(mbid(61)));
}

#[test]
fn reads_acoustid_answers() {
    let body = json!({"status":"ok","results":[
        {"id":"a","score":0.91,"recordings":[{"id":"0E1C4B9E-0D0A-4B4E-9B1A-7C1E0F9A1B01"},{"id":"bad"}]},
        {"id":"b","score":0.97,"recordings":[{"id":"0e1c4b9e-0d0a-4b4e-9b1a-7c1e0f9a1b01"}]},
        {"id":"c","score":0.99}
    ]});
    assert_eq!(
        isrc::parse_acoustid(&body).unwrap(),
        [PrintMatch {
            recording: "0e1c4b9e-0d0a-4b4e-9b1a-7c1e0f9a1b01".into(),
            score: 0.97
        }]
    );
    assert!(isrc::parse_acoustid(&json!({"status":"ok","results":[]})).unwrap().is_empty());
    assert_eq!(isrc::parse_acoustid(&json!({"status":"error","error":{"code":14}})), None);
    let page = json!({"recordings":[{"id":"0e1c4b9e-0d0a-4b4e-9b1a-7c1e0f9a1b01","title":"Lemon","length":255_000}]});
    let asked = [mbid(1), "0e1c4b9e-0d0a-4b4e-9b1a-7c1e0f9a1b01".to_string()];
    let found = isrc::parse_recording_search(&page, &asked).unwrap();
    assert_eq!(found[&mbid(1)], None);
    assert_eq!(found[&asked[1]].as_ref().unwrap().length, Some(255_000));
}
