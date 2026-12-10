use rusqlite::params;
use serde_json::json;
use std::collections::BTreeMap;
use twilight_db::{
    TwilightDb,
    album_browse::Browser,
    version_rules::{Operation, Scope},
    version_store as versions,
};
fn fixture() -> TwilightDb {
    let db = TwilightDb::open_in_memory().unwrap();
    db.write(|t|{
 for (id,k) in [("a","release"),("b","release"),("pa","album_project"),("pb","album_project"),("r","recording")]{t.execute("INSERT INTO catalog_entities VALUES(?,?,'Same','The Band','source')",params![id,k])?;}
 t.execute_batch("INSERT INTO catalog_release_projects VALUES('a','pa'),('b','pb');")?;
 for (source,rel,num) in [("visible","a",2),("first","a",1),("homonym","b",3),("cached","a",4)]{
  let v=json!({"id":source,"title":source,"album":"Same","artist":"The Band","filePath":"D:/must-not-leak","streamUrl":"private","trackNumber":num});
  t.execute("INSERT INTO catalog_sources VALUES(?1,?1,'provider',?1,'r',?2,?2,?3,'unknown')",params![source,rel,v.to_string()])?;
  if source!="cached"{t.execute("INSERT INTO catalog_memberships VALUES('music',?)",[source])?;}
 }
 Ok(())}).unwrap();
    db
}
#[test]
fn physical_grouping_exact_scope_pages_and_non_members() {
    let db = fixture();
    let browser = Browser::new(db.clone());
    let p = browser.browse("a", 0, 6, None).unwrap();
    let a = p.current_release.as_ref().unwrap();
    assert_eq!(p.total, 1);
    assert_eq!(p.project.as_ref().unwrap().entity_id, "pa");
    assert_eq!(a.source_count, 2);
    assert_eq!(
        browser.sources("a", &a.id, 0, 1, &p.token).unwrap().items[0].source_id,
        "first"
    );
    let next = browser.sources("a", &a.id, 1, 1, &p.token).unwrap();
    assert_eq!(next.items[0].source_id, "visible");
    assert_eq!(next.providers, ["provider"]);
    assert!(
        !serde_json::to_string(&next)
            .unwrap()
            .contains("must-not-leak")
    );
    for id in ["cached", "homonym"] {
        assert!(!browser.contains_source("a", &a.id, id, &p.token).unwrap());
    }
    assert!(
        browser
            .contains_source("a", &a.id, "visible", &p.token)
            .unwrap()
    );
    let edit = versions::preview(
        &versions::read(&db).unwrap(),
        Scope::Albums,
        Operation::Sources,
        &["a".into(), "b".into()],
        "two sources",
    )
    .unwrap();
    versions::confirm(&db, &edit).unwrap();
    assert!(browser.sources("a", &a.id, 0, 20, &p.token).is_err());
    let manual = db
        .read(|c| {
            Ok(
                c.query_row("SELECT entity_id FROM catalog_versions", [], |r| {
                    r.get::<_, String>(0)
                })?,
            )
        })
        .unwrap();
    let combined = browser.browse(&manual, 0, 6, None).unwrap();
    assert_eq!(combined.project_count, 2);
    assert!(combined.project.is_none());
    assert_eq!(combined.total, 2);
    let again = browser.browse("a", 0, 6, None).unwrap();
    let item = browser
        .sources("a", &again.current_release.unwrap().id, 0, 1, &again.token)
        .unwrap()
        .items
        .remove(0);
    assert_eq!(item.playback_version.unwrap().entity_id, manual);
}

#[test]
fn account_and_usage_fences_are_private_and_invalidate_scope() {
    let db = fixture();
    let browser = Browser::new(db.clone());
    let expiry = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
        + 120_000;
    db.write(|t|{t.execute("INSERT INTO metadata_facts VALUES('target','provider','year','und',?)",[json!({"sourceProvider":"provider","providerContext":"session-a","usage":{"display":true,"cache":true,"expiresAt":expiry}}).to_string()])?;Ok(())}).unwrap();
    let public = browser.browse("a", 0, 1, None).unwrap();
    assert_eq!(public.token.expires_at, None);
    browser.set_provider_contexts(BTreeMap::from([("provider".into(), "session-a".into())]));
    assert!(browser.browse("a", 0, 1, Some(&public.token)).is_err());
    let trusted = browser.browse("a", 0, 1, None).unwrap();
    assert_eq!(trusted.token.expires_at, Some(expiry));
    assert!(
        !serde_json::to_string(&trusted)
            .unwrap()
            .contains("session-a")
    );
    browser.set_provider_contexts(Default::default());
    assert!(
        browser
            .contains_source(
                "a",
                &trusted.current_release.unwrap().id,
                "visible",
                &trusted.token
            )
            .is_err()
    );
}

#[test]
fn scoped_queue_fences_offpage_members_context_cancellation_and_changed_payload() {
    use std::sync::atomic::AtomicBool;
    use twilight_db::{
        album_browse::Scope as PlaybackScope, playlist_migration::source_key,
        queue::QueueInsertItem,
    };
    let db = fixture();
    db.write(|tx|{
        for n in 0..230{
            let id=format!("added:{n:03}");let dto=json!({"id":id,"source":"added","title":"Same","artist":"The Band","trackNumber":n+5});
            tx.execute("INSERT INTO catalog_sources VALUES(?1,?2,'added',?1,'r','a','a',?3,'indexed')",params![id,source_key(&dto)?,dto.to_string()])?;
            tx.execute("INSERT INTO catalog_memberships VALUES('music',?)",[id])?;
        }
        Ok(())
    }).unwrap();
    let b = Browser::new(db.clone());
    let p = b.browse("a", 0, 6, None).unwrap();
    let group = p.current_release.unwrap().id;
    let scope = PlaybackScope {
        entity_id: "a".into(),
        release_id: group,
        token: p.token,
    };
    let anchor = "added:229";
    assert!(b.plan(&scope, "homonym", true, &[]).is_err());
    assert!(b.plan(&scope, "cached", false, &[]).is_err());
    let plan = b.plan(&scope, anchor, true, &[]).unwrap();
    assert!(plan.version_id.is_none());
    assert_eq!(plan.candidates().len(), 1);
    assert_eq!(b.candidate_track(&plan, 0).unwrap().unwrap()["id"], anchor);
    let count = || {
        db.read(|c| Ok(c.query_row("SELECT COUNT(*) FROM queues", [], |r| r.get::<_, i64>(0))?))
            .unwrap()
    };
    let item = QueueInsertItem {
        track_id: anchor.into(),
        snapshot_json: Some(json!({"id":"added:228","source":"added"}).to_string()),
    };
    assert!(
        b.create_source_queue(&plan, 0, &item, &AtomicBool::new(false))
            .is_err()
    );
    let item = QueueInsertItem {
        track_id: anchor.into(),
        snapshot_json: Some(json!({"id":anchor,"source":"added"}).to_string()),
    };
    assert!(
        b.create_source_queue(&plan, 0, &item, &AtomicBool::new(true))
            .is_err()
    );
    assert_eq!(count(), 0);
    let q = b
        .create_source_queue(&plan, 0, &item, &AtomicBool::new(false))
        .unwrap();
    assert_eq!(q.total, 1);
    b.set_provider_contexts(BTreeMap::from([("added".into(), "other-account".into())]));
    assert!(
        b.create_source_queue(&plan, 0, &item, &AtomicBool::new(false))
            .is_err()
    );
    assert_eq!(count(), 1);
}

#[test]
fn preferred_track_version_intersects_the_physical_release_before_provider_order() {
    use twilight_db::album_browse::Scope as PlaybackScope;
    let db = fixture();
    let b = Browser::new(db.clone());
    // Separate physical recordings with an identical title need explicit track rules.
    let op = |op, keys: &[&str]| {
        let p = versions::preview(
            &versions::read(&db).unwrap(),
            Scope::Tracks,
            op,
            &keys.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            "Edits",
        )
        .unwrap();
        versions::confirm(&db, &p).unwrap();
    };
    db.write(|c|{
        c.execute("UPDATE catalog_sources SET provider='stream' WHERE id='visible'",[])?;
        c.execute("INSERT INTO catalog_state(key,value) VALUES('membership_added:first','100'),('membership_added:visible','1')",[])?;
        Ok(())
    }).unwrap();
    let scope = || {
        let p = b.browse("a", 0, 6, None).unwrap();
        PlaybackScope {
            entity_id: "a".into(),
            release_id: p.current_release.unwrap().id,
            token: p.token,
        }
    };
    let ranked = |order: &[String]| {
        b.plan(&scope(), "first", true, order)
            .unwrap()
            .candidates()
            .iter()
            .map(|c| c.id.clone())
            .collect::<Vec<_>>()
    };
    op(
        Operation::Sources,
        &["first", "visible", "homonym", "cached"],
    );
    assert_eq!(ranked(&[]), ["visible", "first"]);
    assert_eq!(ranked(&["provider".into()]), ["first", "visible"]);
    op(Operation::PreferSource, &["visible"]);
    assert_eq!(ranked(&["provider".into()]), ["visible", "first"]);
    // The related album may contain matching titles; exact playback remains a singleton.
    assert_eq!(
        b.plan(&scope(), "first", false, &[]).unwrap().candidates()[0].id,
        "first"
    );
    op(Operation::Split, &["homonym"]);
    op(Operation::Family, &["first", "homonym"]);
    op(Operation::PreferVersion, &["homonym"]);
    // The preferred version exists only in the other release: do not play it or silently use another.
    assert!(ranked(&[]).is_empty());
}

#[test]
fn confirmed_project_pages_do_not_merge_editions_and_expired_grants_invalidate_reads() {
    use std::time::{Duration, SystemTime, UNIX_EPOCH};
    let db = fixture();
    let now = || {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64
    };
    let expiry = now() + 1500;
    db.write(|tx|{
        tx.execute("INSERT INTO identity_targets VALUES('project','internal','album_project','editions','Same')",[])?;
        tx.execute("INSERT INTO metadata_identity_links VALUES('a-project','pa','album_project',1,'project','confirmed')",[])?;
        for n in 0..7{
            let rel=format!("edition-{n}");let proj=format!("project-{n}");let id=format!("s:{n}");
            tx.execute("INSERT INTO catalog_entities VALUES(?,'release','Same','Band','source'),(?,'album_project','Same','Band','source')",params![rel,proj])?;
            tx.execute("INSERT INTO catalog_release_projects VALUES(?,?)",params![rel,proj])?;
            tx.execute("INSERT INTO metadata_identity_links VALUES(?1,?1,'album_project',1,'project','confirmed')",[&proj])?;
            tx.execute("INSERT INTO catalog_sources VALUES(?1,?1,'provider',?1,'r',?2,?2,'{}','indexed')",params![id,rel])?;
            tx.execute("INSERT INTO catalog_memberships VALUES('music',?)",[id])?;
        }
        tx.execute("INSERT INTO metadata_facts VALUES('project','provider','year','und',?)",[json!({"sourceProvider":"provider","providerContext":"account","usage":{"display":true,"cache":true,"expiresAt":expiry}}).to_string()])?;
        Ok(())
    }).unwrap();
    let b = Browser::new(db);
    b.set_provider_contexts(BTreeMap::from([("provider".into(), "account".into())]));
    let p = b.browse("a", 0, 6, None).unwrap();
    assert_eq!(
        (p.total, p.items.len(), p.token.expires_at),
        (8, 6, Some(expiry))
    );
    assert!(p.items[0].current);
    let more = b.browse("a", 6, 6, Some(&p.token)).unwrap();
    assert_eq!(more.items.len(), 2);
    let last = &more.items[1];
    assert!(!p.items.contains(last));
    assert_eq!(b.sources("a", &last.id, 0, 20, &p.token).unwrap().total, 1);
    std::thread::sleep(Duration::from_millis((expiry - now()).max(0) as u64 + 5));
    assert!(b.check(&p.token).is_err());
    assert!(b.sources("a", &last.id, 0, 20, &p.token).is_err());
    assert_eq!(b.browse("a", 0, 6, None).unwrap().token.expires_at, None);
}
