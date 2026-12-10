use rusqlite::params;
use serde_json::{Value, json};
use twilight_db::{
    TwilightDb,
    genre_store::{workspace_edit, workspace_map, workspace_read},
};
fn read(db: &TwilightDb, t: Value, u: Value) -> Value {
    workspace_read(db, &t, &u).unwrap()
}
fn rev(p: &Value) -> i64 {
    p["tree"]["revision"].as_i64().unwrap()
}

#[test]
fn original_workspace_pages_and_mutations_match_including_duplicate_evidence_and_conflict() {
    let oracle: Value =
        serde_json::from_str(include_str!("fixtures/genre_workspace_reference.json")).unwrap();
    let db = TwilightDb::open_in_memory().unwrap();
    db.write(|tx|{
        for row in oracle["evidence"].as_array().unwrap(){
            tx.execute("INSERT INTO music_genre_evidence VALUES('collection',?1,?2,?3,'source','fixture','{}',?4)",params![row[0].as_str(),row[1].as_str(),row[2].as_str(),row[3].to_string()])?;
        }
        tx.execute("UPDATE browse_revisions SET revision=? WHERE scope='genres'",[rev(&oracle["initial"])])?; Ok(())
    }).unwrap();
    let initial = read(
        &db,
        json!({"parentId":null,"offset":2,"limit":4}),
        json!({}),
    );
    assert_eq!(initial, oracle["initial"]);
    assert_eq!(
        read(
            &db,
            json!({"parentId":"genre:rock"}),
            json!({"provider":"qq","search":"dream"})
        ),
        oracle["children"]
    );
    let r=workspace_map(&db,&json!({"revision":rev(&initial),"provider":"qq","value":"Dream Pop","genreId":null,"ignored":true})).unwrap();
    assert!(matches!(
        workspace_edit(
            &db,
            &json!({"action":"create","revision":rev(&initial),"name":"过期","nameEn":"Stale"})
        ),
        Err(twilight_db::DbError::StaleRevision { .. })
    ));
    assert!(workspace_read(&db, &json!({}), &json!({"revision":rev(&initial)})).is_err());
    assert_eq!(
        read(&db, json!({"search":"ja"}), json!({"includeIgnored":true})),
        oracle["ignored"]
    );
    let r=workspace_map(&db,&json!({"revision":r,"provider":"local","value":"Dream Pop","create":{"name":"梦幻流行","nameEn":"Dream Pop","parentId":"genre:pop"}})).unwrap();
    let created = read(
        &db,
        json!({"parentId":"genre:pop"}),
        json!({"includeIgnored":true}),
    );
    let id = created["tree"]["items"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(id.starts_with("genre:user:"));
    let replace = |v: &Value| {
        serde_json::from_str::<Value>(&v.to_string().replace(&id, "<new-genre>")).unwrap()
    };
    assert_eq!(replace(&created), oracle["created"]);
    assert!(
        workspace_edit(
            &db,
            &json!({"action":"update","revision":r,"genreId":"genre:pop","parentId":id})
        )
        .is_err()
    );
    assert!(workspace_map(&db,&json!({"revision":r,"provider":"local","value":"missing","create":{"name":"Bad","nameEn":"Bad","parentId":"absent"}})).is_err());
    let r=workspace_edit(&db,&json!({"action":"update","revision":r,"genreId":id,"name":"梦流行","parentId":"genre:rock"})).unwrap();
    assert_eq!(
        replace(&read(&db, json!({"search":"dream"}), json!({}))),
        oracle["moved"]
    );
    workspace_edit(
        &db,
        &json!({"action":"delete","revision":r,"genreId":id,"replacement":"genre:pop"}),
    )
    .unwrap();
    assert_eq!(
        read(
            &db,
            json!({"parentId":"genre:rock"}),
            json!({"includeIgnored":true})
        ),
        oracle["deleted"]
    );
    db.read(|c|{let gid:String=c.query_row("SELECT genre_id FROM music_genre_scoped_aliases WHERE provider='local' AND normalized='dream pop'",[],|r|r.get(0))?;assert_eq!(gid,"genre:pop");Ok(())}).unwrap();
}

#[test]
fn imported_conflicting_aliases_do_not_fall_through_to_a_global_guess() {
    let db = TwilightDb::open_in_memory().unwrap();
    db.write(|tx|{
        let wire=json!({"music_genre_alias_bridges":[
            {"provider":"qq","normalized":"摇滚乐","genre_id":"genre:jazz","ignored":0},
            {"provider":"qq","normalized":"摇滚乐","genre_id":"genre:pop","ignored":0},
            {"provider":"ncm","normalized":"new","genre_id":"genre:pop","ignored":0}],
            "music_genre_import_nodes":[{"genre_id":"genre:pop"}],"music_genre_import_overrides":[{"genre_ids":"[\"genre:pop\",\"genre:folk\"]"}]});
        tx.execute("INSERT INTO app_kv_domains VALUES('backup:music-transport',1,?,0)",[wire.to_string()])?;
        tx.execute("INSERT INTO music_genre_evidence VALUES('collection','a','k','qq','source','fixture','{}','[\"摇滚乐\"]'),('collection','a','n','ncm','source','fixture','{}','[\"new\"]')",[])?;Ok(())
    }).unwrap();
    let page = read(&db, json!({}), json!({}));
    assert_eq!(page["unmapped"]["total"], 1);
    assert_eq!(page["unmapped"]["items"][0]["provider"], "qq");
    let r = workspace_map(
        &db,
        &json!({"revision":rev(&page),"provider":"qq","value":"摇滚乐","genreId":"genre:folk"}),
    )
    .unwrap();
    assert_eq!(read(&db, json!({}), json!({}))["unmapped"]["total"], 0);
    workspace_edit(
        &db,
        &json!({"action":"delete","revision":r,"genreId":"genre:pop","replacement":"genre:folk"}),
    )
    .unwrap();
    db.read(|c| {
        let raw: String = c.query_row(
            "SELECT payload_json FROM app_kv_domains WHERE domain='backup:music-transport'",
            [],
            |r| r.get(0),
        )?;
        let after: Value = serde_json::from_str(&raw)?;
        assert_eq!(
            after["music_genre_import_nodes"][0]["genre_id"],
            "genre:folk"
        );
        assert_eq!(
            after["music_genre_alias_bridges"][2]["genre_id"],
            "genre:folk"
        );
        assert_eq!(
            after["music_genre_import_overrides"][0]["genre_ids"],
            "[\"genre:folk\"]"
        );
        Ok(())
    })
    .unwrap();
}
