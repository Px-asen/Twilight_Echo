use serde_json::{Value, json};
use twilight_db::{
    TwilightDb,
    metadata_work::{self, Command},
    music_identity::{self, review},
};

#[test]
fn retained_chinese_candidates_are_reviewed_offline_without_changing_identity_or_tags() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("music.sqlite");
    let db = TwilightDb::open(&path).unwrap();
    db.write(|c| {
        c.execute_batch(r#"
            INSERT INTO catalog_entities VALUES('r','recording','我的快乐时代','陈奕迅','source'),
                ('a','release','认了吧','陈奕迅','source');
            INSERT INTO catalog_sources VALUES('s','["qq","s"]','qq','qq:s','r','a','k',
                '{"title":"我的快乐时代","artist":"陈奕迅","album":"认了吧","duration":40,"identityTags":{"version":1,"scope":"audio_file","title":{"value":"我的快乐时代","origin":"audio_tag"}}}','indexed');
            INSERT INTO catalog_memberships VALUES('lib','s');
        "#)?;
        Ok(())
    }).unwrap();
    let input = metadata_work::execute(&db, Command::Input, json!(["r"])).unwrap();
    let stamp = &input["version"];
    for (provider, id, summary, evidence) in [
        (
            "ncm",
            "123",
            "陳奕迅",
            json!(["name", "artist_credit", "duration"]),
        ),
        (
            "musicbrainz",
            "a223958d-5c56-4b2c-a30a-87e357bc121b",
            "",
            json!(["title", "raw_title", "isrc"]),
        ),
    ] {
        let row = json!({"id":id,"entityId":"r","kind":"recording","provider":provider,"name":"我的快樂時代",
            "summary":summary,"state":"candidate","revision":3,"linkRevision":0,"suppressed":false,
            "inputVersion":stamp,"matcherVersion":"old-v1","createdAt":50,"updatedAt":50,
            "references":[{"provider":provider,"kind":"recording","idType":if provider=="ncm"{"native"}else{"mbid"},"value":id}],
            "evidence":{"origin":"search","conflicts":evidence,"matches":[],"missing":["verified_identity"],"incomplete":false,"provenance":"{}"}});
        db.write(|c| {
            c.execute("INSERT INTO metadata_identity_candidates VALUES(?1,'r','recording',?1,'candidate',3,?2)",
                rusqlite::params![id,row.to_string()])?;
            Ok(())
        }).unwrap();
    }
    drop(db);
    let db = TwilightDb::open(&path).unwrap();
    // A direct review link that skips the list cannot approve revision 3 after
    // its script-only conflicts have been reclassified.
    let old = review::Request {
        entity: "r".into(),
        link_revision: 0,
        origin: review::Origin::Candidate {
            id: "123".into(),
            revision: 3,
        },
    };
    assert!(review::preview(&db, &old).is_err());
    let page = music_identity::candidates(&db, "r", Some("candidate"), 0, 6).unwrap();
    assert_eq!(page.total, 2);
    for c in &page.items {
        assert_eq!(c["name"], "我的快乐时代");
        assert_eq!(
            c["evidence"]["nameComparison"]["originalName"],
            "我的快樂時代"
        );
        assert_eq!(c["evidence"]["missing"], json!(["verified_identity"]));
        assert_eq!(c["state"], "candidate");
        assert_eq!(c["revision"], 4);
        assert_eq!(
            c["evidence"]["nameComparison"]["resolvedConflicts"],
            c["evidence"]["matches"]
        );
        if c["provider"] == "ncm" {
            assert_eq!(c["summary"], "陈奕迅");
            assert_eq!(c["evidence"]["conflicts"], json!(["duration"]));
            assert_eq!(c["evidence"]["matches"], json!(["name", "artist_credit"]));
        } else {
            assert_eq!(c["evidence"]["conflicts"], json!(["isrc"]));
            assert_eq!(c["evidence"]["matches"], json!(["title", "raw_title"]));
        }
        let req = review::Request {
            entity: "r".into(),
            link_revision: 0,
            origin: review::Origin::Candidate {
                id: c["id"].as_str().unwrap().into(),
                revision: 4,
            },
        };
        assert_eq!(review::preview(&db, &req).unwrap().evidence, *c);
    }
    let repeated = music_identity::candidates(&db, "r", Some("candidate"), 0, 6).unwrap();
    assert_eq!(page, repeated);
    assert_eq!(
        metadata_work::execute(&db, Command::Input, json!(["r"])).unwrap(),
        input
    );
    db.read(|c| {
        let (jobs,history,original):(i64,i64,String) = c.query_row(
            "SELECT (SELECT COUNT(*) FROM metadata_jobs),(SELECT COUNT(*) FROM metadata_identity_history),payload FROM catalog_sources WHERE id='s'",
            [], |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
        assert_eq!((jobs,history),(0,0));
        assert_eq!(serde_json::from_str::<Value>(&original)?["identityTags"]["title"]["value"], "我的快乐时代");
        Ok(())
    }).unwrap();
}
