use serde_json::{Value, json};
use twilight_db::{
    TwilightDb,
    music_identity::apple::{self, AppleCredit, AppleCredits, AppleLookup, AppleScope},
    music_identity::apple_artist::{self, AppleArtistPage},
};

const ALL: AppleScope = AppleScope {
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
fn store_ref(db: &TwilightDb, id: &str) -> Option<String> {
    col(
        db,
        &format!("SELECT r.value FROM metadata_identity_refs r JOIN metadata_identity_links l ON l.target_id=r.target_id WHERE l.entity_id='{id}' AND r.provider='apple'"),
    )
}

struct Song<'a> {
    id: &'a str,
    rec: &'a str,
    rel: &'a str,
    song: &'a str,
    album: &'a str,
    artist: Option<&'a str>,
    /// (credit name, artist entity)
    credits: &'a [(&'a str, &'a str)],
}
fn add(db: &TwilightDb, s: Song) {
    let mut tags = json!({"recordingId":s.song,"releaseId":s.album,"storefrontId":"143465"});
    if let Some(a) = s.artist {
        tags["artistId"] = json!(a);
    }
    let artists: Vec<Value> = s.credits.iter().map(|(n, _)| json!({"name":n})).collect();
    let payload = json!({"title":s.id,"artists":artists,"identityTags":{"apple":tags}}).to_string();
    let mut sql = format!(
        "INSERT OR IGNORE INTO catalog_entities VALUES('{rec}','recording','{id}','','source'),('{rel}','release','Album','','source');
         INSERT INTO catalog_sources VALUES('{id}','[\"qq\",\"{id}\"]','qq','qq:{id}','{rec}','{rel}','k{rel}','{payload}','indexed');
         INSERT INTO catalog_memberships VALUES('lib','{id}');
         INSERT OR IGNORE INTO metadata_identification_schedule(entity_id,origin) VALUES('{rec}','new'),('{rel}','new');",
        id = s.id,
        rec = s.rec,
        rel = s.rel,
        payload = payload.replace('\'', "''"),
    );
    for (name, entity) in s.credits {
        let key = json!(["qq", s.rec, "name", name]).to_string();
        sql += &format!(
            "INSERT OR IGNORE INTO catalog_entities VALUES('{entity}','artist','{name}','{name}','source');
             INSERT INTO catalog_source_artists VALUES('{id}','{entity}');
             INSERT INTO catalog_aliases VALUES('source.artist','{key}','{entity}');
             INSERT OR IGNORE INTO metadata_identification_schedule(entity_id,origin) VALUES('{entity}','new');",
            id = s.id,
        );
    }
    exec(db, &sql);
}
fn library() -> TwilightDb {
    let db = TwilightDb::open_in_memory().unwrap();
    add(
        &db,
        Song {
            id: "s1",
            rec: "r1",
            rel: "a1",
            song: "1001",
            album: "2001",
            artist: Some("3001"),
            credits: &[("Alice", "ar1")],
        },
    );
    add(
        &db,
        Song {
            id: "s2",
            rec: "r2",
            rel: "a1",
            song: "1002",
            album: "2001",
            artist: Some("3001"),
            credits: &[("Alice", "ar2"), ("Bob", "ar3")],
        },
    );
    add(
        &db,
        Song {
            id: "s3",
            rec: "r3",
            rel: "a2",
            song: "1003",
            album: "2002",
            artist: Some("3002"),
            credits: &[("Carol feat. Dan", "ar4")],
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
fn credits(list: &[(&str, &[(&str, &str)])]) -> AppleCredits {
    list.iter()
        .map(|(song, c)| {
            (
                song.to_string(),
                c.iter()
                    .map(|(id, name)| AppleCredit {
                        id: id.to_string(),
                        name: name.to_string(),
                    })
                    .collect(),
            )
        })
        .collect()
}
fn lookups(ids: &[&str]) -> Vec<AppleLookup> {
    ids.iter()
        .map(|s| AppleLookup {
            song_id: s.to_string(),
            storefront: Some("143465".into()),
        })
        .collect()
}

#[test]
fn file_ids_confirm_recordings_albums_and_proven_artist_spellings() {
    let db = library();
    let report = apple::confirm(&db, ALL, &AppleCredits::new(), 10).unwrap();
    // r1 r2 r3, a1 a2, p1, and both "Alice" slots.
    assert_eq!((report.confirmed, report.attached, report.skipped), (8, 0, 0));
    for (id, value) in [
        ("r1", "1001"),
        ("r3", "1003"),
        ("a1", "2001"),
        ("p1", "2001"),
        ("ar1", "3001"),
    ] {
        assert_eq!(state(&db, id).as_deref(), Some("confirmed"), "{id}");
        assert_eq!(store_ref(&db, id).as_deref(), Some(value), "{id}");
    }
    // Fragments of one store artist join one identity instead of starting two.
    assert_eq!(target(&db, "ar1"), target(&db, "ar2"));
    // A non-primary credit, or a combined credit, is never given the primary artist's ID.
    assert_eq!(state(&db, "ar3"), None);
    assert_eq!(state(&db, "ar4"), None);
    assert_eq!(
        apple::pending_lookups(&db, ALL, &AppleCredits::new(), 10).unwrap(),
        lookups(&["1002", "1003"])
    );
    let audit = col(
        &db,
        "SELECT evidence FROM metadata_identity_history h JOIN metadata_identity_links l ON l.id=h.link_id WHERE l.entity_id='ar1'",
    )
    .unwrap();
    let audit: Value = serde_json::from_str(&audit).unwrap();
    assert_eq!(audit["decision"], json!({"mode":"automatic","rule":"apple_file_native"}));
    assert_eq!(audit["evidence"]["origin"], "explicit_id");
    assert_eq!(audit["references"][0]["value"], "3001");
    assert_eq!(
        col(&db, "SELECT target_id FROM metadata_subjects WHERE id='ar1'"),
        target(&db, "ar1")
    );
    // The review surfaces read it like any other automatic decision.
    let detail = twilight_db::music_identity::detail(&db, "ar1").unwrap();
    let confirmation = detail.link.unwrap().confirmation.unwrap();
    assert_eq!(
        (confirmation.mode.as_str(), confirmation.rule.as_deref()),
        ("automatic", Some("apple_file_native"))
    );
    assert_eq!(
        detail.references[0].public_url().as_deref(),
        Some("https://music.apple.com/cn/artist/_/3001")
    );
    let history = twilight_db::music_identity::history(&db, "a1", 0, 6).unwrap();
    assert!(history.items[0].has_snapshot);
    assert_eq!(history.items[0].name, "Album");
    // Running again changes nothing.
    let again = apple::confirm(&db, ALL, &AppleCredits::new(), 11).unwrap();
    assert_eq!((again.confirmed, again.attached, again.skipped), (0, 0, 0));
}

#[test]
fn song_credits_prove_only_exact_listed_spellings() {
    let db = library();
    apple::confirm(&db, ALL, &AppleCredits::new(), 10).unwrap();
    let pages = credits(&[
        ("1002", &[("3001", "Alice"), ("3005", "Bob")]),
        ("1003", &[("3002", "Carol"), ("3003", "Dan")]),
    ]);
    let report = apple::confirm(&db, ALL, &pages, 20).unwrap();
    assert_eq!((report.confirmed, report.skipped), (1, 0));
    assert_eq!(store_ref(&db, "ar3").as_deref(), Some("3005"));
    let payload: Value = serde_json::from_str(
        &col(
            &db,
            "SELECT payload FROM metadata_identity_candidates WHERE entity_id='ar3'",
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(payload["evidence"]["verification"]["method"], "apple_song_credits");
    assert_eq!(payload["name"], "Bob");
    assert!(
        payload["evidence"]["provenance"]
            .as_str()
            .unwrap()
            .contains("https://music.apple.com/cn/song/1002")
    );
    // "Carol feat. Dan" is two store artists; neither is this credit.
    assert_eq!(state(&db, "ar4"), None);
    // Pages already read are not requested again.
    assert!(apple::pending_lookups(&db, ALL, &pages, 10).unwrap().is_empty());
}

#[test]
fn a_listed_name_matches_the_credit_with_an_alias_in_brackets() {
    let db = TwilightDb::open_in_memory().unwrap();
    add(
        &db,
        Song {
            id: "s4",
            rec: "r4",
            rel: "a4",
            song: "1004",
            album: "2004",
            artist: Some("3004"),
            credits: &[
                ("Erin", "ar5"),
                ("ryo (supercell)", "ar6"),
                ("かぐや (CV: 夏吉ゆうこ)", "ar7"),
            ],
        },
    );
    let pages = credits(&[(
        "1004",
        &[("3004", "Erin"), ("3010", "ryo"), ("3011", "supercell"), ("3012", "かぐや")],
    )]);
    apple::confirm(&db, ALL, &pages, 10).unwrap();
    assert_eq!(store_ref(&db, "ar6").as_deref(), Some("3010"));
    let payload: Value = serde_json::from_str(
        &col(&db, "SELECT payload FROM metadata_identity_candidates WHERE entity_id='ar6'").unwrap(),
    )
    .unwrap();
    assert_eq!(payload["evidence"]["verification"]["method"], "apple_song_credits");
    assert_eq!(payload["name"], "ryo");
    assert!(
        payload["evidence"]["matches"]
            .as_array()
            .unwrap()
            .contains(&json!("apple_song_credit_alias"))
    );
    // A character is not the same artist as the character with a voice actor.
    assert_eq!(state(&db, "ar7"), None);
}

#[test]
fn a_page_for_another_primary_artist_is_ignored() {
    let db = library();
    let wrong = credits(&[("1002", &[("9999", "Alice"), ("3005", "Bob")])]);
    apple::confirm(&db, ALL, &wrong, 10).unwrap();
    assert_eq!(state(&db, "ar3"), None);
}

#[test]
fn ambiguous_spellings_and_conflicting_ids_stay_unresolved() {
    let db = library();
    // The same store artist also appears solely as "Alicia": the spelling is no longer proven.
    add(
        &db,
        Song {
            id: "s4",
            rec: "r4",
            rel: "a3",
            song: "1004",
            album: "2003",
            artist: Some("3001"),
            credits: &[("Alicia", "ar5")],
        },
    );
    // One recording entity whose files disagree on the song.
    add(
        &db,
        Song {
            id: "s5",
            rec: "r1",
            rel: "a1",
            song: "1009",
            album: "2001",
            artist: Some("3001"),
            credits: &[],
        },
    );
    let report = apple::confirm(&db, ALL, &AppleCredits::new(), 10).unwrap();
    assert_eq!(report.skipped, 1);
    assert_eq!(state(&db, "r1"), None);
    assert_eq!(state(&db, "ar1"), None);
    assert_eq!(state(&db, "ar5"), None);
    assert_eq!(state(&db, "a1").as_deref(), Some("confirmed"));
}

#[test]
fn user_decisions_are_kept() {
    let db = library();
    exec(
        &db,
        "INSERT INTO metadata_identity_suppressions VALUES('a1','release','apple','native','2001','rejected',1);
         INSERT INTO metadata_identity_links VALUES('l3','r3','recording',4,NULL,'detached');",
    );
    let report = apple::confirm(&db, ALL, &AppleCredits::new(), 10).unwrap();
    assert_eq!(report.skipped, 1);
    assert_eq!(state(&db, "a1"), None);
    assert_eq!(state(&db, "r3").as_deref(), Some("detached"));
    assert_eq!(store_ref(&db, "r3"), None);
}

#[test]
fn store_ids_attach_to_existing_identities_and_pull_in_siblings() {
    let db = library();
    // a2 was already confirmed through MusicBrainz; a4 is a second copy of that album.
    add(
        &db,
        Song {
            id: "s6",
            rec: "r6",
            rel: "a4",
            song: "1006",
            album: "2002",
            artist: None,
            credits: &[],
        },
    );
    exec(
        &db,
        "INSERT INTO identity_targets VALUES('T','internal','release','T','Album');
         INSERT INTO metadata_identity_refs VALUES('musicbrainz','release','mbid','00000000-0000-0000-0000-000000000001','T');
         INSERT INTO metadata_identity_links VALUES('l2','a2','release',3,'T','confirmed');",
    );
    // a6 is another copy that was already confirmed to the same identity.
    add(
        &db,
        Song {
            id: "s8",
            rec: "r8",
            rel: "a6",
            song: "1008",
            album: "2002",
            artist: None,
            credits: &[],
        },
    );
    exec(
        &db,
        "INSERT INTO metadata_identity_links VALUES('l6','a6','release',1,'T','confirmed');",
    );
    let report = apple::confirm(&db, ALL, &AppleCredits::new(), 10).unwrap();
    assert_eq!((report.attached, report.skipped), (1, 0));
    assert_eq!(target(&db, "a2").as_deref(), Some("T"));
    assert_eq!(target(&db, "a4").as_deref(), Some("T"));
    assert_eq!(store_ref(&db, "a2").as_deref(), Some("2002"));
}

#[test]
fn personal_data_conflicts_wait_for_review() {
    let db = library();
    add(
        &db,
        Song {
            id: "s6",
            rec: "r6",
            rel: "a4",
            song: "1006",
            album: "2002",
            artist: None,
            credits: &[],
        },
    );
    apple::confirm(&db, ALL, &AppleCredits::new(), 10).unwrap();
    let t = target(&db, "a2").unwrap();
    assert_eq!(target(&db, "a4").as_deref(), Some(t.as_str()));
    // A later copy rated differently from the identity it would join.
    add(
        &db,
        Song {
            id: "s7",
            rec: "r7",
            rel: "a5",
            song: "1007",
            album: "2002",
            artist: None,
            credits: &[],
        },
    );
    exec(
        &db,
        &format!(
            "INSERT INTO personal_rating_values(target_key,steps,updated_at,revision) VALUES('[\"entity\",\"release\",\"a5\"]',5,1,1),('[\"identity\",\"release\",\"{t}\"]',9,1,1);"
        ),
    );
    let report = apple::confirm(&db, ALL, &AppleCredits::new(), 20).unwrap();
    assert_eq!(report.skipped, 1);
    assert_eq!(state(&db, "a5"), None);
}

#[test]
fn only_enabled_scopes_are_identified() {
    let db = library();
    let off = AppleScope {
        new_imports: false,
        history: false,
    };
    let history = AppleScope {
        new_imports: false,
        history: true,
    };
    assert_eq!(apple::confirm(&db, off, &AppleCredits::new(), 10).unwrap().confirmed, 0);
    // The scheduler has not recorded which entities form the history yet.
    assert_eq!(apple::confirm(&db, history, &AppleCredits::new(), 10).unwrap().confirmed, 0);
    exec(
        &db,
        "INSERT INTO metadata_identification_schedule_state VALUES('history_horizon','1000000')",
    );
    assert_eq!(apple::confirm(&db, history, &AppleCredits::new(), 11).unwrap().confirmed, 8);
}

#[test]
fn nothing_is_settled_while_the_catalog_is_between_projections() {
    let db = library();
    exec(&db, "INSERT INTO catalog_pending VALUES('qq:elsewhere')");
    assert_eq!(apple::confirm(&db, ALL, &AppleCredits::new(), 10).unwrap().confirmed, 0);
}

#[test]
fn large_libraries_settle_in_several_batches() {
    let db = TwilightDb::open_in_memory().unwrap();
    for i in 0..600 {
        let (id, rec, song) = (format!("s{i}"), format!("r{i}"), format!("{}", 5000 + i));
        add(
            &db,
            Song {
                id: &id,
                rec: &rec,
                rel: "a",
                song: &song,
                album: "4000",
                artist: None,
                credits: &[],
            },
        );
    }
    let report = apple::confirm(&db, ALL, &AppleCredits::new(), 10).unwrap();
    assert_eq!((report.confirmed, report.skipped), (601, 0));
    assert_eq!(
        col(&db, "SELECT CAST(count(*) AS TEXT) FROM metadata_identity_links WHERE state='confirmed'").as_deref(),
        Some("601")
    );
}

#[test]
fn combined_credit_markers() {
    for name in ["A feat. B", "A & B", "A、B", "A x B", "A / B", "A (CV: B)"] {
        assert!(apple::combined(name), "{name}");
    }
    for name in ["Alice", "AC/", "&TEAM", "Xavier", "Mr. Children"] {
        assert!(!apple::combined(name), "{name}");
    }
}

fn metadata_revision(db: &TwilightDb) -> i64 {
    db.read(|c| {
        Ok(c.query_row(
            "SELECT revision FROM browse_revisions WHERE scope='metadata'",
            [],
            |r| r.get(0),
        )?)
    })
    .unwrap()
}
fn apple_facts(db: &TwilightDb, target: &str) -> Vec<(String, String, Value)> {
    db.read(|c| {
        let mut st = c.prepare(
            "SELECT field,language,payload FROM metadata_facts WHERE provider='apple' AND target_id=? ORDER BY field",
        )?;
        let rows = st
            .query_map([target], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get::<_, String>(2)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows
            .into_iter()
            .map(|(f, l, p)| (f, l, serde_json::from_str(&p).unwrap()))
            .collect())
    })
    .unwrap()
}

#[test]
fn store_artist_pages_become_facts_of_the_identity_carrying_the_id() {
    let db = library();
    apple::confirm(&db, ALL, &AppleCredits::new(), 10).unwrap();
    // Only confirmed identities are read; the combined "Carol feat. Dan" credit has no ID.
    assert_eq!(apple_artist::artist_ids(&db).unwrap(), vec!["3001".to_owned()]);
    let alice = target(&db, "ar1").unwrap();
    let page = AppleArtistPage {
        url: "https://music.apple.com/cn/artist/alice/3001".into(),
        language: "zh-Hans".into(),
        photo: Some("https://is1-ssl.mzstatic.com/image/thumb/a.png/1000x1000cc.jpg".into()),
        bio: Some("简介".into()),
        retrieved_at: 5,
    };
    let mut pages = std::collections::BTreeMap::from([
        ("3001".to_owned(), page.clone()),
        // A page for an ID no identity carries is never attached by name.
        ("3002".to_owned(), page.clone()),
    ]);
    let before = metadata_revision(&db);
    assert_eq!(apple_artist::apply(&db, &pages, 20).unwrap(), 1);
    assert_eq!(metadata_revision(&db), before + 1);
    let facts = apple_facts(&db, &alice);
    assert_eq!(facts.len(), 2);
    let (field, language, art) = &facts[0];
    assert_eq!((field.as_str(), language.as_str()), ("artwork", "artist"));
    assert_eq!(art["scope"], "artist");
    assert_eq!(
        art["targetRef"],
        json!({"provider":"apple","kind":"artist","idType":"native","value":"3001"})
    );
    assert_eq!(art["providerContext"], apple_artist::CONTEXT);
    assert_eq!(art["usage"]["crossSource"], true);
    let (field, language, intro) = &facts[1];
    assert_eq!((field.as_str(), language.as_str()), ("introduction", "zh-Hans"));
    assert_eq!(intro["value"], "简介");
    assert_eq!(intro["sourceProvider"], "apple");
    assert_eq!(intro["attribution"]["externalId"], "3001");
    assert_eq!(
        col(&db, "SELECT count(*) || '' FROM metadata_facts WHERE provider='apple'").as_deref(),
        Some("2")
    );
    // Nothing new: nothing written, open views stay current.
    assert_eq!(apple_artist::apply(&db, &pages, 21).unwrap(), 0);
    assert_eq!(metadata_revision(&db), before + 1);
    // The store dropped its picture: the photo goes, the biography stays.
    pages.get_mut("3001").unwrap().photo = None;
    assert_eq!(apple_artist::apply(&db, &pages, 22).unwrap(), 1);
    let facts = apple_facts(&db, &alice);
    assert_eq!(facts.len(), 1);
    assert_eq!(facts[0].0, "introduction");
    // A merged identity carrying two store artists settles on one of them instead of
    // trading their pages on every pass.
    exec(
        &db,
        &format!("INSERT INTO metadata_identity_refs VALUES('apple','artist','native','3000','{alice}')"),
    );
    let mut other = page.clone();
    other.bio = Some("另一位".into());
    pages.insert("3000".to_owned(), other);
    assert_eq!(apple_artist::apply(&db, &pages, 23).unwrap(), 1);
    let facts = apple_facts(&db, &alice);
    assert_eq!(facts.len(), 2);
    assert_eq!(facts[0].2["attribution"]["externalId"], "3000");
    assert_eq!(apple_artist::apply(&db, &pages, 24).unwrap(), 0);
    // An identity that no longer carries the ID loses what was read for it.
    exec(
        &db,
        "DELETE FROM metadata_identity_refs WHERE provider='apple' AND kind='artist'",
    );
    // Both of the merged identity's facts go.
    assert_eq!(
        apple_artist::apply(&db, &Default::default(), 25).unwrap(),
        2
    );
    assert!(apple_facts(&db, &alice).is_empty());
}
