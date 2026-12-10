use twilight_db::{
    PreferenceState as State, TwilightDb, music_preferences::exploration as pref,
    music_tags as tags,
};

fn seed(db: &TwilightDb) {
    db.write(|tx|{tx.execute_batch("INSERT INTO catalog_entities VALUES('wa','work','同名','','source'),('wb','work','同名','','source'),('pa','artist','同名','','source'),('pb','artist','同名','','source'),('pc','artist','同名','','source'),('bare','artist','同名','','source');
 INSERT INTO music_exploration_refs VALUES('mb','artist','id','pa','pa'),('mb','artist','id','pb','pb'),('mb','artist','id','pc','pc');
 INSERT INTO identity_targets VALUES('t','internal','artist','one','同名');
 INSERT INTO metadata_identity_links VALUES('link-pa','pa','artist',1,'t','confirmed');
 INSERT INTO metadata_identity_refs VALUES('mb','artist','id','pc','t');")?;Ok(())}).unwrap();
}
#[test]
fn works_and_people_have_distinct_scope_durable_actions_and_stale_receipts() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.db");
    {
        let db = TwilightDb::open(&path).unwrap();
        seed(&db);
        for (id, kind, scope) in [
            ("wa", "work", "entity"),
            ("wb", "work", "entity"),
            ("pa", "artist", "identity"),
            ("pb", "artist", "entity"),
            ("pc", "artist", "identity"),
        ] {
            assert_eq!(pref::detail(&db, id, kind).unwrap().scope, scope);
        }
        for (id, kind) in [
            ("bare", "artist"),
            ("wa", "artist"),
            ("pa", "work"),
            ("manual", "performance"),
        ] {
            assert!(pref::detail(&db, id, kind).is_err());
        }
        let work = pref::detail(&db, "wa", "work").unwrap();
        let person = pref::detail(&db, "pa", "artist").unwrap();
        pref::set(&db, "wa", "work", &work.token, State::Ban, 1).unwrap();
        assert!(pref::set(&db, "pa", "artist", &person.token, State::Ban, 2).is_err());
        assert!(pref::detail(&db, "wb", "work").unwrap().value.is_none());
        let person = pref::detail(&db, "pa", "artist").unwrap();
        pref::set(&db, "pa", "artist", &person.token, State::Favorite, 3).unwrap();
        assert_eq!(
            pref::detail(&db, "pc", "artist")
                .unwrap()
                .value
                .unwrap()
                .state,
            State::Favorite
        );
        assert!(pref::detail(&db, "pb", "artist").unwrap().value.is_none());
        let person = pref::detail(&db, "pc", "artist").unwrap();
        db.write(|tx| {
            tx.execute("DELETE FROM metadata_identity_refs WHERE value='pc'", [])?;
            Ok(())
        })
        .unwrap();
        assert!(pref::set(&db, "pc", "artist", &person.token, State::Ban, 4).is_err());
    }
    let db = TwilightDb::open(&path).unwrap();
    let work = pref::detail(&db, "wa", "work").unwrap();
    assert_eq!(work.value.unwrap().state, State::Ban);
    assert_eq!(
        pref::set(&db, "wa", "work", &work.token, State::None, 5)
            .unwrap()
            .value
            .unwrap()
            .state,
        State::None
    );
}
#[test]
fn tagging_an_artist_and_work_does_not_expand_recordings_or_their_homonyms() {
    let db = TwilightDb::open_in_memory().unwrap();
    seed(&db);
    let tag = tags::create_tag_local(&db, "晚场", None).unwrap();
    let query = tags::Query {
        selected: Some(tag.id.clone()),
        ..Default::default()
    };
    for id in ["wa", "pa"] {
        let s = tags::snapshot(&db, id, &query, None).unwrap();
        let revision = s.selected.unwrap().tag.members_revision;
        tags::apply_for_view(
            &db,
            id,
            &tags::Mutation::Member {
                id: tag.id.clone(),
                members_revision: revision,
                present: true,
            },
            Some(s.token),
        )
        .unwrap();
    }
    let s = tags::snapshot(&db, "wa", &query, None).unwrap();
    let d = s.selected.unwrap();
    assert_eq!(s.assigned.total, 1);
    assert_eq!(d.members.total, 2);
    assert_eq!(d.recordings.total, 0);
    assert!(
        d.members
            .items
            .iter()
            .any(|m| m.kind == "work" && m.id == "wa")
    );
    assert!(
        d.members
            .items
            .iter()
            .any(|m| m.kind == "artist" && m.id == "pa")
    );
    for id in ["wb", "pb", "pc"] {
        assert_eq!(
            tags::snapshot(&db, id, &query, None)
                .unwrap()
                .assigned
                .total,
            0
        );
    }
}

#[test]
fn organization_only_state_does_not_ban_participating_recordings() {
    use twilight_db::{music_preferences::automatic_eligibility, playlist_migration::source_key};
    let db = TwilightDb::open_in_memory().unwrap();
    seed(&db);
    let track =
        serde_json::json!({"id":"remote:one","source":"remote","title":"现场","artist":"同名"});
    db.write(|tx|{tx.execute_batch("INSERT INTO catalog_entities VALUES('rec','recording','现场','','source');")?;
        tx.execute("INSERT INTO catalog_sources VALUES('s',?1,'remote','remote:one','rec',NULL,'','{}','indexed')",[source_key(&track)?])?;
        tx.execute_batch("INSERT INTO catalog_source_artists VALUES('s','pa'),('s','pb');
          INSERT INTO music_exploration_sets(id,owner_id,provider,set_key,revision,truncated,origin) VALUES('works','rec','mb','works',1,0,'provider');
          INSERT INTO music_exploration_relations VALUES('wr','works','wa','rec','work_recording',0,'{}');")?;Ok(())}).unwrap();
    let eligible = || automatic_eligibility(&db, std::slice::from_ref(&track)).unwrap()[0];
    let set = |id, kind, state| {
        let t = pref::detail(&db, id, kind).unwrap();
        pref::set(&db, id, kind, &t.token, state, 10).unwrap();
    };
    set("wa", "work", State::Ban);
    set("pb", "artist", State::Ban);
    assert!(eligible());
    set("pa", "artist", State::Ban);
    assert!(!eligible());
    set("pa", "artist", State::None);
    assert!(eligible());
}
