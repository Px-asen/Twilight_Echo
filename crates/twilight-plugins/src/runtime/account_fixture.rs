//! Responses for the account acceptance build only. No sockets, real accounts or credential imports.
#[path="bili_collection_fixture.rs"]mod bili_collection;
#[path="provider_lyrics_fixture.rs"] mod lyrics;
use super::official_transport::Provider;
use crate::{Result, proxy::SafeHttpResponse};
use serde_json::{Value, json};
use std::sync::Mutex;
use url::Url;
#[path = "account_qq_fixture.rs"]
mod qq_fixture;
#[derive(Default)]
pub(crate) struct Accounts {
    current: Mutex<Option<(String, u8)>>,
    bili_folders:bili_collection::Folders,
    pub(crate) qq: qq_fixture::Service,
}
impl Accounts {
    pub(crate) fn reply(
        &self,
        source: Option<Provider>,
        url: &Url,
        headers: &[(String, String)],
        body: Option<&[u8]>,
    ) -> Result<Option<SafeHttpResponse>> {
        let Some(p) = source.filter(|p| p.api(url)) else {
            return Ok(None);
        };
        if let Some(v)=lyrics::read(p,url,body) {
            return Ok(Some(SafeHttpResponse{url:url.to_string(),status:200,headers:vec![("content-type".into(),"application/json".into())],etag:None,body:serde_json::to_vec(&v)?}));
        }
        if p==Provider::QqMusic {
            let op:Option<Value>=body.and_then(|b|serde_json::from_slice(b).ok());
            let method=op.as_ref().and_then(|v|v["req_0"]["method"].as_str()).unwrap_or_default();
            self.qq.record(format!("HTTP {} {}",url.path(),method));
        }
        if p==Provider::Bilibili && let Some(reply)=self.bili_folders.reply(url,headers,body)? {return Ok(Some(reply));}
        let mut hs = vec![("content-type".into(), "application/json".into())];
        let has_fixture_cookie = headers.iter().any(|(k, v)| {
            k.eq_ignore_ascii_case("cookie")
                && v.split(';').any(|v| v.trim() == "SESSDATA=offline-bili-qr")
        });
        let data = match (p, url.host_str(), url.path()) {
            (Provider::YoutubeMusic, Some("music.youtube.com"), "/youtubei/v1/browse") => {
                let request: Value = serde_json::from_slice(body.unwrap_or_default())?;
                // This is the faux private server, using only its deliberately synthetic account.
                // Let the original package construct authorization; never persist or print headers.
                let authenticated = headers.iter().any(|(k, v)| {
                    k.eq_ignore_ascii_case("cookie")
                        && v.split(';')
                            .any(|s| s.trim() == "SAPISID=private-library-demo-only")
                });
                if request["browseId"] == "FEmusic_home" {
                    // The private library fixture has no home recommendations.
                    let items = if authenticated { vec![] } else {
                        let track = json!({"musicTwoRowItemRenderer":{
                            "title":{"runs":[{"text":"夜航"}]},"subtitle":{"runs":[{"text":"东岸录音组"}]},
                            "navigationEndpoint":{"watchEndpoint":{"videoId":"offline1234"}}
                        }});
                        let playlist = json!({"musicTwoRowItemRenderer":{
                            "title":{"runs":[{"text":"午后歌单"}]},
                            "navigationEndpoint":{"browseEndpoint":{"browseId":"VLPL-demo"}}
                        }});
                        let row = json!({"musicResponsiveListItemRenderer":{
                            "flexColumns":[{"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[{"text":"潮汐序曲","navigationEndpoint":{"watchEndpoint":{"videoId":"offline5678"}}}]}}}]
                        }});
                        vec![json!({"musicCarouselShelfRenderer":{"contents":[track,playlist,track,row]}})]
                    };
                    let page = json!({"contents":{"singleColumnBrowseResultsRenderer":{"tabs":[{"tabRenderer":{"content":{"sectionListRenderer":{"contents":items}}}}]}}});
                    return Ok(Some(SafeHttpResponse { url: url.to_string(), status: 200,
                        headers: hs, etag: None, body: serde_json::to_vec(&page)? }));
                }
                if request["browseId"] != "FEmusic_liked_playlists" {
                    return Ok(None);
                }
                if !authenticated {
                    return Ok(Some(SafeHttpResponse {
                        url: url.to_string(),
                        status: 403,
                        headers: hs,
                        etag: None,
                        body:
                            br#"{"error":{"code":403,"message":"Offline session not authorized"}}"#
                                .to_vec(),
                    }));
                }
                let entry = |id: &str, title: &str| json!({"musicTwoRowItemRenderer":{"title":{"runs":[{"text":title,"navigationEndpoint":{"browseEndpoint":{"browseId":format!("VL{id}")}}}]},"subtitle":{"runs":[{"text":"私人歌单"}]}}});
                let items = json!([{"musicTwoRowItemRenderer":{}},entry("LM","喜欢的音乐"),entry("PL-local-17","窗畔收听札记")]);
                json!({"contents":{"singleColumnBrowseResultsRenderer":{"tabs":[{"tabRenderer":{"content":{"sectionListRenderer":{"contents":[{"gridRenderer":{"items":items}}]}}}}]}}})
            }

            (
                Provider::Bilibili,
                Some("passport.bilibili.com"),
                "/x/passport-login/web/qrcode/generate",
            ) => {
                let key = uuid::Uuid::new_v4().to_string();
                *self.current.lock().unwrap() = Some((key.clone(), 0));
                // Offline QR content cannot authorize a real device.
                json!({"code":0,"data":{"qrcode_key":key,"url":format!("https://example.invalid/offline/{key}")}})
            }
            (
                Provider::Bilibili,
                Some("passport.bilibili.com"),
                "/x/passport-login/web/qrcode/poll",
            ) => {
                let k = url
                    .query_pairs()
                    .find(|(k, _)| k == "qrcode_key")
                    .map(|(_, v)| v.into_owned())
                    .unwrap_or_default();
                let mut guard = self.current.lock().unwrap();
                let code = if let Some((key, count)) = &mut *guard
                    && k == *key
                {
                    *count = count.saturating_add(1);
                    match *count {
                        1 => 86101,
                        2 => 86090,
                        3 => 0,
                        _ => 86038,
                    }
                } else {
                    86038
                };
                if code == 0 {
                    hs.push((
                        "set-cookie".into(),
                        "SESSDATA=offline-bili-qr; Path=/; HttpOnly; Secure".into(),
                    ));
                }
                json!({"code":0,"data":{"code":code}})
            }
            (Provider::Bilibili, Some("api.bilibili.com"), "/x/web-interface/nav")
                if has_fixture_cookie =>
            {
                json!({"code":0,"data":{"isLogin":true,"mid":41028,"uname":"北岸的听众","face":""}})
            }
            (Provider::Bilibili, Some("api.bilibili.com"), "/x/space/myinfo")
                if has_fixture_cookie =>
            {
                json!({"code":0,"data":{"mid":41028,"sign":"记录海岸边的声音"}})
            }
            (Provider::Bilibili, Some("api.bilibili.com"), "/x/frontend/finger/spi") => {
                json!({"code":0,"data":{"b_3":"offline-bili-device"}})
            }
            (Provider::QqMusic, Some("api.tencentmusic.com"), "/tme/trpc/proxy") => {
                json!({"data":{"q16":"offline-device-only","q36":"offline-device-only-36"}})
            }
            // Real dashboard hydration runs when the signed-in app starts. Match the
            // source GET catalogue shape so absent fixtures do not trip its RPC breaker.
            (Provider::QqMusic,Some("c.y.qq.com"),"/splcloud/fcgi-bin/fcg_get_diss_by_tag.fcg")=>json!({"code":0,"data":{"list":[],"sum":0}}),
            (Provider::QqMusic,Some("u.y.qq.com"),"/cgi-bin/musicu.fcg") if body.is_none_or(|b|b.is_empty())=>{
                let request:Value=url.query_pairs().find(|(k,_)|k=="data").and_then(|(_,v)|serde_json::from_str(&v).ok()).unwrap_or_default();
                if request["recomPlaylist"]["method"]!="get_hot_recommend"||request["playlist"]["method"]!="get_playlist_by_category"{return Ok(None)}
                json!({"code":0,"recomPlaylist":{"code":0,"data":{"v_hot":[]}},"playlist":{"code":0,"data":{"v_playlist":[]}}})
            }
            (Provider::QqMusic, Some("u.y.qq.com"), "/cgi-bin/musicu.fcg") => {
                let v: Value = serde_json::from_slice(body.unwrap_or_default())?;
                let op = &v["req_0"];
                let Some(dat) = self.qq.api(&v, op) else {
                    return Ok(None);
                };
                json!({"code":0,"req_0":{"code":0,"data":dat}})
            }
            _ => return Ok(None),
        };
        Ok(Some(SafeHttpResponse {
            url: url.to_string(),
            status: 200,
            headers: hs,
            etag: None,
            body: serde_json::to_vec(&data)?,
        }))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn refreshed_qr_does_not_authorize_the_replaced_request() {
        let f = Accounts::default();
        let generate =
            Url::parse("https://passport.bilibili.com/x/passport-login/web/qrcode/generate")
                .unwrap();
        assert!(
            f.reply(Some(Provider::QqMusic), &generate, &[], None)
                .unwrap()
                .is_none()
        );
        let issue = || {
            let r = f
                .reply(Some(Provider::Bilibili), &generate, &[], None)
                .unwrap()
                .unwrap();
            serde_json::from_slice::<Value>(&r.body).unwrap()["data"]["qrcode_key"]
                .as_str()
                .unwrap()
                .to_owned()
        };
        let first = issue();
        let second = issue();
        assert_ne!(first, second);
        for (k, expected) in [
            (&first, 86038),
            (&second, 86101),
            (&second, 86090),
            (&second, 0),
            (&second, 86038),
        ] {
            let u = Url::parse(&format!(
                "https://passport.bilibili.com/x/passport-login/web/qrcode/poll?qrcode_key={k}"
            ))
            .unwrap();
            let r = f
                .reply(Some(Provider::Bilibili), &u, &[], None)
                .unwrap()
                .unwrap();
            assert_eq!(
                serde_json::from_slice::<Value>(&r.body).unwrap()["data"]["code"],
                expected
            );
            assert_eq!(
                r.headers.iter().any(|(k, _)| k == "set-cookie"),
                expected == 0
            );
        }
    }
}
