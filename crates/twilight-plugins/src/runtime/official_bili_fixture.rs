//! No network. These source-shaped responses exercise the signed plugin itself: URI construction,
//! WBI signature, search pagination, per-video detail, DASH selection and a real WAV byte stream.
use super::official_transport::Provider;
use crate::{PluginError, Result, proxy::SafeHttpResponse};
use serde_json::json;
use url::Url;
pub(crate) fn api(
    s: &str,
    scoped: Option<Provider>,
    request_body: Option<&[u8]>,
) -> Result<SafeHttpResponse> {
    let url = Url::parse(s).map_err(|_| PluginError::InvalidInput("fixture URL".into()))?;
    if !scoped.is_some_and(|p| p.api(&url)) {
        return Err(PluginError::Security("no fixture for this host".into()));
    }
    if scoped == Some(Provider::Kugou) && !matches!(url.host_str(), Some("songsearch.kugou.com" | "msearchcdn.kugou.com")) {
        return super::official_kugou::fixture::api(&url, request_body);
    }
    if scoped == Some(Provider::YoutubeMusic) && matches!(url.path(), "/iframe_api" | "/s/player/native-test/player_ias.vflset/en_US/base.js") {
        let script=if url.path()=="/iframe_api" {
            "var player='/s/player/native-test/';"
        } else {
            r#"var H={reverse:function(a){a.reverse()}};D=function(a){a=a.split("");H.reverse(a);return a.join("")};a.set("signature",D(s));N=function(a){return a.split("").reverse().join("")};b=a.get("n");b=N(b);var settings={signatureTimestamp:20400};"#
        };
        return Ok(SafeHttpResponse{url:s.to_owned(),status:200,headers:vec![("content-type".into(),"application/javascript".into())],etag:None,body:script.as_bytes().to_vec()});
    }
    static OAUTH_POLLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let body = match url.path() {
        "/o/oauth2/device/code" if scoped == Some(Provider::YoutubeMusic) => {
            let request:serde_json::Value=serde_json::from_slice(request_body.unwrap_or_default())?;
            if request["client_id"] != "fixture-desktop" {return Err(PluginError::InvalidInput("Unexpected fixture OAuth client".into()))}
            OAUTH_POLLS.store(0,std::sync::atomic::Ordering::SeqCst);
            json!({"device_code":"fixture-device-yt","user_code":"MUSIC-4271","expires_in":300,"interval":1,"verification_url":"https://example.invalid/pair"})
        }
        "/o/oauth2/token" if scoped == Some(Provider::YoutubeMusic) => {
            let request:serde_json::Value=serde_json::from_slice(request_body.unwrap_or_default())?;
            if request["client_id"]!="fixture-desktop" || request["client_secret"]!="fixture-client-value" || request["code"]!="fixture-device-yt" {
                json!({"error":"access_denied"})
            } else if OAUTH_POLLS.fetch_add(1,std::sync::atomic::Ordering::SeqCst)==0 {
                json!({"error":"authorization_pending"})
            } else {
                json!({"access_token":"sample-only","refresh_token":"sample-renewal","expires_in":1200,"scope":"openid profile","token_type":"Bearer"})
            }
        }
        "/oauth2/v3/userinfo" if scoped == Some(Provider::YoutubeMusic) => json!({"sub":"fixture-account-42","name":"南窗听众"}),
        "/cgi-bin/musicu.fcg" if scoped == Some(Provider::QqMusic) => {
            let input: serde_json::Value =
                serde_json::from_slice(request_body.unwrap_or_default())?;
            let req = &input["req_0"];
            if req["module"] != "music.vkey.GetVkey"
                || req["method"] != "UrlGetVkey"
                || req["param"]["songmid"][0] != "TESTQQMID"
            {
                return Err(PluginError::InvalidInput(
                    "unexpected native QQ vkey request".into(),
                ));
            }
            let hires = req["param"]["filename"][0].as_str().is_some_and(|s| s.starts_with("RS01"));
            let path = if hires { "unavailable.flac" } else { "fixture.wav" };
            json!({"code":0,"req_0":{"code":0,"data":{"sip":["http://dl.stream.qqmusic.qq.com/"],"midurlinfo":[{"songmid":"TESTQQMID","purl":path}]}}})
        }
        "/soso/fcgi-bin/client_search_cp" if scoped == Some(Provider::QqMusic) => {
            if url.query_pairs().any(|(k, v)| k == "w" && v == "离线故障") {
                return Err(PluginError::Network("固定测试：搜索请求失败".into()));
            }

            json!({"code":0,"data":{"song":{"totalnum":1,"list":[{"songmid":"TESTQQMID","songid":701,"songname":"月光练习曲","interval":1,"singer":[{"mid":"test","name":"回声实验室"}],"albummid":"test","albumname":"原生测试集"}]}}})
        }
        "/song_search_v2" | "/api/v3/search/singer" | "/api/v3/search/special"
            if scoped == Some(Provider::Kugou) =>
        {
            if url
                .query_pairs()
                .any(|(k, v)| k == "keyword" && v == "离线故障")
            {
                json!({"error_code":13,"error_msg":"固定测试：搜索请求失败"})
            } else {
                match url.path() {
                    "/song_search_v2" => {
                        json!({"status":1,"data":{"total":1,"lists":[{"FileHash":"ABCD012345","SongName":"<em>月光</em>练习曲","SingerName":"回声实验室","AlbumName":"原生测试集","Duration":1}]}})
                    }
                    "/api/v3/search/singer" => {
                        json!({"data":{"total":1,"info":[{"singerid":"41","singername":"回声实验室"}]}})
                    }
                    _ => {
                        json!({"data":{"total":1,"info":[{"specialid":"84","specialname":"原生测试集"}]}})
                    }
                }
            }
        }
        "/" if scoped == Some(Provider::YoutubeMusic) => json!({}),
        "/youtubei/v1/search" if scoped == Some(Provider::YoutubeMusic) => {
            let payload: serde_json::Value =
                serde_json::from_slice(request_body.unwrap_or_default())?;
            if payload["query"] == "离线故障" {
                return Err(PluginError::Network("固定测试：搜索请求失败".into()));
            }
            let col =
                |runs| json!({"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":runs}}});
            let item = json!({"musicResponsiveListItemRenderer":{"flexColumns":[col(json!([{"text":"月光练习曲"}])),col(json!([{"text":"回声实验室"},{"text":" • "},{"text":"0:01"}]))],"overlay":{"musicItemThumbnailOverlayRenderer":{"content":{"musicPlayButtonRenderer":{"playNavigationEndpoint":{"watchEndpoint":{"videoId":"offline1234"}}}}}}}});
            json!({"contents":{"tabbedSearchResultsRenderer":{"tabs":[{"tabRenderer":{"content":{"sectionListRenderer":{"contents":[{"musicShelfRenderer":{"title":{"runs":[{"text":"歌曲"}]},"contents":[item]}}]}}}}]}}})
        }
        "/youtubei/v1/player" if scoped == Some(Provider::YoutubeMusic) => {
            let payload: serde_json::Value =
                serde_json::from_slice(request_body.unwrap_or_default())?;
            let format = if payload["videoId"] == "protectedid" {
                let cipher=url::form_urlencoded::Serializer::new(String::new()).append_pair("s","erutangis").append_pair("url","https://fixture.googlevideo.com/fixture.wav?protected=1&n=elbattorht").finish();
                json!({"signatureCipher":cipher,"itag":141,"mimeType":"audio/mp4"})
            } else if payload["videoId"] == "invalidcipher" {
                json!({"signatureCipher":"opaque","itag":141,"mimeType":"audio/mp4"})
            } else {
                json!({"url":"https://fixture.googlevideo.com/fixture.wav","itag":140,"mimeType":"audio/mp4"})
            };
            json!({"streamingData":{"adaptiveFormats":[format]}})
        }
        "/x/space/myinfo" => json!({"code":0,"data":{"mid":7,"sign":"仅用于本机验收"}}),
        "/x/web-interface/nav" => {
            json!({"code":0,"data":{"isLogin":true,"mid":7,"uname":"离线听众","wbi_img":{"img_url":"https://i0.hdslb.com/bfs/wbi/0123456789abcdef0123456789abcdef.png","sub_url":"https://i0.hdslb.com/bfs/wbi/fedcba9876543210fedcba9876543210.png"}}})
        }
        "/x/web-interface/wbi/search/type" => {
            if !url
                .query_pairs()
                .any(|(k, v)| k == "w_rid" && v.len() == 32)
            {
                return Err(PluginError::InvalidInput(
                    "missing WBI search signature".into(),
                ));
            }
            let key = url
                .query_pairs()
                .find(|(k, _)| k == "keyword")
                .map(|(_, v)| v.into_owned())
                .unwrap_or_default();
            if key == "离线故障" {
                json!({"code":-400,"message":"固定测试：搜索请求失败"})
            } else if key == "月光" {
                json!({"code":0,"data":{"pageInfo":{"total":1},"result":[{"bvid":"BV1xx411c7XZ","title":"<em>月光</em>练习曲","author":"回声实验室","duration":"0:01","pic":"//i0.hdslb.com/fixture-cover.png"}]}})
            } else {
                json!({"code":0,"data":{"pageInfo":{"total":0},"result":[]}})
            }
        }
        "/x/v3/fav/folder/created/list-all" => json!({"code":0,"data":{"list":[]}}),
        "/x/web-interface/view" => {
            json!({"code":0,"data":{"aid":17001,"bvid":"BV1xx411c7XZ","cid":701,"title":"月光练习曲","pages":[{"cid":701,"page":1,"part":"第一乐章","duration":1}]}})
        }
        "/x/player/wbi/playurl" => {
            json!({"code":0,"data":{"dash":{"audio":[{"id":30280,"bandwidth":128000,"mimeType":"audio/mp4","codecs":"mp4a.40.2","baseUrl":"https://test-audio.bilivideo.com/fixture.wav"}]}}})
        }
        "/x/passport-login/web/cookie/info" => json!({"code":0,"data":{"refresh":false}}),
        _ => {
            return Err(PluginError::NotFound(format!(
                "missing offline provider response: {}",
                url.path()
            )));
        }
    };
    Ok(SafeHttpResponse {
        url: s.to_owned(),
        status: 200,
        headers: vec![("content-type".into(), "application/json".into())],
        etag: None,
        body: serde_json::to_vec(&body)?,
    })
}
pub(crate) fn media(url: &Url, headers: &[(String, String)]) -> Result<reqwest::Response> {
    // The original authenticated QQ profile returns this public avatar, not a credential.
    // This one local image keeps both hidden account renderers offline.
    if url.as_str()=="https://q.qlogo.cn/headimg_dl?dst_uin=41029&spec=140"{
        use reqwest::ResponseBuilderExt as _;
        let r=http::Response::builder().status(200).url(url.clone()).header("content-type","image/png").header("cache-control","no-store")
            .body(reqwest::Body::from(include_bytes!("../../tests/fixtures/qqmusic-0.3.2/avatar-offline.png").as_slice())).map_err(|_|PluginError::Runtime("fixture avatar".into()))?;
        return Ok(r.into())
    }
    let qq_shelf=match url.as_str(){
        "https://dl.stream.qqmusic.qq.com/private/QQBEACONA.wav"=>Some(330.),
        "https://dl.stream.qqmusic.qq.com/private/QQBEACONB.wav"=>Some(494.),
        "https://dl.stream.qqmusic.qq.com/private/QQTIDE.wav"=>Some(392.),
        _=>None,
    };
    let qq = qq_shelf.is_some() || url.as_str() == "https://dl.stream.qqmusic.qq.com/fixture.wav";
    let unavailable = url.as_str() == "https://dl.stream.qqmusic.qq.com/unavailable.flac";
    if (qq || unavailable) && headers.iter().any(|(k, v)| k == "Range" && v == "bytes=0-0") {
        if headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("cookie")) {
            return Err(PluginError::Security("unexpected cookie on QQ probe".into()));
        }
        return Ok(http::Response::builder()
            .status(if unavailable { 404 } else { 206 })
            .header("content-type", "audio/flac")
            .body(reqwest::Body::from("probe bytes must stay native"))
            .unwrap().into());
    }
    let folder_hz=if url.host_str()==Some("test-audio.bilivideo.com") {match url.path(){"/collection/8401.wav"=>Some(392.),"/collection/8402.wav"=>Some(784.),"/collection/8501.wav"=>Some(523.),_=>None}}else{None};
    let youtube = url.host_str()==Some("fixture.googlevideo.com") && url.path()=="/fixture.wav";
    if youtube && url.query_pairs().any(|(k,v)|k=="protected" && v=="1") {
        let get=|key:&str|url.query_pairs().find(|(k,_)|k==key).map(|(_,v)|v.into_owned());
        if get("sig").as_deref()!=Some("signature") || get("n").as_deref()!=Some("throttable") {
            return Err(PluginError::Security("YouTube fixture requires transformed signature and n".into()));
        }
    }
    let kugou = url.as_str() == "https://fixture.kugou.com/fixture.wav";
    if folder_hz.is_none() && !youtube && !qq && !kugou && url.as_str() != "https://test-audio.bilivideo.com/fixture.wav" {
        return Err(PluginError::NotFound("unknown fixture media".into()));
    }
    let header = |name: &str| {
        headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    };
    let (origin,ok_cookie)=if folder_hz.is_some(){("https://www.bilibili.com/",header("Cookie").is_some_and(|v|v.split(';').any(|s|s.trim()=="bili_jct=favorite-qa")))}else if qq {
        (
            "https://y.qq.com/",
            header("Cookie").is_some_and(|s|s.split(';').any(|k|k.trim()==if qq_shelf.is_some(){"qqmusic_key=offline-qq-completed"}else{"qqmusic_key=offline-only"})),
        )
    } else if kugou {
        ("https://www.kugou.com/", header("Cookie").is_none())
    } else if youtube {
        ("https://music.youtube.com/", header("Cookie").is_none())
    } else {
        (
            "https://www.bilibili.com/",
            header("Cookie") == Some("fixture=offline; buvid3=offline"),
        )
    };
    if header("Referer") != Some(origin) || !ok_cookie {
        return Err(PluginError::Security("unexpected provider headers".into()));
    }
    let mut wave = b"RIFF".to_vec();
    let samples = if folder_hz.is_some(){88200u32*18}else{88200u32};
    wave.extend((36 + samples).to_le_bytes());
    wave.extend(b"WAVEfmt ");
    wave.extend(16u32.to_le_bytes());
    wave.extend(1u16.to_le_bytes());
    wave.extend(1u16.to_le_bytes());
    wave.extend(44100u32.to_le_bytes());
    wave.extend(88200u32.to_le_bytes());
    wave.extend(2u16.to_le_bytes());
    wave.extend(16u16.to_le_bytes());
    wave.extend(b"data");
    wave.extend(samples.to_le_bytes());
    // A distinct, generated note per fixed provider proves that a selected search row
    // reaches the native decoder, rather than merely returning a header or silent PCM.
    let hz = if let Some(hz)=folder_hz{hz}else if let Some(hz)=qq_shelf{hz}else if qq { 440.0 } else if kugou { 550.0 } else if youtube { 660.0 } else { 330.0 };
    for i in 0..samples/2 {
        let sample=(4800.0*f64::sin(f64::from(i)*std::f64::consts::TAU*hz/44100.0)).round() as i16;
        wave.extend(sample.to_le_bytes());
    }
    let (a, b) = header("Range")
        .and_then(|s| s.strip_prefix("bytes="))
        .and_then(|s| s.split_once('-'))
        .ok_or_else(|| PluginError::InvalidInput("expected fixed range".into()))?;
    let start = a.parse::<usize>().unwrap_or(usize::MAX);
    let end = b.parse::<usize>().unwrap_or(usize::MAX).min(wave.len() - 1);
    if start > end {
        return Err(PluginError::InvalidInput("invalid fixture range".into()));
    }
    Ok(http::Response::builder()
        .status(206)
        .header("content-type", "audio/wav")
        .header("etag", "\"offline-wave\"")
        .header(
            "content-range",
            format!("bytes {start}-{end}/{}", wave.len()),
        )
        .body(reqwest::Body::from(wave[start..=end].to_vec()))
        .unwrap()
        .into())
}

/// Inflate the pinned executable entry and manifest into an isolated acceptance profile.
/// The .tep is the immutable upstream artifact, not editable host JavaScript.
/// Synthetic device paired with the fixture account; no live QQ session.
pub fn qq_test_device() -> serde_json::Value {
    let mut dev = json!({});
    for k in [
        "display",
        "product",
        "device",
        "board",
        "model",
        "fingerprint",
        "procVersion",
        "imei",
        "brand",
        "openUdid",
        "osRelease",
        "bootId",
        "androidId",
        "imsiMd5",
        "qimei",
        "qimei36",
        "sessionUid",
        "sessionSid",
        "sessionVkey",
        "incremental",
        "release",
        "manufacturer",
        "hardware",
        "bootloader",
        "baseBand",
        "macAddress",
        "wifiBssid",
        "wifiSsid",
        "guid",
        "ipAddress",
        "osType",
        "sdk",
    ] {
        dev[k] = json!("offline");
    }
    dev["sdk"] = json!(31);
    dev["qimeiSavedAt"] = json!(0);
    dev
}

/// Inflate the pinned executable entry and manifest into an isolated acceptance profile.
/// The .tep is the immutable upstream artifact, not editable host JavaScript.
pub fn install_pinned(package: &str, destination: &std::path::Path) -> Result<()> {
    use std::io::Read as _;
    let raw: &[u8] = match package {
        "bilibili-0.1.18" => include_bytes!("../../tests/fixtures/bilibili-0.1.18/provider.tep"),
        "bilibili-0.2.1" => include_bytes!("../../tests/fixtures/bilibili-0.2.1/provider.tep"),
        "qqmusic-0.3.2" => include_bytes!("../../tests/fixtures/qqmusic-0.3.2/provider.tep"),
        "qqmusic-0.4.7" => include_bytes!("../../tests/fixtures/qqmusic-0.4.7/provider.tep"),
        "qqmusic-0.4.8" => include_bytes!("../../tests/fixtures/qqmusic-0.4.8/provider.tep"),
        "qqmusic-0.4.11" => include_bytes!("../../tests/fixtures/qqmusic-0.4.11/provider.tep"),
        "kugou-0.3.0" => include_bytes!("../../tests/fixtures/kugou-0.3.0/provider.tep"),
        "kugou-0.4.2" => include_bytes!("../../tests/fixtures/kugou-0.4.2/provider.tep"),
        "kugou-0.4.3" => include_bytes!("../../tests/fixtures/kugou-0.4.3/provider.tep"),
        "ytmusic-1.0.5" => include_bytes!("../../tests/fixtures/ytmusic-1.0.5/provider.tep"),
        "ytmusic-1.1.1" => include_bytes!("../../tests/fixtures/ytmusic-1.1.1/provider.tep"),
        "ytmusic-1.1.2" => include_bytes!("../../tests/fixtures/ytmusic-1.1.2/provider.tep"),
        _ => return Err(PluginError::InvalidInput("unknown archive fixture".into())),
    };
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(raw))
        .map_err(|e| PluginError::InvalidInput(e.to_string()))?;
    std::fs::create_dir_all(destination)?;
    for name in ["index.mjs", "plugin.json"] {
        let mut buf = Vec::new();
        archive
            .by_name(name)
            .map_err(|e| PluginError::InvalidInput(e.to_string()))?
            .read_to_end(&mut buf)?;
        std::fs::write(destination.join(name), buf)?
    }
    Ok(())
}
