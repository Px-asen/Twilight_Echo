use serde_json::{Value, json};
use twilight_db::{
    TwilightDb,
    manual_members::Members,
    personal::get_playlist_items,
    playlist_batch::*,
    playlist_shelf::create_aggregate,
    playlist_view::{PlaylistSnapshot, open_playlist},
};

fn track(id: &str, source: &str) -> Value {
    json!({"id":id,"source":source,"title":"Coast","artist":"Meridian Ensemble","album":"Bay","duration":20,"filePath":if source=="local"{"C:/Music/coast.flac"}else{""},"fileName":"Coast.flac"})
}

#[test]
fn details_are_fenced_and_order_survives_undo() {
    use twilight_db::{
        playlist_history, playlist_lifecycle::edit_details, playlist_shelf::move_card,
    };
    let db = TwilightDb::open_in_memory().unwrap();
    let a = list(&db, "a", &[track("test:a", "test")]);
    let b = list(&db, "b", &[track("test:b", "test")]);
    let version = view(&db, &a).playlist.revision;
    edit_details(&db, &a, version, "New", "Description", true).unwrap();
    assert!(edit_details(&db, &a, version, "Wrong", "", false).is_err());
    save(
        &db,
        &Target::Existing(a.clone()),
        &[track("test:c", "test")],
        None,
        false,
    )
    .unwrap();
    let key = playlist_history::list(&db).unwrap()[0].id;
    assert!(move_card(&db, &a, &b).unwrap());
    let order = |id: &str| {
        serde_json::from_str::<Value>(&view(&db, id).playlist.metadata_json).unwrap()["shelfOrder"]
            .as_i64()
            .unwrap()
    };
    let pos = order(&a);
    assert_ne!(order(&b), pos);
    playlist_history::restore(&db, key).unwrap();
    assert_eq!(order(&a), pos);
    assert_eq!(view(&db, &a).playlist.description, "Description");
}

#[test]
fn imported_failures_are_filtered_before_paging_and_manual_bindings_survive() {
    let db = TwilightDb::open_in_memory().unwrap();
    db.write(|tx|{
        tx.execute("INSERT INTO playlists(id,name,kind,created_at,updated_at) VALUES('p','Original','imported',1,1)",[])?;
        for i in 0..205 {
            let state=match i{201|202=>"network",203=>"ambiguous",204=>"missing",_=>"local"};
            let mut e=json!({"entryId":i.to_string(),"resolution":{"state":state},"original":{"title":"Song"}});
            if i==202 {e["manualBinding"]=json!({"id":"test:a"});}
            tx.execute("INSERT INTO playlist_items(playlist_id,position,entry_id,track_id,added_at,external_entry_json) VALUES('p',?1,?2,?2,1,?3)",rusqlite::params![i,i.to_string(),e.to_string()])?;
        }
        Ok(())
    }).unwrap();
    let page = |filter: &str| {
        twilight_db::external_import::detail(&db, &json!({"id":"p","sort":filter})).unwrap()
    };
    assert_eq!(page("failed")["total"], 2);
    assert_eq!(page("unmatched")["rows"][0]["entryId"], "203");
    assert_eq!(page("playlist")["retryIds"], json!(["201", "204"]));
    assert_eq!(page("playlist")["keys"].as_array().unwrap().len(),205);
    assert_eq!(page("failed")["keys"], json!(["201","202"]));
}

#[test]
fn imported_move_is_occurrence_scoped_and_undoable() {
    use twilight_db::{external_import,playlist_history};
    let db=TwilightDb::open_in_memory().unwrap();
    let dest=list(&db,"Target",&[track("test:b","test")]);
    let meta=json!({"imported":{"membershipRevision":0,"generation":"before"}});
    db.write(|tx|{
        tx.execute("INSERT INTO playlists(id,name,kind,created_at,updated_at,metadata_json) VALUES('p','Original','imported',1,1,?1)",[meta.to_string()])?;
        Ok(())
    }).unwrap();
    let t=track("test:a","test");
    twilight_db::playlist_membership::append_snapshots(&db,"p",&[t.clone(),t,track("test:c","test")]).unwrap();
    db.write(|tx|{
        tx.execute("UPDATE playlist_items SET external_entry_json=json_remove(json_set(external_entry_json,'$.resolution.state','missing'),'$.resolution.track','$.manualBinding') WHERE playlist_id='p' AND position=2",[])?;
        Ok(())
    }).unwrap();
    let original=external_import::document(&db,"p").unwrap();
    let v=view(&db,"p");
    let rev=v.playlist.revision;
    let picked=Members::capture_imported(&db,"p",rev,&v.entry_ids[1..]).unwrap();
    let rows=picked.snapshots().unwrap();
    assert_eq!(rows.len(),1);
    assert_eq!(rows[0]["id"],"test:a");
    assert!(save(&db,&Target::Existing("gone".into()),&rows,Some(&picked),true).is_err());
    assert_eq!(original,external_import::document(&db,"p").unwrap());
    use std::sync::atomic::{AtomicUsize,Ordering};
    let progress=AtomicUsize::new(0);
    let target=Target::Existing(dest.clone());
    save_with_progress(&db,&target,&rows,Some(&picked),true,&|i|progress.store(i,Ordering::Relaxed)).unwrap();
    assert_eq!(progress.load(Ordering::Relaxed),1);
    let doc=external_import::document(&db,"p").unwrap();
    assert_eq!(doc["imported"]["entries"][0],original["imported"]["entries"][0]);
    assert_eq!(doc["imported"]["entries"][1]["position"],1);
    assert_eq!(doc["imported"]["entries"][1]["resolution"]["state"],"missing");
    assert_ne!(doc["imported"]["generation"],original["imported"]["generation"]);
    assert_eq!(view(&db,&dest).entry_ids.len(),2);
    assert!(save(&db,&target,&rows,Some(&picked),true).is_err());
    assert!(remove_imported(&db,"p",rev,&v.entry_ids[..1]).is_err());
    playlist_history::restore(&db,playlist_history::list(&db).unwrap()[0].id).unwrap();
    assert_eq!(external_import::document(&db,"p").unwrap()["imported"]["entries"],original["imported"]["entries"]);
    assert_eq!(view(&db,&dest).entry_ids.len(),1);
    let v=view(&db,"p");
    remove_imported(&db,"p",v.playlist.revision,&v.entry_ids[1..2]).unwrap();
    assert_eq!(view(&db,"p").entry_ids.as_ref(), &[v.entry_ids[0].clone(),v.entry_ids[2].clone()]);
}
fn view(db: &TwilightDb, id: &str) -> PlaylistSnapshot {
    open_playlist(db, id, &Default::default()).unwrap()
}
fn list(db: &TwilightDb, name: &str, rows: &[Value]) -> String {
    save(db, &Target::New(name.into()), rows, None, false)
        .unwrap()
        .0
}
#[test]
fn destination_identity_and_exact_membership() {
    let db = TwilightDb::open_in_memory().unwrap();
    let a = track("local:b", "local");
    let b = track("radio-test:a", "radio-test");
    let old = list(&db, "Night", &[a.clone(), b.clone(), b.clone()]);
    let other = create_aggregate(&db, "Night", None).unwrap();
    let rows = vec![a, b];
    assert_eq!(destinations(&db).unwrap().len(), 2);
    assert_eq!(overlap(&db, &rows).unwrap()[&old], 2);
    assert_eq!(
        save(&db, &Target::Existing(other.clone()), &rows, None, false)
            .unwrap()
            .1,
        2
    );
    assert_eq!(
        save(&db, &Target::Existing(other.clone()), &rows, None, false)
            .unwrap()
            .1,
        0
    );
    assert!(save(&db, &Target::New("Night".into()), &rows, None, false).is_err());
    assert_eq!(get_playlist_items(&db, &old).unwrap().len(), 2);
    assert_eq!(get_playlist_items(&db, &other).unwrap().len(), 2);
}
#[test]
fn grouping_is_a_reversible_view() {
    let db = TwilightDb::open_in_memory().unwrap();
    let rows = vec![
        track("radio-test:a", "radio-test"),
        track("local:b", "local"),
    ];
    let id = list(&db, "Night", &rows);
    let initial = view(&db, &id);
    set_grouped(&db, &initial, true).unwrap();
    let grouped = view(&db, &id);
    assert_eq!(grouped.aggregate.as_ref().unwrap().rows[0].members.len(), 2);
    set_grouped(&db, &grouped, false).unwrap();
    assert_eq!(view(&db, &id).entry_ids, initial.entry_ids);
    let legacy = create_aggregate(&db, "Day", None).unwrap();
    save(&db, &Target::Existing(legacy.clone()), &rows, None, false).unwrap();
    set_grouped(&db, &view(&db, &legacy), false).unwrap();
    let expanded = view(&db, &legacy);
    assert_eq!(expanded.entry_ids.len(), 2);
    assert!(Members::capture(&db, &expanded, 0, &[]).is_ok());
}
#[test]
fn move_rolls_back_and_preserves_occurrences() {
    let db = TwilightDb::open_in_memory().unwrap();
    let id = list(
        &db,
        "One",
        &[track("test:1", "test"), track("test:2", "test")],
    );
    let initial = view(&db, &id);
    let selected = Members::capture(&db, &initial, 1, &[]).unwrap();
    let rows = selected.snapshots().unwrap();
    for bad in [
        Target::Existing(id.clone()),
        Target::Existing("missing".into()),
    ] {
        assert!(save(&db, &bad, &rows, Some(&selected), true).is_err());
        assert_eq!(view(&db, &id).entry_ids, initial.entry_ids);
    }
    let dest = list(&db, "Two", &rows);
    assert_eq!(
        save(
            &db,
            &Target::Existing(dest.clone()),
            &rows,
            Some(&selected),
            true
        )
        .unwrap()
        .1,
        0
    );
    assert_eq!(view(&db, &id).entry_ids.as_ref(), &initial.entry_ids[..1]);
    assert_eq!(view(&db, &dest).entry_ids.len(), 1);
    let action = twilight_db::playlist_history::list(&db).unwrap()[0].id;
    twilight_db::playlist_history::restore(&db, action).unwrap();
    assert_eq!(view(&db, &id).entry_ids, initial.entry_ids);
    assert_eq!(view(&db, &dest).entry_ids.len(), 1);
}
#[test]
fn a_later_change_blocks_both_halves_of_a_move() {
    use twilight_db::playlist_history::*;
    let db = TwilightDb::open_in_memory().unwrap();
    let a = self::list(&db, "Source", &[track("test:a", "test")]);
    let b = self::list(&db, "Destination", &[track("test:b", "test")]);
    let selection = Members::capture(&db, &view(&db, &a), 0, &[]).unwrap();
    let to = Target::Existing(b.clone());
    save(
        &db,
        &to,
        &selection.snapshots().unwrap(),
        Some(&selection),
        true,
    )
    .unwrap();
    let key = list(&db).unwrap()[0].id;
    save(&db, &to, &[track("test:c", "test")], None, false).unwrap();
    assert!(restore(&db, key).is_err());
    assert_eq!(get_playlist_items(&db, &a).unwrap().len(), 0);
    assert_eq!(get_playlist_items(&db, &b).unwrap().len(), 3);
}
#[test]
fn recycle_restores_each_occurrence_once() {
    use twilight_db::{playlist_history, playlist_lifecycle::*};
    let db = TwilightDb::open_in_memory().unwrap();
    let id = list(
        &db,
        "Night",
        &[track("test:a", "test"), track("test:b", "test")],
    );
    let initial = view(&db, &id);
    mutate_playlist(&db, &PlaylistMutation::Delete { id: id.clone() }, None).unwrap();
    let key = playlist_history::list(&db)
        .unwrap()
        .iter()
        .find(|v| v.deleted)
        .unwrap()
        .id;
    playlist_history::restore(&db, key).unwrap();
    assert_eq!(view(&db, &id).entry_ids, initial.entry_ids);
    assert!(playlist_history::restore(&db, key).is_err());
}
#[test]
fn cleanup_keeps_other_versions_and_refuses_stale_preview() {
    let db = TwilightDb::open_in_memory().unwrap();
    let id = list(
        &db,
        "One",
        &[track("test:1", "test"), track("test:2", "test")],
    );
    db.write(|tx|{
        tx.execute("INSERT INTO playlist_items(playlist_id,position,entry_id,track_id,source,portable_path,portable_path_rev,snapshot_json,added_at)
            SELECT playlist_id,2,'copy',track_id,source,portable_path,portable_path_rev,snapshot_json,added_at FROM playlist_items WHERE playlist_id=?1 AND position=0",[&id])?;
        Ok(())
    }).unwrap();
    let before = view(&db, &id);
    let dups = duplicates(&db, &before).unwrap();
    assert_eq!(dups.len(), 2);
    assert!(!dups[0].exact);
    assert!(dups[1].exact);
    let selected = ["copy".to_string()].into();
    clean(&db, &before, &selected).unwrap();
    assert!(clean(&db, &before, &selected).is_err());
    assert_eq!(view(&db, &id).entry_ids.as_ref(), &before.entry_ids[..2]);
}
