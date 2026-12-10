use serde_json::json;
use std::{
    fs,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use twilight_core::{DiscoveryKind, NcmShelf, NcmSongs, TwilightRuntime, TwilightRuntimeConfig};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn public_entity_links_keep_provider_and_reject_stale_context() {
    let temp = tempfile::tempdir().unwrap();
    let plugins = temp.path().join("plugins");
    let plugin = plugins.join("com.example.entities");
    fs::create_dir_all(&plugin).unwrap();
    fs::write(plugin.join("plugin.json"),json!({"id":"com.example.entities","version":"1.0.0","name":"Entity fixture","description":"Public entity navigation test","author":"Twilight QA","license":"MIT","main":"index.mjs","type":["provider"],"permissions":["library:read"],"engines":{"twilightEcho":">=0.20.0"},"apiVersion":4}).to_string()).unwrap();
    fs::write(plugin.join("index.mjs"),r#"
export async function activate(ctx) {
 let followed=false;
 const track=id=>({id:'entities:'+id,source:'entities',sourceTrackId:id,title:id,artist:'Same',artists:[{id:2,name:'Same'}],album:'Entity Album',albumId:'album-9',duration:23});
 await ctx.twilight.providers.register({id:'entities',name:'Entities',capabilities:['library','playlist','search'],ui:{streamingHome:{requiresLogin:false},streamingSections:[{id:'daily',title:'Daily',method:'fetchRecommendSongs'}]},
 fetchRecommendSongs:async()=>[track('recommendation')],fetchPlaylistTracks:async()=>[track('playlist')],
 fetchArtistTopSongs:async id=>[track('artist-'+id)],fetchAlbumTracks:async id=>[track('album-'+id)],
 searchArtists:async()=>({items:[{id:1,name:'Same',picUrl:'wrong'},{id:2,name:'Same',picUrl:'right'}],total:2}),
 fetchArtistAlbums:async id=>[{id:'album-9',name:'Entity Album',artistId:id,isExplicit:true}],fetchArtistIntro:async id=>'Artist '+id,
 fetchArtistFollowState:async()=>followed,followArtist:async(_id,next)=>{followed=next;return true}
 });
}
"#).unwrap();
    let mut config = TwilightRuntimeConfig::isolated(temp.path().join("profile"), None);
    config.plugins_dir = Some(plugins);
    config.bundled_plugins_dir = Some(temp.path().join("absent"));
    config.auto_activate_bundled_providers = false;
    let rt = TwilightRuntime::new(config).unwrap();
    rt.initialize_async().await.unwrap();
    rt.set_plugin_enabled("com.example.entities", true)
        .await
        .unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let context = rt
        .discovery_context(DiscoveryKind::Home, Some("entities".into()), cancel.clone())
        .await
        .unwrap();
    let matches = rt
        .discovery_entity_read(
            &context,
            NcmShelf::ArtistLookup,
            &json!({"name":"Same"}),
            &cancel,
        )
        .await
        .unwrap();
    assert_eq!(matches["items"][1]["id"], 2);
    let artist = rt
        .open_discovery_entity(&context, &NcmSongs::Artist, &json!({"id":2}), &cancel)
        .await
        .unwrap();
    assert_eq!(artist.items[0]["id"], "entities:artist-2");
    assert_eq!(artist.scope.provider, "entities");
    let album = rt
        .open_discovery_entity(
            &context,
            &NcmSongs::Album,
            &json!({"id":"album-9"}),
            &cancel,
        )
        .await
        .unwrap();
    assert_eq!(album.items[0]["id"], "entities:album-album-9");
    assert!(
        rt.open_discovery_entity(&context, &NcmSongs::Ranking, &json!({"id":1}), &cancel)
            .await
            .is_err()
    );
    let fresh = rt
        .discovery_follow_artist(&context, &json!(2), true, cancel.clone())
        .await
        .unwrap();
    assert_eq!(
        rt.discovery_entity_read(&fresh, NcmShelf::ArtistFollowed, &json!({"id":2}), &cancel)
            .await
            .unwrap(),
        true
    );
    let canceled = AtomicBool::new(true);
    assert!(
        rt.discovery_entity_read(&fresh, NcmShelf::ArtistIntro, &json!({"id":2}), &canceled)
            .await
            .is_err()
    );
    rt.close_provider_browse(&artist.scope).await.unwrap();
    rt.close_provider_browse(&album.scope).await.unwrap();
    rt.set_plugin_enabled("com.example.entities", false)
        .await
        .unwrap();
    assert!(
        rt.open_discovery_entity(&fresh, &NcmSongs::Album, &json!({"id":"album-9"}), &cancel)
            .await
            .is_err()
    );
    assert!(
        rt.discovery_entity_read(&fresh, NcmShelf::ArtistIntro, &json!({"id":2}), &cancel)
            .await
            .is_err()
    );
    cancel.store(true, Ordering::Release);
    rt.shutdown_async().await.unwrap();
}
