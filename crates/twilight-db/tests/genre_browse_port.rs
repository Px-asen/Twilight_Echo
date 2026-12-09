use serde_json::{Value, json};
use std::collections::BTreeMap;
use twilight_db::{TwilightDb, genre_store::browse::Reader};
fn run(r: &Reader, op: &'static str, v: Value) -> Value {
    r.read(op, v, BTreeMap::new(), ";/").unwrap()
}
pub fn seed(db: &TwilightDb) {
    db.write(|tx|{
 tx.execute_batch("INSERT INTO catalog_entities VALUES('rec','recording','Night Drive','Mira','manual'),('namesake','recording','Night Drive','Orchid','source'),('release','release','Cassette','Mira','source');")?;
 for(id,p,track,rec,format,depth,availability)in [("stream-a","ncm","42","rec","FLAC",24,"indexed"),("stream-b","qq","42","rec","AAC",16,"unknown"),("stream-c","qq","43","namesake","AAC",16,"missing")]{
    let key=json!([p,track]).to_string();let payload=json!({"id":track,"source":p,"title":"Night Drive","artist":if rec=="rec"{"Mira"}else{"Orchid"},"album":"Cassette","albumId":"cassette","format":format,"bitDepth":depth,"sampleRate":48000,"duration":160}).to_string();tx.execute("INSERT INTO catalog_sources(id,source_key,provider,track_id,recording_id,release_id,album_key,payload,availability) VALUES(?,?,?,?,?,'release',?,?,?)",rusqlite::params![id,key,p,track,rec,format!("{p}:cassette"),payload,availability])?;
    tx.execute("INSERT INTO catalog_memberships VALUES('playlist',?)",[id])?;
    tx.execute("INSERT INTO music_genre_evidence VALUES('source',?,'genre',?,'source','file-tag',?,?)",rusqlite::params![id,p,json!({"format":"array","values":["Jazz"]}).to_string(),if id=="stream-b"{json!(["Jazz"])}else{json!([{"value":"Jazz","normalized":"jazz"}])}.to_string()])?;
 }Ok(())}).unwrap()
}
#[test]
fn read_real_sql_backed_frozen_members_facets_and_evidence() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("library.sqlite");
    let db = TwilightDb::open(&p).unwrap();
    seed(&db);
    let r = Reader::open(&p).unwrap();
    let base = run(
        &r,
        "browse",
        json!({"kind":"recording","genreId":"genre:jazz","limit":1}),
    );
    assert_eq!(base["total"], 2);
    assert_eq!(base["items"].as_array().unwrap().len(), 1);
    assert_eq!(base["providers"], json!(["ncm", "qq"]));
    let token = base["token"].clone();
    let scope = json!({"entityId":"rec","genreId":"genre:jazz","token":token});
    let m = run(&r, "members", scope.clone());
    assert_eq!(m["total"], 2);
    assert_eq!(m["items"][0]["sourceId"], "stream-a");
    assert_eq!(m["items"][1]["sourceId"], "stream-b");
    let f = run(
        &r,
        "facets",
        json!({"kind":"recording","dimension":"bitDepth","token":token}),
    );
    assert_eq!(f["total"], 2);
    assert_eq!(
        f["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["value"] == "16")
            .unwrap()["count"],
        2
    );
    let allowed = run(
        &r,
        "contains",
        json!({"scope":scope,"ids":["stream-b","stream-c"]}),
    );
    assert_eq!(allowed, json!(["stream-b"]));
    let e = run(
        &r,
        "evidence",
        json!({"target":{"kind":"source","id":"stream-b"},"offset":0,"limit":20,"revision":token["genresRevision"]}),
    );
    assert_eq!(e["items"][0]["values"][0]["genreId"], "genre:jazz");
    db.write(|tx| {
        tx.execute(
            "UPDATE browse_revisions SET revision=revision+1 WHERE scope='genres'",
            [],
        )?;
        Ok(())
    })
    .unwrap();
    assert!(r.read("members", scope, Default::default(), ";/").is_err());
}

#[test]
fn only_manually_linked_sources_may_fallback_and_queue_rechecks_the_exact_provider() {
    use std::sync::atomic::AtomicBool;
    use twilight_db::{genre_store::browse, queue::QueueInsertItem};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db");
    let db = TwilightDb::open(&path).unwrap();
    seed(&db);
    let r = Reader::open(&path).unwrap();
    let token = run(&r, "browse", json!({"kind":"recording"}))["token"].clone();
    let scope = json!({"entityId":"rec","token":token});
    let ctx = BTreeMap::new();
    let base = r
        .plan(&db, &scope, "stream-a", true, &[], &ctx, ";/")
        .unwrap();
    assert_eq!(base.candidates.len(), 1);
    let rules = json!({"tracks:versions:anchor":{"id":"anchor","label":"Manually linked","sources":["[\"ncm\",\"42\"]","[\"qq\",\"42\"]"],"preferredSource":"[\"qq\",\"42\"]"}});
    twilight_db::personal::upsert_app_kv_domain(&db, "core:versions", 1, &rules.to_string())
        .unwrap();
    assert!(base.track(&db, 0).is_err());
    let p = r
        .plan(&db, &scope, "stream-a", true, &["ncm".into()], &ctx, ";/")
        .unwrap();
    assert_eq!(p.candidates[0].id, "stream-b");
    let direct = r
        .plan(&db, &scope, "stream-a", false, &[], &ctx, ";/")
        .unwrap();
    assert_eq!(direct.candidates.len(), 1);
    assert_eq!(direct.candidates[0].id, "stream-a");
    let qq = p.track(&db, 0).unwrap().unwrap();
    assert_eq!(qq["source"], "qq");
    let item = QueueInsertItem {
        track_id: "42".into(),
        snapshot_json: Some(qq.to_string()),
    };
    assert!(
        direct
            .queue(&db, 0, &item, &AtomicBool::new(false))
            .is_err()
    );
    assert!(p.queue(&db, 0, &item, &AtomicBool::new(true)).is_err());
    let q = p.queue(&db, 0, &item, &AtomicBool::new(false)).unwrap();
    let o = db
        .read(|tx| {
            Ok(tx.query_row(
                "SELECT json_extract(source_meta_json,'$.sourceId') FROM queues WHERE id=?",
                [q.id],
                |r| r.get::<_, String>(0),
            )?)
        })
        .unwrap();
    assert_eq!(o, "stream-b");
    let restricted = json!({"entityId":"rec","source":"ncm","token":token});
    assert_eq!(
        r.plan(&db, &restricted, "stream-a", true, &[], &ctx, ";/")
            .unwrap()
            .candidates
            .len(),
        1
    );
    let rev = token["genresRevision"].as_i64().unwrap();
    let req = json!({"target":{"kind":"source","id":"stream-a"},"revision":rev,"genreIds":[]});
    let next = browse::persist_override(&db, &req).unwrap();
    let e = run(
        &r,
        "evidence",
        json!({"target":req["target"],"revision":next}),
    );
    assert_eq!(e["selection"]["override"], json!([]));
    assert!(browse::persist_override(&db, &req).is_err());
    let reset = json!({"target":req["target"],"revision":next,"genreIds":null});
    let n = browse::persist_override(&db, &reset).unwrap();
    let e = run(&r, "evidence", json!({"target":req["target"],"revision":n}));
    assert!(e["selection"]["override"].is_null());
    assert_eq!(e["selection"]["genreIds"], json!(["genre:jazz"]));
}

#[test]
fn classification_facts_require_live_source_rights_and_frozen_policy() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db");
    let db = TwilightDb::open(&path).unwrap();
    seed(&db);
    let until = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
        + 120_000;
    let payload = json!({"value":"JP","sourceProvider":"ncm","providerContext":"account-a","usage":{"cache":true,"display":true,"crossSource":false,"expiresAt":until}});
    db.write(|tx|{tx.execute("INSERT INTO metadata_identity_links VALUES('id','release','release',1,'licensed','confirmed')",[])?;
       tx.execute("INSERT INTO metadata_facts VALUES('licensed','fixture','country','und',?)",[payload.to_string()])?;Ok(())}).unwrap();
    let r = Reader::open(&path).unwrap();
    let read = |op, q, context: &str, sep: &str| {
        r.read(op, q, BTreeMap::from([("ncm".into(), context.into())]), sep)
    };
    let q = json!({"kind":"recording","dimension":"region"});
    let facet = read("facets", q.clone(), "account-a", ";/").unwrap();
    let jp = |v: &Value| {
        v["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["value"] == "JP")
            .and_then(|n| n["count"].as_u64())
            .unwrap_or(0)
    };
    assert_eq!(jp(&facet), 1, "{facet}");
    assert_eq!(facet["token"]["expiresAt"], until);
    let token = facet["token"].clone();
    let scope =
        json!({"entityId":"rec","filters":[{"dimension":"region","values":["JP"]}],"token":token});
    let m = read("members", scope.clone(), "account-a", ";/").unwrap();
    assert_eq!(m["total"], 1);
    assert_eq!(m["items"][0]["sourceId"], "stream-a");
    assert!(read("members", scope.clone(), "different-account", ";/").is_err());
    assert_eq!(
        jp(&read("facets", q.clone(), "different-account", ";/").unwrap()),
        0
    );
    let policy =
        read("browse", json!({"kind":"recording"}), "account-a", ";/").unwrap()["token"].clone();
    assert!(
        read(
            "members",
            json!({"entityId":"rec","token":policy}),
            "account-a",
            ";"
        )
        .is_err()
    );
    for (cache, display, exp) in [
        (true, false, until),
        (false, true, until),
        (true, true, until - 120_001),
    ] {
        let mut f = payload.clone();
        f["usage"]["display"] = json!(display);
        f["usage"]["cache"] = json!(cache);
        f["usage"]["expiresAt"] = json!(exp);
        db.write(|tx| {
            tx.execute("UPDATE metadata_facts SET payload=?", [f.to_string()])?;
            tx.execute(
                "UPDATE browse_revisions SET revision=revision+1 WHERE scope='metadata'",
                [],
            )?;
            Ok(())
        })
        .unwrap();
        assert_eq!(jp(&read("facets", q.clone(), "account-a", ";").unwrap()), 0);
    }
}
#[test]
fn collection_override_does_not_cross_providers_or_accept_blank_album_identity() {
    use twilight_db::genre_store::browse::persist_override;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db");
    let db = TwilightDb::open(&path).unwrap();
    seed(&db);
    let r = Reader::open(&path).unwrap();
    let b = run(&r, "browse", json!({"kind":"release"}));
    assert_eq!(b["total"], 1);
    let target = json!({"kind":"collection","id":"qq:cassette"});
    let req =
        json!({"target":target,"genreIds":["genre:rock"],"revision":b["token"]["genresRevision"]});
    let revision = persist_override(&db, &req).unwrap();
    let e = run(&r, "evidence", json!({"target":target,"revision":revision}));
    assert_eq!(e["selection"]["genreIds"], json!(["genre:rock"]));
    let foreign = run(
        &r,
        "evidence",
        json!({"target":{"kind":"collection","id":"ncm:cassette"},"revision":revision}),
    );
    assert_ne!(e["selection"]["override"], foreign["selection"]["override"]);
    db.write(|tx|{tx.execute("UPDATE catalog_sources SET payload=json_set(payload,'$.albumId',char(65279,12288,9)) WHERE provider='qq'",[])?;Ok(())}).unwrap();
    assert!(
        persist_override(
            &db,
            &json!({"target":target,"genreIds":[],"revision":revision})
        )
        .is_err()
    );
    assert!(
        r.read(
            "evidence",
            json!({"target":target,"revision":revision}),
            BTreeMap::new(),
            ";/"
        )
        .is_err()
    );
}
