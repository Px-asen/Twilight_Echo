//! Exercise the actual bundled Portable Core adapters without ever contacting a platform.
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use twilight_plugins::{
    metadata_realm::{MetadataPort, PortableRealm},
    proxy::ProxyAwareHttpClient,
};
#[tokio::test]
async fn official_platform_reads_are_scoped_to_the_selected_service() -> Result<(), String> {
    let host: MetadataPort = Arc::new(|op, q| {
        Box::pin(async move {
            match op.as_str() {
                "sources" | "pendingIds" => Ok(json!([])),
                "paths" => Ok(json!({"revision":0})),
                "local" => Ok(json!({"items":[],"total":0})),
                "http" => {
                    let u = q["url"].as_str().unwrap();
                    assert_eq!(q["method"], "GET");
                    let (status, b) = if u
                        .starts_with("https://api.spotify.com/v1/playlists/mock/items?")
                    {
                        assert_eq!(q["headers"], json!({"Authorization":"Bearer demo-spotify"}));
                        (
                            200,
                            json!({"items":[{"track":{"name":"Shore","id":"7","artists":[{"name":"Ocean"}],"duration_ms":91000}}],"total":1}),
                        )
                    } else if u.starts_with(
                        "https://api.music.apple.com/v1/me/library/playlists/p.mock/tracks?",
                    ) {
                        assert_eq!(
                            q["headers"],
                            json!({"Authorization":"Bearer demo-developer","Music-User-Token":"demo-user"})
                        );
                        (
                            200,
                            json!({"data":[{"id":"7","attributes":{"name":"Shore","artistName":"Ocean","durationInMillis":91000}}]}),
                        )
                    } else if u.starts_with(
                        "https://openapi.tidal.com/v2/playlists/a-b/relationships/items?",
                    ) {
                        assert_eq!(q["headers"], json!({"Authorization":"Bearer demo-tidal"}));
                        (429, json!({}))
                    } else {
                        return Err(format!("unapproved HTTP path {u}"));
                    };
                    Ok(json!({"status":status,"body":b.to_string()}))
                }
                _ => Err(format!("unapproved adapter operation {op}")),
            }
        })
    });
    let p =
        PortableRealm::start_import(ProxyAwareHttpClient::new(Default::default()).unwrap(), host)
            .await
            .map_err(|e| e.to_string())?;
    p.act("boot", Value::Null).await.unwrap();
    for (link, want) in [
        ("https://music.163.com/#/playlist?id=12", "ncm"),
        ("https://y.qq.com/n/ryqq/playlist/123", "qq"),
        (
            "https://www.kugou.com/yy/special/single/123.html?specialid=123",
            "kugou",
        ),
        ("https://www.kuwo.cn/playlist_detail/123", "kuwo"),
        ("https://music.douyin.com/playlist/123", "qishui"),
        ("https://space.bilibili.com/1/favlist?fid=123", "bili"),
        ("https://music.youtube.com/playlist?list=PL123", "ytm"),
        ("https://open.spotify.com/playlist/mock", "spotify"),
        ("https://music.apple.com/cn/playlist/name/pl.abc", "apple"),
        ("https://tidal.com/browse/playlist/a-b", "tidal"),
        ("https://www.deezer.com/en/playlist/123", "deezer"),
    ] {
        assert_eq!(
            p.act("recognize", json!({"link":link})).await.unwrap(),
            want
        );
    }
    for (link, c, err) in [
        (
            "https://open.spotify.com/playlist/mock",
            json!({"accessToken":"demo-spotify"}),
            None,
        ),
        (
            "https://music.apple.com/cn/playlist/name/p.mock",
            json!({"developerToken":"demo-developer","userToken":"demo-user"}),
            None,
        ),
        (
            "https://tidal.com/browse/playlist/a-b",
            json!({"accessToken":"demo-tidal"}),
            Some("限流"),
        ),
        (
            "https://music.apple.com/cn/playlist/name/p.mock",
            json!({"developerToken":"demo-developer"}),
            Some("Music User Token"),
        ),
    ] {
        let first = p
            .act("link", json!({"link":link,"credentials":c}))
            .await
            .map_err(|e| e.to_string())?;
        let id = &first["preview"]["id"];
        let stage = tokio::time::timeout(Duration::from_secs(8), async {
            loop {
                let v = p.act("status", json!({"id":id})).await.unwrap();
                if v["preview"]["reading"] == false {
                    break v;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .map_err(|_| format!("timed out reading {link}"))?;
        assert!(
            !stage.to_string().contains("demo-"),
            "credentials exposed to staged UI"
        );
        if let Some(error) = err {
            assert_eq!(stage["preview"]["complete"], false);
            assert!(
                stage["preview"]["error"].as_str().unwrap().contains(error),
                "{stage}"
            );
        } else {
            assert_eq!(stage["preview"]["complete"], true, "{stage}");
            assert_eq!(stage["rows"][0]["original"]["title"], "Shore");
        }
    }
    p.shutdown().await;
    Ok(())
}
