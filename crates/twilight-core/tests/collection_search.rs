use serde_json::json;
use std::{
    fs,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use twilight_core::{
    CollectionSearchRequest, SongSearchScope, TwilightRuntime, TwilightRuntimeConfig,
    twilight_db::{
        collection_search::Kind,
        library::{TrackInput, TrackPatch, patch_track, upsert_tracks},
    },
};
fn flag() -> Arc<AtomicBool> {
    Arc::new(AtomicBool::new(false))
}
fn request(
    kind: Kind,
    scope: SongSearchScope,
    offset: usize,
    query: &str,
) -> CollectionSearchRequest {
    CollectionSearchRequest {
        kind,
        scope,
        query: query.into(),
        limit: 30,
        offset,
    }
}
use twilight_core::collection_key as key;
#[tokio::test]
async fn native_collection_pages_order_details_failure_cancellation_and_stale_local() {
    let dir = tempfile::tempdir().unwrap();
    let plugins = dir.path().join("plugins");
    let plugin = plugins.join("fixture");
    fs::create_dir_all(&plugin).unwrap();
    fs::write(plugin.join("plugin.json"),json!({"id":"com.example.collections","name":"Collections fixture","version":"1.0.0","description":"Test","author":"Test","license":"MIT","type":["provider"],"main":"index.js","engines":{"twilightEcho":">=0.20.0"},"apiVersion":4,"permissions":["network"]}).to_string()).unwrap();
    fs::write(plugin.join("index.js"),r#"module.exports={async activate(ctx){
      function tracks(id,n){return Array.from({length:n},(_,i)=>({id:id+':'+i,source:id,title:'Detail '+i,artist:'Artist',album:'Collection',filePath:'',duration:40}))}
      for(const [id,total] of [['z-first',47],['a-second',7]]){
        const search=async(query,limit,offset)=>{if(query==='slow')await new Promise(r=>setTimeout(r,400));if(query==='allfail')throw Error('requested failure');return {total,items:Array.from({length:Math.max(0,Math.min(limit,total-offset))},(_,i)=>({id:offset+i,name:'Needle '+(offset+i),artist:'Artist',cover:i===0?'file:///private/head.jpg':'cover://granted',hidden:'private',musicSize:65,trackCount:65}))}};
        await ctx.twilight.mediaProviders.register({id,name:id,searchSongs:search,searchAlbums:search,searchArtists:search,searchPlaylists:search,
        async fetchAlbumTracks(id){if(id===3)throw Error('album unavailable');return tracks('z-first',65)},async fetchArtistTopSongs(){return tracks('z-first',35)},
        async fetchPlaylistTracksPage(id,offset,limit){if(id===2)return {items:tracks('z-first',offset===0?limit:1)};if(id===3)return {tracks:[],hasMore:true,nextOffset:offset};return offset===0?{tracks:tracks('z-first',7),total:null,nextOffset:50,hasMore:true}:{tracks:tracks('z-first',2),total:null,hasMore:false}},
        async getPlaybackUrl(){return {url:'missing-test.wav'}}});
      }
      await ctx.twilight.mediaProviders.register({id:'broken',name:'Broken collection',async searchAlbums(){throw Error('fixture failure')},async searchArtists(){throw Error('fixture failure')},async searchPlaylists(){throw Error('fixture failure')}});
    }}"#).unwrap();
    let mut config = TwilightRuntimeConfig::isolated(dir.path().join("profile"), None);
    config.plugins_dir = Some(plugins);
    config.bundled_plugins_dir = Some(dir.path().join("none"));
    config.auto_activate_bundled_providers = false;
    let rt = Arc::new(TwilightRuntime::bootstrap(config).await.unwrap());
    rt.set_plugin_enabled("com.example.collections", true)
        .await
        .unwrap();
    let tracks = (0..1207)
        .map(|i| TrackInput {
            id: format!("local-{i}"),
            source: "local".into(),
            title: format!("Song {i}"),
            artist: format!("Needle Artist {}", i % 35),
            album: format!("Needle Album {}", i % 35),
            album_id: Some(format!("release-{}", i % 35)),
            file_path: format!("D:/Collections/{i}.flac"),
            track_number: Some(1207 - i as i64),
            ..Default::default()
        })
        .collect::<Vec<_>>();
    upsert_tracks(rt.app().db(), &tracks).unwrap();
    for kind in [Kind::Albums, Kind::Artists] {
        let first = rt
            .search_collections(request(kind, SongSearchScope::All, 0, "Needle"), flag())
            .await
            .unwrap();
        assert_eq!(first.total, 89, "{:?} {:?}", first.warnings, first.sources);
        assert_eq!(first.items.len(), 30);
        assert!(first.items.iter().all(|v| v["providerId"] == "local"));
        assert!(first.warnings.iter().any(|s| s.contains("fixture failure")));
        let next = rt
            .search_collections(request(kind, SongSearchScope::All, 30, "Needle"), flag())
            .await
            .unwrap();
        assert_eq!(next.items.len(), 30);
        assert_eq!(next.items[4]["providerId"], "local");
        assert_eq!(next.items[5]["providerId"], "z-first");
        assert_eq!(next.items[5]["id"], 0);
        let tail = rt
            .search_collections(request(kind, SongSearchScope::All, 60, "Needle"), flag())
            .await
            .unwrap();
        assert_eq!(tail.items.len(), 29);
        assert_eq!(tail.items[21]["providerId"], "z-first");
        assert_eq!(tail.items[22]["providerId"], "a-second");
        assert!(!tail.has_more);
        let remote = Arc::new(
            rt.search_collections(
                request(
                    kind,
                    SongSearchScope::Provider("z-first".into()),
                    0,
                    "Needle",
                ),
                flag(),
            )
            .await
            .unwrap(),
        );
        assert!(remote.items[0]["cover"].is_null());
        assert!(remote.items[0].get("hidden").is_none());
        assert_eq!(remote.items[1]["cover"], "cover://granted");
        let id = key(&remote.items[0]);
        let detail = rt
            .open_collection(remote.clone(), &id, 0, None, flag())
            .await
            .unwrap();
        assert_eq!(detail.songs.items.len(), 30);
        assert_eq!(detail.next_offset, Some(30));
        let next = rt
            .open_collection(remote, &id, 30, detail.provider_tracks, flag())
            .await
            .unwrap();
        assert_eq!(
            next.songs.items.len(),
            if kind == Kind::Albums { 30 } else { 5 }
        );
    }
    let local = Arc::new(
        rt.search_collections(
            request(Kind::Albums, SongSearchScope::Local, 0, "Needle"),
            flag(),
        )
        .await
        .unwrap(),
    );
    let id = key(&local.items[0]);
    let detail = rt
        .open_collection(local.clone(), &id, 0, None, flag())
        .await
        .unwrap();
    assert!(detail.songs.local_records.len() >= 30);
    let members = detail.songs.local_query_ids.as_ref().unwrap();
    assert_eq!(members.len(), detail.total);
    assert!(members.len() > detail.songs.items.len());
    assert!(
        detail
            .songs
            .items
            .iter()
            .zip(members)
            .all(|(s, id)| s.track["id"] == id.as_str())
    );
    let first = detail.songs.items[0].track["id"].as_str().unwrap();
    assert!(first.starts_with("local-"));
    patch_track(
        rt.app().db(),
        first,
        &TrackPatch {
            title: Some("changed".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        rt.open_collection(local, &id, 0, None, flag())
            .await
            .is_err()
    );
    let playlists = Arc::new(
        rt.search_collections(
            request(
                Kind::Playlists,
                SongSearchScope::Provider("z-first".into()),
                0,
                "Needle",
            ),
            flag(),
        )
        .await
        .unwrap(),
    );
    let id = key(&playlists.items[0]);
    let detail = rt
        .open_collection(playlists.clone(), &id, 0, None, flag())
        .await
        .unwrap();
    assert!(!detail.total_known);
    assert_eq!(detail.songs.items.len(), 7);
    assert_eq!(detail.next_offset, Some(50));
    let next = rt
        .open_collection(
            playlists.clone(),
            &id,
            50,
            detail.provider_tracks.clone(),
            flag(),
        )
        .await
        .unwrap();
    assert_eq!(next.songs.items.len(), 2);
    assert_eq!(next.next_offset, None);
    assert_eq!(
        (
            next.offset,
            next.display_offset,
            next.total,
            next.total_known
        ),
        (50, 7, 9, true)
    );
    assert!(
        rt.open_collection(
            playlists.clone(),
            &key(&playlists.items[1]),
            50,
            next.provider_tracks,
            flag()
        )
        .await
        .is_err()
    );
    let implicit = key(&playlists.items[2]);
    let start = rt
        .open_collection(playlists.clone(), &implicit, 0, None, flag())
        .await
        .unwrap();
    assert_eq!(start.next_offset, Some(30));
    let end = rt
        .open_collection(
            playlists.clone(),
            &implicit,
            30,
            start.provider_tracks,
            flag(),
        )
        .await
        .unwrap();
    assert_eq!(
        (
            end.display_offset,
            end.total,
            end.total_known,
            end.next_offset
        ),
        (30, 31, true, None)
    );
    assert!(
        rt.open_collection(
            playlists.clone(),
            &key(&playlists.items[3]),
            0,
            None,
            flag()
        )
        .await
        .is_err()
    );
    assert!(
        rt.search_collections(
            request(Kind::Artists, SongSearchScope::All, 0, "allfail"),
            flag()
        )
        .await
        .is_err()
    );
    let cancelled = flag();
    let copy = cancelled.clone();
    let runtime = rt.clone();
    let pending = tokio::spawn(async move {
        runtime
            .search_collections(request(Kind::Albums, SongSearchScope::All, 0, "slow"), copy)
            .await
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    cancelled.store(true, Ordering::Release);
    assert!(
        tokio::time::timeout(Duration::from_millis(200), pending)
            .await
            .unwrap()
            .unwrap()
            .is_err()
    );
    let runtime = rt.clone();
    let pending = tokio::spawn(async move {
        runtime
            .search_collections(
                request(Kind::Albums, SongSearchScope::All, 0, "slow"),
                flag(),
            )
            .await
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    patch_track(
        rt.app().db(),
        "local-1",
        &TrackPatch {
            album: Some("Other".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(pending.await.unwrap().is_err());
    rt.shutdown_async().await.unwrap();
}
