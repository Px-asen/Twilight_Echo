use serde_json::{Value, json};
use std::collections::BTreeMap;
use twilight_db::{
    TwilightDb,
    music_identity::fanart_artist::{self, FanartArtist},
};

const A: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const B: &str = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
const C: &str = "cccccccc-cccc-4ccc-8ccc-cccccccccccc";
const D: &str = "dddddddd-dddd-4ddd-8ddd-dddddddddddd";

fn exec(db: &TwilightDb, sql: &str) {
    db.write(|c| {
        c.execute_batch(sql)?;
        Ok(())
    })
    .unwrap()
}
fn revision(db: &TwilightDb) -> i64 {
    db.read(|c| {
        Ok(c.query_row(
            "SELECT revision FROM browse_revisions WHERE scope='metadata'",
            [],
            |r| r.get(0),
        )?)
    })
    .unwrap()
}
fn pictures(db: &TwilightDb, target: &str) -> Vec<Value> {
    db.read(|c| {
        let mut st = c.prepare(
            "SELECT payload FROM metadata_facts WHERE target_id=? AND provider='fanarttv' ORDER BY field,language",
        )?;
        let rows = st
            .query_map([target], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows.iter().map(|p| serde_json::from_str(p).unwrap()).collect())
    })
    .unwrap()
}
/// Alice (t1) and Bob (t2) are confirmed; Carol (t3) is still unresolved.
fn library() -> TwilightDb {
    let db = TwilightDb::open_in_memory().unwrap();
    exec(
        &db,
        &format!(
            "INSERT INTO metadata_identity_links VALUES('l1','ar1','artist',1,'t1','confirmed'),
                ('l2','ar2','artist',1,'t2','confirmed'),('l3','ar3','artist',1,'t3','unresolved');
             INSERT INTO metadata_identity_refs VALUES('musicbrainz','artist','mbid','{A}','t1'),
                ('musicbrainz','artist','mbid','{B}','t2'),('musicbrainz','artist','mbid','{C}','t3');"
        ),
    );
    db
}
fn photo(url: &str, at: i64) -> FanartArtist {
    FanartArtist {
        photo: Some(url.into()),
        retrieved_at: at,
    }
}

#[test]
fn only_confirmed_artists_without_a_picture_are_asked_for() {
    let db = library();
    assert_eq!(fanart_artist::artist_ids(&db).unwrap(), vec![A.to_owned(), B.to_owned()]);
    // Bob already shows the store's picture.
    exec(
        &db,
        r#"INSERT INTO metadata_facts VALUES('t2','apple','artwork','artist','{"resource":"https://is1-ssl.mzstatic.com/a.jpg"}')"#,
    );
    // NetEase's grey stand-in avatar is no picture of Alice.
    exec(
        &db,
        r#"INSERT INTO metadata_facts VALUES('t1','platform.ncm','artwork','artist','{"resource":"https://p1.music.126.net/x/18686200114669622.jpg"}')"#,
    );
    assert_eq!(fanart_artist::artist_ids(&db).unwrap(), vec![A.to_owned()]);
    // A picture fanart.tv gave earlier keeps the artist in the list, so it is checked again.
    let artists = BTreeMap::from([(A.to_owned(), photo("https://assets.fanart.tv/fanart/a.jpg", 1))]);
    assert_eq!(fanart_artist::apply(&db, &artists, 2).unwrap(), 1);
    assert_eq!(fanart_artist::artist_ids(&db).unwrap(), vec![A.to_owned()]);
}

#[test]
fn pictures_become_facts_of_the_identity_carrying_the_id() {
    let db = library();
    let mut artists = BTreeMap::from([
        (A.to_owned(), photo("https://assets.fanart.tv/fanart/a.jpg", 5)),
        // Never attached to an identity that is not confirmed, or to one without the ID.
        (C.to_owned(), photo("https://assets.fanart.tv/fanart/c.jpg", 5)),
        (D.to_owned(), photo("https://assets.fanart.tv/fanart/d.jpg", 5)),
    ]);
    let before = revision(&db);
    assert_eq!(fanart_artist::apply(&db, &artists, 20).unwrap(), 1);
    assert_eq!(revision(&db), before + 1);
    let facts = pictures(&db, "t1");
    assert_eq!(facts.len(), 1);
    let art = &facts[0];
    assert_eq!((art["field"].as_str(), art["scope"].as_str()), (Some("artwork"), Some("artist")));
    assert_eq!(art["resource"], "https://assets.fanart.tv/fanart/a.jpg");
    assert_eq!(
        art["targetRef"],
        json!({"provider":"musicbrainz","kind":"artist","idType":"mbid","value":A})
    );
    assert_eq!(art["providerContext"], fanart_artist::CONTEXT);
    assert_eq!(art["usage"]["crossSource"], true);
    assert_eq!(art["usage"]["export"], false);
    assert_eq!(art["attribution"]["provider"], "fanarttv");
    assert_eq!(art["attribution"]["url"], format!("https://fanart.tv/artist/{A}"));
    assert!(pictures(&db, "t2").is_empty() && pictures(&db, "t3").is_empty());
    // Nothing new: nothing written, open views stay current.
    assert_eq!(fanart_artist::apply(&db, &artists, 21).unwrap(), 0);
    assert_eq!(revision(&db), before + 1);
    // The site no longer has a picture: the stored one goes.
    artists.get_mut(A).unwrap().photo = None;
    assert_eq!(fanart_artist::apply(&db, &artists, 22).unwrap(), 1);
    assert!(pictures(&db, "t1").is_empty());
    // A merged identity carrying two MusicBrainz artists shows the one with a picture, and
    // stays with it.
    exec(
        &db,
        &format!("INSERT INTO metadata_identity_refs VALUES('musicbrainz','artist','mbid','{D}','t1')"),
    );
    assert_eq!(fanart_artist::apply(&db, &artists, 23).unwrap(), 1);
    assert_eq!(pictures(&db, "t1")[0]["attribution"]["externalId"], D);
    assert_eq!(fanart_artist::apply(&db, &artists, 24).unwrap(), 0);
    // An identity that no longer carries the ID loses the picture read for it.
    exec(
        &db,
        &format!("DELETE FROM metadata_identity_refs WHERE value='{D}'"),
    );
    assert_eq!(fanart_artist::apply(&db, &Default::default(), 25).unwrap(), 1);
    assert!(pictures(&db, "t1").is_empty());
    assert_eq!(revision(&db), before + 4);
}
