//! Execute the actual Portable Core display projection across provider page boundaries.
use serde_json::json;
use std::{fs, sync::atomic::AtomicBool};
use twilight_core::{TwilightRuntime, TwilightRuntimeConfig};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn complete_part_projection_keeps_queue_indices_after_page_200() {
    let temp = tempfile::tempdir().unwrap();
    let plugins = temp.path().join("plugins");
    let plugin = plugins.join("com.example.parts");
    fs::create_dir_all(&plugin).unwrap();
    fs::write(plugin.join("plugin.json"),json!({"id":"com.example.parts","version":"1.0.0","name":"Parts fixture","description":"Complete projection fixture","author":"Twilight QA","license":"MIT","main":"index.mjs","type":["provider"],"permissions":["network","library:read"],"engines":{"twilightEcho":">=0.20.0"},"apiVersion":4}).to_string()).unwrap();
    fs::write(plugin.join("index.mjs"),r#"
export async function activate(ctx){await ctx.twilight.providers.register({id:'parts-fixture',name:'Parts',capabilities:['library','playlist'],
async fetchPlaylistTracksPage(id,offset=0,limit=200){return{tracks:Array.from({length:Math.min(limit,411-offset)},(_,n)=>{const i=offset+n;return{id:'parts-fixture:'+i,source:'parts-fixture',sourceTrackId:String(i),title:i<410?'Part '+String(i+1).padStart(3,'0'):'Encore',artist:'Fixture',album:'Session',duration:20,...(i<410?{mediaPart:{groupId:'show',groupTitle:'410-part show',count:410,index:i+1,title:'Movement '+(i+1)}}:{})}}),total:411,hasMore:offset+limit<411,nextOffset:offset+limit}},
async getPlaybackUrl(){throw Error('Projection must not request audio')}})}
"#).unwrap();
    let mut config = TwilightRuntimeConfig::isolated(temp.path().join("profile"), None);
    config.plugins_dir = Some(plugins);
    config.bundled_plugins_dir = Some(temp.path().join("absent"));
    config.auto_activate_bundled_providers = false;
    let runtime = TwilightRuntime::new(config).unwrap();
    runtime.initialize_async().await.unwrap();
    runtime
        .set_plugin_enabled("com.example.parts", true)
        .await
        .unwrap();
    let cancel = AtomicBool::new(false);
    let first=runtime.open_provider_browse(json!({"providerId":"parts-fixture","method":"fetchPlaylistTracksPage","args":["show",0,200],"paging":{"offsetArg":1,"limitArg":2}}),&cancel).await.unwrap();
    assert_eq!(first.items.len(), 200);
    assert!(!first.complete);
    let prefix = runtime.visible_browse_rows(&first.scope, 0, &json!({}), &json!({}), &cancel).await.unwrap();
    assert_eq!((prefix.loaded, prefix.complete, prefix.total_rows), (200, false, 1));
    let next = runtime.visible_browse_rows(&first.scope, 1, &json!({}), &json!({}), &cancel).await.unwrap();
    assert_eq!((next.loaded, next.complete, next.total_rows), (411, true, 2));
    assert_eq!(next.rows[1]["index"], 410);
    let folded = runtime
        .provider_browse_rows(&first.scope, 0, &json!({}), &json!({}), &cancel)
        .await
        .unwrap();
    assert_eq!((folded.filtered_total, folded.total_rows), (411, 2));
    assert_eq!(folded.rows[0]["group"]["total"], 410);
    assert_eq!(folded.rows[1]["index"], 410);
    let last = runtime
        .provider_browse_rows(
            &first.scope,
            0,
            &json!({}),
            &json!({"show":{"expanded":true,"page":20}}),
            &cancel,
        )
        .await
        .unwrap();
    assert_eq!((last.total_rows, last.rows.len()), (13, 13));
    assert_eq!(last.rows[1]["index"], 400);
    assert_eq!(last.rows[10]["index"], 409);
    assert_eq!(last.rows[11]["pageCount"], 21);
    assert_eq!(last.rows[12]["index"], 410);
    let queue = runtime
        .provider_browse_window(&first.scope, 400, 10, &json!({}), &cancel)
        .await
        .unwrap();
    assert_eq!(queue.items[0]["id"], last.rows[1]["track"]["id"]);
    assert_eq!(queue.items[9]["id"], last.rows[10]["track"]["id"]);
    let filtered = runtime
        .provider_browse_rows(
            &first.scope,
            0,
            &json!({"query":"Part 407"}),
            &json!({}),
            &cancel,
        )
        .await
        .unwrap();
    assert_eq!((filtered.filtered_total, filtered.total_rows), (1, 3));
    assert_eq!(filtered.rows[0]["group"]["count"], 410);
    assert_eq!(filtered.rows[0]["group"]["total"], 1);
    assert_eq!(filtered.rows[1]["index"], 0);
    assert_eq!(filtered.rows[1]["track"]["id"], "parts-fixture:406");
    runtime.close_provider_browse(&first.scope).await.unwrap();
    runtime.shutdown_async().await.unwrap();
}
