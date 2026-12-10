use serde_json::{Value, json};
use twilight_db::{
    TwilightDb,
    exploration_store::{self, ExplorationKind},
    library::{TrackInput, upsert_tracks},
    metadata_work::{self, Command},
};
#[test]
fn real_membership_manual_performance_cache_authorization_and_stale_page() {
    let db = TwilightDb::open_in_memory().unwrap();
    upsert_tracks(
        &db,
        &[TrackInput {
            id: "noct-track".into(),
            source: "local".into(),
            file_path: "D:/disposable/test.flac".into(),
            ..Default::default()
        }],
    )
    .unwrap();
    db.write(|tx|{tx.execute_batch("DELETE FROM catalog_pending WHERE track_id='noct-track'; INSERT INTO catalog_sources(id,source_key,provider,track_id,recording_id,payload,availability) VALUES('noct-source','noct-source','local','noct-track','noct-rec','{}','indexed');")?;
   tx.execute_batch(include_str!("../../../scripts/fixtures/people-search.sql"))?;Ok(())}).unwrap();
    let perf = exploration_store::save_performance(
        &db,
        "noct-work",
        Some("noct-perf"),
        "Nocturne 00",
        &["noct-rec".into()],
    )
    .unwrap();
    assert_eq!(perf.entity.kind, ExplorationKind::Performance);
    assert_eq!(
        exploration_store::get_detail(&db, "noct-perf")
            .unwrap()
            .item
            .unwrap()
            .entity
            .kind,
        ExplorationKind::Performance
    );
    let query = |scope: &str, offset: usize, token: Option<&Value>, contexts: Value| {
        let mut q = json!({"search":"Nocturne","kinds":["artist","work","performance"],"scope":scope,"offset":offset,"limit":10});
        if let Some(t) = token {
            q["token"] = t.clone();
        }
        metadata_work::execute(&db, Command::ExplorationPeople, json!([q, contexts]))
    };
    let library = query("library", 0, None, json!({})).unwrap();
    assert_eq!(library["total"], 13);
    assert_eq!(library["items"].as_array().unwrap().len(), 10);
    assert!(
        library["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["id"] == "noct-perf" && r["kind"] == "performance" && r["sourceCount"] == 1)
    );
    assert!(
        library["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|i| i["sourceCount"] == 1)
    );
    assert_eq!(
        query("library", 10, Some(&library["token"]), json!({})).unwrap()["items"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    assert_eq!(query("catalog", 0, None, json!({})).unwrap()["total"], 15);
    assert_eq!(
        query("library", 0, None, json!({"licensed":"session"})).unwrap()["total"],
        14
    );
    let card = metadata_work::execute(
        &db,
        Command::ExplorationCard,
        json!(["noct-perf", library["token"], {}, "library", 0, ""]),
    )
    .unwrap();
    assert_eq!(card["detail"]["entity"]["kind"], "performance");
    assert!(
        card["relations"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["entity"]["id"] == "noct-rec")
    );
    db.write(|tx| {
        tx.execute(
            "UPDATE music_exploration_state SET revision=revision+1 WHERE id=1",
            [],
        )?;
        Ok(())
    })
    .unwrap();
    assert!(
        query("library", 10, Some(&library["token"]), json!({}))
            .unwrap_err()
            .to_string()
            .contains("变化")
    );
}
