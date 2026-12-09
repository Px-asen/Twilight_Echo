use rusqlite::Connection;
use serde_json::{Value, json};
use twilight_db::{
    TwilightDb, genre_store,
    library::{TrackInput, upsert_tracks},
    personal::seed_builtin_genres,
};

#[test]
fn clean_profile_matches_each_original_genre_and_scoped_alias_before_opening_genres() {
    let db = TwilightDb::open_in_memory().unwrap();
    let source: Value =
        serde_json::from_str(include_str!("fixtures/personal/electron-favorite-v2.json")).unwrap();
    let records = &source["data"]["music"]["records"];
    db.read(|c| {
        for node in records["genres"].as_array().unwrap() {
            let row = c.query_row("SELECT g.name,name_en,e.parent_genre_id,dictionary_version,user_modified FROM music_genres g LEFT JOIN music_genre_edges e ON e.child_genre_id=g.id WHERE g.id=?",[node["id"].as_str()],|r|Ok(json!([r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,Option<String>>(2)?,r.get::<_,i64>(3)?,r.get::<_,i64>(4)?])))?;
            assert_eq!(row,json!([node["name"],node["name_en"],node["parent_id"],node["dictionary_version"],node["user_modified"]]));
        }
        for a in records["genreAliases"].as_array().unwrap() {
            let row = c.query_row("SELECT raw_value,genre_id,ignored,normalization_version,user_modified FROM music_genre_scoped_aliases WHERE provider=?1 AND normalized=?2",rusqlite::params![a["provider"].as_str(),a["normalized"].as_str()], |r|Ok(json!([r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,i64>(2)?,r.get::<_,i64>(3)?,r.get::<_,i64>(4)?])))?;
            assert_eq!(row,json!([a["value"],a["genre_id"],a["ignored"],a["normalization_version"],a["user_modified"]]));
        }
        let shape:(i32,i32,i32)=c.query_row("SELECT (SELECT count(*) FROM music_genres),(SELECT count(*) FROM music_genre_edges),(SELECT count(*) FROM music_genre_scoped_aliases)",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
        assert_eq!(shape,(16,6,47));
        Ok(())
    }).unwrap();
    seed_builtin_genres(&db).unwrap();
    let revision: i32 = db
        .read(|c| {
            Ok(c.query_row(
                "SELECT revision FROM browse_revisions WHERE scope='genres'",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(
        revision, 1,
        "opening the directory twice must not create an edit"
    );
    upsert_tracks(
        &db,
        &[TrackInput {
            id: "recording".into(),
            title: "Raw tags".into(),
            genre: "重金属".into(),
            ..Default::default()
        }],
    )
    .unwrap();
    assert_eq!(
        genre_store::get_target_evidence(&db, "source", "recording")
            .unwrap()
            .1
            .genre_ids,
        ["genre:metal"]
    );
    assert_eq!(
        genre_store::resolve_track_ids_for_genre(&db, "genre:rock", true).unwrap(),
        ["recording"]
    );
    assert!(
        genre_store::resolve_track_ids_for_genre(&db, "genre:rock", false)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn upgrading_a_v16_dictionary_keeps_user_choices_and_old_native_only_nodes() {
    let c = Connection::open_in_memory().unwrap();
    twilight_db::schema::apply_schema(&c).unwrap();
    c.execute_batch("DELETE FROM music_genre_edges; DELETE FROM music_genre_scoped_aliases; DELETE FROM music_genres;
      INSERT INTO music_genres(id,slug,name,is_builtin,user_modified,created_at,updated_at) VALUES
      ('genre:rock','rock','Rock',1,0,1,5),('genre:metal','metal','重型精选',1,1,1,5),
      ('genre:funk','funk','Funk',1,0,1,5),('my:house','house','我的 House',0,1,1,5);
      INSERT INTO music_genre_edges VALUES('genre:funk','genre:metal');
      INSERT INTO music_genre_scoped_aliases VALUES('*','摇滚乐','摇滚乐',NULL,1,1,1);
      PRAGMA user_version=16;").unwrap();
    twilight_db::schema::apply_schema(&c).unwrap();
    twilight_db::schema::apply_schema(&c).unwrap();
    let single = |sql: &str| c.query_row(sql, [], |r| r.get::<_, String>(0)).unwrap();
    assert_eq!(
        single("SELECT name FROM music_genres WHERE id='genre:rock'"),
        "摇滚"
    );
    assert_eq!(
        single("SELECT name FROM music_genres WHERE id='genre:metal'"),
        "重型精选"
    );
    assert_eq!(
        single("SELECT parent_genre_id FROM music_genre_edges WHERE child_genre_id='genre:metal'"),
        "genre:funk"
    );
    assert_eq!(
        single("SELECT id FROM music_genres WHERE slug='house'"),
        "my:house"
    );
    assert_eq!(
        single("SELECT slug FROM music_genres WHERE id='genre:house'"),
        "house-1"
    );
    assert_eq!(c.query_row("SELECT ignored FROM music_genre_scoped_aliases WHERE provider='*' AND normalized='摇滚乐'",[],|r|r.get::<_,i32>(0)).unwrap(),1);
}

#[test]
fn genre_mapping_honors_the_source_across_detail_curation_and_focus() {
    use twilight_db::focus_store::{FocusNode, FocusQuery, evaluate_focus_track_ids};
    let db = TwilightDb::open_in_memory().unwrap();
    let inputs =
        [("one", "local"), ("two", "ncm"), ("three", "qq")].map(|(id, source)| TrackInput {
            id: id.into(),
            source: source.into(),
            title: id.into(),
            album: "Together".into(),
            artist: "Group".into(),
            genre: "重金属".into(),
            ..Default::default()
        });
    upsert_tracks(&db, &inputs).unwrap();
    genre_store::map_scoped_alias(&db, "ncm", "重金属", Some("genre:jazz"), false).unwrap();
    genre_store::map_scoped_alias(&db, "qq", "重金属", None, true).unwrap();
    let selection = |id: &str| {
        genre_store::get_target_evidence(&db, "source", id)
            .unwrap()
            .1
            .genre_ids
    };
    assert_eq!(selection("one"), ["genre:metal"]);
    assert_eq!(selection("two"), ["genre:jazz"]);
    assert!(selection("three").is_empty());
    for (genre, expected) in [("genre:rock", "one"), ("genre:jazz", "two")] {
        assert_eq!(
            genre_store::resolve_track_ids_for_genre(&db, genre, true).unwrap(),
            [expected]
        );
        assert_eq!(
            evaluate_focus_track_ids(
                &db,
                &FocusQuery {
                    root: Some(FocusNode::Genre {
                        genre_id: genre.into()
                    }),
                    ..Default::default()
                }
            )
            .unwrap(),
            [expected]
        );
    }
    let album: String = db
        .read(|c| {
            Ok(
                c.query_row("SELECT album_key FROM tracks WHERE id='one'", [], |r| {
                    r.get(0)
                })?,
            )
        })
        .unwrap();
    let (e, combined) = genre_store::get_target_evidence(&db, "collection", &album).unwrap();
    assert_eq!(
        e.iter()
            .filter(|it| it.provenance == "albums.tracks.genre")
            .count(),
        3
    );
    assert!(
        combined.genre_ids.contains(&"genre:jazz".to_owned())
            && combined.genre_ids.contains(&"genre:metal".to_owned())
    );
    genre_store::map_scoped_alias(&db, "qq", "重金属", None, false).unwrap();
    assert_eq!(
        selection("three"),
        ["genre:metal"],
        "removing a provider override restores the wildcard decision"
    );
}
