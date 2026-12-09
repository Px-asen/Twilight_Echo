use serde_json::{Value, json};
use std::fs;
use twilight_core::twilight_db::queue::{QueueInsertItem, read_queue_page};
use twilight_core::{
    PlaybackOrderMode, TwilightRuntime, TwilightRuntimeConfig,
    queue_playlist::{Provider, Target},
};

#[tokio::test]
async fn queue_picker_targets_its_provider_and_occurrence_with_owned_lists_and_account_fence() {
    let tmp = tempfile::tempdir().unwrap();
    let plugins = tmp.path().join("plugins");
    let plugin = "com.example.queue-picker";
    let source = "queue-fixture";
    let dir = plugins.join(plugin);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("plugin.json"),json!({"id":plugin,"version":"1.0.0","name":"Queue fixture","description":"Queue write fixture","author":"Twilight QA","license":"MIT","main":"index.mjs","type":["provider"],"permissions":["network","library:read","library:write"],"engines":{"twilightEcho":">=0.20.0"},"apiVersion":4}).to_string()).unwrap();
    fs::write(dir.join("index.mjs"),r#"
let writes=[],created=0,fail=true,account='North',events=[];
export async function activate(ctx){await ctx.twilight.providers.register({
  id:'queue-fixture',name:'Queue Cloud',capabilities:['login','library','playlist'],
  async checkLogin(){return {loggedIn:!!account,profile:{id:account}}},
  async logout(){events.push('logout');account=null;return true},
  async search(){await new Promise(r=>setTimeout(r,500));return {tracks:[]}},
  async fetchUserLibrary(){return {playlists:[{id:10,name:'Owned',owned:true},{id:20,name:'Subscribed',owned:false},{id:30,name:'Unmarked'}]}},
  async createPlaylist(name){created++;return {id:100+created,name,owned:true}},
  async addTracksToPlaylist(id,ids){
    if(id===999){events.push('start:'+account);await new Promise(r=>setTimeout(r,180))}
    if(id>100&&fail){fail=false;throw Error('fixture retry')}
    writes.push({id,ids,account});if(id===999)events.push('write:'+account);return true
  },
  async fetchPlaylistTracks(){return [{id:'queue-fixture:receipt',title:JSON.stringify({writes,created,events})}]}
})}
"#).unwrap();
    let mut cfg = TwilightRuntimeConfig::isolated(tmp.path().join("profile"), None);
    cfg.plugins_dir = Some(plugins);
    cfg.bundled_plugins_dir = Some(tmp.path().join("absent"));
    cfg.auto_activate_bundled_providers = false;
    let rt = TwilightRuntime::new(cfg).unwrap();
    rt.initialize_async().await.unwrap();
    rt.set_plugin_enabled(plugin, true).await.unwrap();
    let items: Vec<_> = (0..3)
        .map(|i| QueueInsertItem {
            track_id: format!("{source}:{i}"),
            snapshot_json: Some(
                json!({"title":format!("Version {i}"),"source":source}).to_string(),
            ),
        })
        .collect();
    let q = rt
        .app()
        .playback()
        .load_tracks(&items, 0, PlaybackOrderMode::Sequential, "test", false)
        .unwrap()
        .window
        .unwrap()
        .queue;
    let row = read_queue_page(rt.app().db(), &q.id, 0, 3)
        .unwrap()
        .items
        .remove(1);
    let target = Target::capture(&rt, &q.id, q.revision, &row.entry_id).unwrap();
    let p = Provider::load(&rt, &target).await.unwrap().unwrap();
    assert_eq!(p.id, source);
    assert!(p.writable && p.can_create);
    assert_eq!(p.playlists.len(), 1);
    assert_eq!(p.playlists[0]["id"], 10);
    rt.app()
        .playback()
        .edit_queue_entry(
            &q.id,
            q.revision,
            &row.entry_id,
            twilight_core::playback::QueueEntryAction::MoveBy(1),
        )
        .unwrap();
    p.add(&rt, &target, json!(10)).await.unwrap();
    let created = p.create(&rt, &target, "Recovered playlist").await.unwrap();
    assert!(p.add(&rt, &target, created["id"].clone()).await.is_err());
    p.add(&rt, &target, created["id"].clone()).await.unwrap();
    let receipt = rt
        .plugin_manager()
        .invoke_provider(plugin, source, "fetchPlaylistTracks", &[json!(10)], None)
        .await
        .unwrap();
    let receipt: Value = serde_json::from_str(receipt[0]["title"].as_str().unwrap()).unwrap();
    assert_eq!(
        receipt,
        json!({"writes":[{"id":10,"ids":["1"],"account":"North"},{"id":101,"ids":["1"],"account":"North"}],"created":1,"events":[]})
    );
    // Fill all RPC slots. The captured account must survive both the queue wait
    // and the suspended provider write while logout requests its exclusive lease.
    let occupy = || async {
        rt.plugin_manager()
            .invoke_provider(plugin, source, "search", &[json!("hold")], None)
            .await
            .unwrap();
    };
    let rt_ref = &rt;
    let wait_for = |queued: bool| async move {
        for _ in 0..100 {
            let state = rt_ref
                .plugin_manager()
                .worker_diagnostics(Some(plugin))
                .await;
            if state.iter().any(|s| {
                if queued {
                    s.queued_rpcs > 0
                } else {
                    s.in_flight_rpcs == 4
                }
            }) {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        panic!(
            "RPC {} was not observed",
            if queued { "queue" } else { "saturation" }
        );
    };
    tokio::join!(occupy(), occupy(), occupy(), occupy(), async {
        wait_for(false).await;
        let (write, logout) = tokio::join!(p.add(&rt, &target, json!(999)), async {
            wait_for(true).await;
            rt.plugin_manager()
                .invoke_provider(plugin, source, "logout", &[], None)
                .await
        });
        write.unwrap();
        logout.unwrap();
    });
    let receipt = rt
        .plugin_manager()
        .invoke_provider(plugin, source, "fetchPlaylistTracks", &[json!(10)], None)
        .await
        .unwrap();
    let receipt: Value = serde_json::from_str(receipt[0]["title"].as_str().unwrap()).unwrap();
    assert_eq!(
        receipt["events"],
        json!(["start:North", "write:North", "logout"])
    );
    assert_eq!(receipt["writes"][2]["account"], "North");
    assert!(
        p.add(&rt, &target, json!(10)).await.is_err(),
        "stale account must not receive the write"
    );
    rt.shutdown_async().await.unwrap();
}
