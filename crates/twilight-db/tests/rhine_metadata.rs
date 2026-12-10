use serde_json::{Value, json};
use twilight_db::{TwilightDb, rhine_metadata as docs, rhine_library::Reader, library::{TrackInput,upsert_tracks}};
const PLUGIN:&str="com.twilightecho.experience.rhine-lab";

fn fixture() -> (TwilightDb,Vec<twilight_db::rhine_library::Album>) {
    let db=TwilightDb::open_in_memory().unwrap();
    let tracks=[("a","Alice"),("b","Bob")].into_iter().map(|(id,artist)|TrackInput {
        id:id.into(), title:"Song".into(), album:"Same title".into(),artist:artist.into(),
        file_path:format!("D:/Music/{artist}/01.flac"),source:"local".into(),genre:"Jazz".into(),..Default::default()
    }).collect::<Vec<_>>();
    upsert_tracks(&db,&tracks).unwrap();
    twilight_db::local_catalog::backfill_batch(&db,200).unwrap();
    let albums=Reader::new(db.clone()).page(0,100,None).unwrap().albums;
    assert_eq!(albums.len(),2);
    (db,albums)
}
fn open(db:&TwilightDb,id:&str)->Value {
    docs::open(db,PLUGIN,json!({"revision":7,"value":{"version":1,"albums":{id:{"title":"Same title","description":"Retained prose","descriptionSource":{"name":"Old provider"}}}}})).unwrap()
}

#[test]
fn published_identity_history_conflicts_and_deleted_bindings_are_atomic() {
    let (db,albums)=fixture();let id=&albums[0].id;let other=&albums[1].id;
    assert!(docs::read(&db,PLUGIN).unwrap().is_none());
    let initial=open(&db,id);
    assert_eq!(docs::open(&db,PLUGIN,json!({"revision":0,"value":{}})).unwrap(),initial);
    let inventory=docs::inspect(&db,PLUGIN,"inventory",json!({"offset":0,"limit":100})).unwrap();
    assert_eq!(inventory["items"][0]["disposition"],"bound");
    assert_eq!(inventory["items"][0]["bindings"][0]["collectionId"],albums[0].collection_id);
    assert!(initial["value"]["albums"].get(other).is_none(),"same title must not merge artists");
    let mut edit=initial.clone();edit["value"]["albums"][id]["description"]=json!("Manual description");
    let saved=docs::edit(&db,PLUGIN,edit.clone(),false).unwrap();assert_eq!(saved["revision"],8);
    assert!(docs::edit(&db,PLUGIN,edit,false).is_err());
    assert_eq!(docs::read(&db,PLUGIN).unwrap().unwrap(),saved);
    assert_eq!(docs::history(&db,PLUGIN,0,100).unwrap()["revisions"],json!([7]));
    let restored=docs::restore(&db,PLUGIN,7,8).unwrap();
    assert_eq!(restored["revision"],9);assert_eq!(restored["value"],initial["value"]);
    assert!(docs::restore(&db,PLUGIN,7,8).is_err());
    let removed=docs::edit(&db,PLUGIN,json!({"revision":9,"value":{"albums":{}}}),false).unwrap();
    db.read(|c|{let n:i64=c.query_row("SELECT count(*) FROM metadata_legacy_bindings",[],|r|r.get(0))?;assert_eq!(n,0);Ok(())}).unwrap();
    let mut added=removed;added["value"]["albums"][id]=initial["value"]["albums"][id].clone();
    docs::edit(&db,PLUGIN,added,false).unwrap();
    assert_eq!(docs::inspect(&db,PLUGIN,"status",json!({})).unwrap()["counts"]["bound"],1);
}

#[test]
fn automatic_results_preserve_manual_clears_and_external_ai_receipts() {
    let (db,albums)=fixture();let id=&albums[0].id;let other=&albums[1].id;
    let mut current=open(&db,id);
    current["value"]["albums"][id]["description"]=json!("");
    current["value"]["albums"][other]=json!({"description":"Imported AI prose","descriptionSource":{"method":"external-ai","name":"User import"}});
    current=docs::edit(&db,PLUGIN,current,false).unwrap();
    let mut provider=current.clone();
    for target in [id,other] {
        provider["value"]["albums"][target]["description"]=json!("Provider text");
        provider["value"]["albums"][target]["descriptionSource"]=json!({"name":"Provider"});
        provider["value"]["albums"][target]["online"]=json!({"status":"matched"});
    }
    let saved=docs::edit(&db,PLUGIN,provider,true).unwrap();
    for target in [id,other] {
        assert_eq!(saved["value"]["albums"][target]["description"],current["value"]["albums"][target]["description"]);
        assert_eq!(saved["value"]["albums"][target]["descriptionSource"],current["value"]["albums"][target]["descriptionSource"]);
        assert_eq!(saved["value"]["albums"][target]["online"]["status"],"matched");
    }
}

#[test]
fn provenance_reviews_check_exact_text_and_revision_and_restore_uncertainty() {
    let (db,albums)=fixture();let id=&albums[0].id;open(&db,id);
    let list=docs::inspect(&db,PLUGIN,"provenance.list",json!({})).unwrap();assert_eq!(list["total"],1);
    let mut review=json!({"expectedRevision":7,"albumId":id,"snapshotRevision":-1,"description":"Wrong","disposition":"manual"});
    assert!(docs::inspect(&db,PLUGIN,"provenance.review",review.clone()).is_err());
    review["description"]=json!("Retained prose");
    let result=docs::inspect(&db,PLUGIN,"provenance.review",review.clone()).unwrap();
    assert_eq!(result["revision"],8);assert_eq!(result["total"],0);
    assert!(docs::inspect(&db,PLUGIN,"provenance.review",review).is_err());
}

#[test]
fn shared_genres_preserve_modern_edits_and_reject_conflicts_with_full_rollback() {
    let (db,albums)=fixture();let id=&albums[0].id;let collection=&albums[0].collection_id;
    let mut current=open(&db,id);
    current["value"]["rules"]=json!({"version":1,"genres":[{"id":"quiet","name":"Quiet","aliases":["Soft Jazz"]}],"albumOverrides":{id:"quiet"}});
    current=docs::edit(&db,PLUGIN,current,false).unwrap();
    let imported=db.read(|c|Ok(c.query_row("SELECT id FROM music_genres WHERE name='Quiet'",[],|r|r.get::<_,String>(0))?)).unwrap();
    db.read(|c|{
        let raw:String=c.query_row("SELECT payload_json FROM app_kv_domains WHERE domain='backup:music-transport'",[],|r|r.get(0))?;
        let data:Value=serde_json::from_str(&raw)?;
        assert_eq!(data["music_genre_import_overrides"][0]["target_id"],*collection);
        assert_eq!(data["music_genre_import_overrides"][0]["genre_ids"],json!([&imported]).to_string());Ok(())
    }).unwrap();
    let rev=twilight_db::genre_store::workspace_read(&db,&json!({}),&json!({})).unwrap()["tree"]["revision"].as_i64().unwrap();
    twilight_db::genre_store::workspace_edit(&db,&json!({"revision":rev,"action":"update","genreId":imported,"name":"Modern name"})).unwrap();
    current=docs::read(&db,PLUGIN).unwrap().unwrap();assert_eq!(current["value"]["rules"]["genres"][0]["name"],"Modern name");
    db.write(|c|{c.execute("INSERT INTO music_genre_overrides(target_kind,target_id,genre_ids_json,updated_at) VALUES('collection',?,'[]',0)",[collection])?;Ok(())}).unwrap();
    let before=current.clone();
    current["value"]["rules"]["albumOverrides"]=json!({});
    current["value"]["albums"][id]["description"]=json!("Must roll back");
    assert!(docs::edit(&db,PLUGIN,current,false).is_err());
    assert_eq!(docs::read(&db,PLUGIN).unwrap().unwrap(),before);
    assert_eq!(docs::history(&db,PLUGIN,0,100).unwrap()["revisions"],json!([7]));
}

#[test]
fn durable_legacy_queries_share_claim_recovery_cancel_and_source_fences() {
    use twilight_db::metadata_work::{Command as C,execute};
    let (db,albums)=fixture();let album=&albums[0];open(&db,&album.id);
    let revision=Reader::new(db.clone()).page(0,1,None).unwrap().revision;
    let call=|op,args|execute(&db,op,args).unwrap();
    let begin=|batch:&str,now:i64|{
        let doc=docs::read(&db,PLUGIN).unwrap().unwrap();
        call(C::LegacyBegin,json!([{"id":batch,"pluginId":PLUGIN,"operation":"enrich","expected":1,"documentRevision":doc["revision"]},now]));
        call(C::LegacyStage,json!([batch,[{"album":album,"collectionId":album.collection_id,"contentRevision":revision,"force":false}],now]));
        call(C::LegacyPublish,json!([batch,now]));
    };
    begin("first",100);
    let old=call(C::Claim,json!([100]));assert_eq!(old["job"]["type"],"legacy");
    call(C::Recover,json!([110]));
    let work=call(C::Claim,json!([110]));assert_eq!(work["job"]["generation"],2);
    let lookup=json!({"state":"legacy_result","lookup":{"operation":"enrich","value":{"description":"Provider result","online":{"status":"matched"}}},"taskState":"completed","outcome":"matched","reason":null});
    assert_eq!(call(C::Finish,json!([old,lookup,120])),false);
    assert_eq!(call(C::Finish,json!([work,lookup,120])),true);
    assert_eq!(docs::read(&db,PLUGIN).unwrap().unwrap()["value"]["albums"][&album.id]["description"],"Provider result");
    assert_eq!(call(C::LegacyStatus,json!([PLUGIN,"enrich"]))["updated"],1);
    begin("cancelled",130);let pending=call(C::Claim,json!([130]));
    call(C::LegacyCancel,json!([PLUGIN,"enrich",131]));
    assert_eq!(call(C::Finish,json!([pending,lookup,132])),false);
    assert_eq!(call(C::LegacyStatus,json!([PLUGIN,"enrich"]))["cancelled"],1);
    begin("changed",140);let work=call(C::Claim,json!([140]));
    twilight_db::library::patch_track(&db,&album.tracks[0].id,&twilight_db::library::TrackPatch{title:Some("Changed source".into()),..Default::default()}).unwrap();
    assert_eq!(call(C::Finish,json!([work,lookup,141])),false);
    assert_eq!(call(C::LegacyStatus,json!([PLUGIN,"enrich"]))["cancelled"],1);
}
