use super::*;
use twilight_core::{NcmShelf as S, NcmSongs as Songs};
#[derive(Default)]
pub(super) struct Upstream {
    albums: usize,
    week: usize,
    follows: Vec<(String, Value)>,
}
fn song(id: u64) -> Value {
    json!({"id":id,"name":format!("录音 #{id}"),"ar":[{"id":73,"name":"水岸"}],"al":{"id":71,"name":"落雨"},"dt":120000})
}
pub(super) fn respond(u: &mut Upstream, path: &str, body: &[u8]) -> Option<Value> {
    Some(match path {
        s if s.starts_with("/weapi/v6/playlist/detail") => {
            json!({"code":200,"playlist":{"id":111,"trackIds":[{"id":99},{"id":67}]}})
        }
        s if s.starts_with("/weapi/v3/song/detail") => {
            json!({"code":200,"songs":[song(99),song(67)]})
        }
        s if s.starts_with("/weapi/cloudsearch/get/web") => {
            json!({"code":200,"result":{"artistCount":1,"artists":[{"id":73,"name":"水岸"}]}})
        }
        s if s.starts_with("/weapi/album/sublist") => {
            u.albums += 1;
            let start = if u.albums % 2 == 1 { 0 } else { 100 };
            let end = if start == 0 { 100 } else { 103 };
            let albums:Vec<_>=(start..end).map(|i|json!({"id":i+71,"name":format!("收藏专辑 {}",i+1),"type":if i%2==0{"Single"}else{"EP"},"size":3})).collect();
            json!({"code":200,"data":albums,"hasMore":end==100,"count":103})
        }
        s if s.starts_with("/weapi/artist/sublist") => {
            json!({"code":200,"data":[{"id":73,"name":"水岸","musicSize":3,"albumSize":1}],"hasMore":false})
        }
        s if s.starts_with("/eapi/user/getfolloweds/12") => {
            u.follows.push((
                "fans".into(),
                decode_mutation(body, "/api/user/getfolloweds/12"),
            ));
            json!({"code":200,"followeds":[{"userId":41,"nickname":"听众","followed":false}]})
        }
        s if s.starts_with("/weapi/v1/play/record") => {
            u.week += 1;
            json!({"code":200,"weekData":[{"song":song(6),"playCount":9},{"song":song(8),"playCount":3}]})
        }
        s if s.starts_with("/weapi/v1/album/71") => {
            json!({"code":200,"songs":[song(700),song(808)]})
        }
        s if s.starts_with("/eapi/v1/artist/songs") => {
            u.follows.push((
                "songs".into(),
                decode_mutation(body, "/api/v1/artist/songs"),
            ));
            json!({"code":200,"songs":[song(22),song(37)],"more":false})
        }
        s if s.starts_with("/weapi/artist/albums/73") => {
            json!({"code":200,"hotAlbums":[{"id":71,"name":"落雨"}],"more":false})
        }
        s if s.starts_with("/eapi/artist/head/info/get") => {
            u.follows.push((
                "artist".into(),
                decode_mutation(body, "/api/artist/head/info/get"),
            ));
            json!({"code":200,"data":{"artist":{"id":73,"accountId":12}}})
        }
        s if s.starts_with("/eapi/artist/detail/dynamic") => {
            u.follows.push((
                "state".into(),
                decode_mutation(body, "/api/artist/detail/dynamic"),
            ));
            json!({"code":200,"data":{"followed":true}})
        }
        s if s.starts_with("/weapi/artist/introduction") => {
            json!({"code":200,"briefDesc":"水岸，器乐三重奏。"})
        }
        s if s.starts_with("/weapi/user/follow/41") => {
            u.follows.push(("followUser".into(), Value::Null));
            json!({"code":200})
        }
        s if s.starts_with("/weapi/artist/unsub") => {
            u.follows.push(("unfollowArtist".into(), Value::Null));
            json!({"code":200})
        }
        _ => return None,
    })
}
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sections_use_local_history_and_week_fallback_and_signed_artist_social_routes() {
    let tmp = tempfile::tempdir().unwrap();
    let (url, state, http) = mock().await;
    let rt = runtime(&tmp, url).await;
    let stop = Arc::new(AtomicBool::new(false));
    let guest = rt
        .provider_library(Some("ncm".into()), false, stop.clone())
        .await
        .unwrap();
    assert!(
        guest
            .ncm_read(&rt, S::Followers, &Value::Null, &stop)
            .await
            .is_err()
    );
    rt.plugin_manager()
        .invoke_provider(PLUGIN, "ncm", "checkQrLogin", &[json!("test")], None)
        .await
        .unwrap();
    let mut lib = rt
        .provider_library(Some("ncm".into()), false, stop.clone())
        .await
        .unwrap();
    let none = Value::Null;
    let albums = lib.ncm_read(&rt, S::Albums, &none, &stop).await.unwrap();
    assert_eq!(albums.as_array().unwrap().len(), 103);
    assert_eq!(albums[102]["id"], 173);
    assert_eq!(albums[102]["releaseType"], "Single");
    let p = lib
        .ncm_songs(&rt, &Songs::Album, &albums[0], &stop)
        .await
        .unwrap();
    assert_eq!(p.items[1]["ncmSongId"], 808);
    let artists = lib.ncm_read(&rt, S::Artists, &none, &stop).await.unwrap();
    let a = &artists[0];
    assert_eq!(a["id"], 73);
    let follows = lib.ncm_read(&rt, S::Follows, &none, &stop).await.unwrap();
    assert_eq!(follows[0]["artistId"], 73);
    assert_eq!(follows[0]["userType"], 2);
    let fans = lib.ncm_read(&rt, S::Followers, &none, &stop).await.unwrap();
    assert_eq!(fans[0]["id"], 41);
    assert_eq!(fans[0]["userType"], 0);
    let userlists = lib
        .ncm_read(&rt, S::UserPlaylists, &fans[0], &stop)
        .await
        .unwrap();
    assert!(userlists.is_array());
    let songs = lib.ncm_songs(&rt, &Songs::Artist, a, &stop).await.unwrap();
    assert_eq!(songs.items[1]["ncmSongId"], 37);
    assert_eq!(
        lib.ncm_read(&rt, S::ArtistAlbums, a, &stop).await.unwrap()[0]["id"],
        71
    );
    assert!(
        lib.ncm_read(&rt, S::ArtistPlaylists, a, &stop)
            .await
            .unwrap()
            .is_array()
    );
    assert_eq!(
        lib.ncm_read(&rt, S::ArtistIntro, a, &stop).await.unwrap(),
        "水岸，器乐三重奏。"
    );
    assert_eq!(
        lib.ncm_read(&rt, S::ArtistFollowed, a, &stop)
            .await
            .unwrap(),
        true
    );
    let raw = lib
        .ncm_songs(&rt, &Songs::Ranking, &none, &stop)
        .await
        .unwrap();
    assert_eq!(raw.items[0]["ncmSongId"], 6);
    let recent = lib
        .ncm_songs(&rt, &Songs::Recent("ncm".into()), &none, &stop)
        .await
        .unwrap();
    assert_eq!(recent.total, 0);
    let likes = lib
        .ncm_songs(&rt, &Songs::Liked(true), &none, &stop)
        .await
        .unwrap();
    assert_eq!(likes.items[1]["ncmSongId"], 67);
    let linked = json!({"linkedUserId":12,"name":"水岸"});
    assert_eq!(
        lib.ncm_read(&rt, S::ArtistLookup, &linked, &stop)
            .await
            .unwrap()["items"][0]["id"],
        73
    );
    assert!(
        lib.ncm_read(&rt, S::LinkedUserPlaylists, &linked, &stop)
            .await
            .unwrap()
            .is_array()
    );
    // A device-local stored listening projection wins over the provider week.
    rt.app().db().write(|tx|{for(id,source,plays,at) in [(11,"ncm",3,400),(13,"local",5,500),(15,"ncm",2,600)]{
        let track=json!({"id":format!("{source}-{id}"),"source":source,"ncmSongId":id,"title":format!("历史 {id}"),"artist":"水岸","duration":id,"codec":if id==11{"flac"}else{"mp3"},"sampleRate":if id==11{96000}else{48000},"bitDepth":24,"filePath":format!("D:/音乐/湖面/{id}.flac")});
        tx.execute("INSERT INTO listening_track_stats(stat_key,title,plays,last_played_at,track_snapshot_json,updated_at) VALUES(?1,?1,?2,?3,?4,?3)",rusqlite::params![format!("stat{id}"),plays,at,track.to_string()])?;
    }Ok(())}).unwrap();
    let ids = |page: &twilight_core::ProviderBrowseWindow| {
        page.items
            .iter()
            .map(|v| v["id"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        ids(&lib
            .ncm_songs(&rt, &Songs::Recent("ncm".into()), &none, &stop)
            .await
            .unwrap()),
        ["ncm-15", "ncm-11"]
    );
    assert_eq!(
        ids(&lib
            .ncm_songs(&rt, &Songs::Ranking, &none, &stop)
            .await
            .unwrap()),
        ["local-13", "ncm-11", "ncm-15"]
    );
    let filters = twilight_core::RecentViewOptions {
        text: "湖面".into(),
        lossless: true,
        sample_rate: "96000".into(),
        bit_depth: "24".into(),
        folder: "D:/音乐".into(),
        ..Default::default()
    };
    let matched = lib.ncm_recent(&rt, "all", &filters, &stop).await.unwrap();
    assert_eq!(ids(&matched), ["ncm-11"]);
    let order = twilight_core::RecentViewOptions {
        sort: "duration".into(),
        descending: true,
        ..Default::default()
    };
    assert_eq!(
        ids(&lib.ncm_recent(&rt, "all", &order, &stop).await.unwrap()),
        ["ncm-15", "local-13", "ncm-11"]
    );
    lib = lib
        .ncm_follow(
            &rt,
            false,
            &fans[0]["id"],
            true,
            "follow-listener-41",
            stop.clone(),
        )
        .await
        .unwrap();
    lib = lib
        .ncm_follow(
            &rt,
            true,
            &a["id"],
            false,
            "unfollow-artist-73",
            stop.clone(),
        )
        .await
        .unwrap();
    {
        let state = state.lock().unwrap();
        assert_eq!(state.sections.week, 1);
        assert_eq!(state.sections.albums, 2);
        let entries = &state.sections.follows;
        assert!(
            entries
                .iter()
                .any(|(m, v)| m == "fans" && v["limit"] == 100 && v["offset"] == 0)
        );
        for m in ["artist", "state"] {
            assert!(entries.iter().any(|(k, v)| k == m && v["id"] == "73"))
        }
        for m in ["followUser", "unfollowArtist"] {
            assert!(entries.iter().any(|(k, _)| k == m))
        }
    }
    http.abort();
    let _ = http.await;
    assert!(lib.ncm_read(&rt, S::Albums, &none, &stop).await.is_err());
    let before = state.lock().unwrap().sections.albums;
    assert!(
        lib.ncm_read(&rt, S::Albums, &none, &AtomicBool::new(true))
            .await
            .is_err()
    );
    assert_eq!(state.lock().unwrap().sections.albums, before);
    rt.plugin_manager()
        .invoke_provider(PLUGIN, "ncm", "logout", &[], None)
        .await
        .unwrap();
    assert!(lib.ncm_read(&rt, S::Artists, &none, &stop).await.is_err());
    rt.shutdown_async().await.unwrap();
}
