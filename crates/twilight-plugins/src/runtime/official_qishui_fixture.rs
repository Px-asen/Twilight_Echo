use std::sync::Mutex;

#[cfg_attr(not(feature = "provider-fixtures"), allow(dead_code))]
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum PhoneStage {
    #[default]
    Idle,
    Waiting,
    Scanned,
    Refused,
    Expired,
    Approved,
}

#[derive(Default)]
pub(crate) struct Phone(Mutex<(u32, PhoneStage)>);

impl Phone {
    #[cfg(feature = "provider-fixtures")]
    pub(crate) fn advance(&self, action: &str) -> crate::Result<()> {
        let mut state = self.0.lock().unwrap();
        state.1 = match (state.1, action) {
            (PhoneStage::Waiting, "scan") => PhoneStage::Scanned,
            (PhoneStage::Waiting | PhoneStage::Scanned, "reject") => PhoneStage::Refused,
            (PhoneStage::Waiting | PhoneStage::Scanned, "expire") => PhoneStage::Expired,
            (PhoneStage::Scanned, "approve") => PhoneStage::Approved,
            _ => {
                return Err(crate::PluginError::InvalidInput(
                    "Invalid isolated phone transition".into(),
                ));
            }
        };
        Ok(())
    }
    fn issue(&self) -> serde_json::Value {
        let mut state = self.0.lock().unwrap();
        state.0 += 1;
        state.1 = PhoneStage::Waiting;
        serde_json::json!({"message":"success","data":{"token":format!("offline-qr-{}",state.0),
            "qrcode":format!("urn:twilight:offline:qishui:{}",state.0),"expire_time":160,"error_code":0}})
    }
    fn poll(&self, token: &str) -> serde_json::Value {
        use serde_json::json;
        let state = self.0.lock().unwrap();
        let stage = if token == format!("offline-qr-{}", state.0) {
            state.1
        } else {
            PhoneStage::Expired
        };
        let d = match stage {
            PhoneStage::Waiting => json!({"status":"0"}),
            PhoneStage::Scanned => json!({"status":"1"}),
            PhoneStage::Refused => json!({"error_code":10001,"description":"手机端未同意"}),
            PhoneStage::Approved => json!({"status":"3","sessionid":"qishui-local-only"}),
            _ => json!({"status":"expired"}),
        };
        json!({"message":"success","data":d})
    }
}

pub(crate) fn api(
    phone: &Phone,
    method: &reqwest::Method,
    url: &url::Url,
    headers: &[(String, String)],
    body: Option<&[u8]>,
) -> crate::Result<crate::proxy::SafeHttpResponse> {
    eprintln!("Qishui offline HTTP: {} {}", method, url.path());
    use crate::PluginError;
    use serde_json::{Value, json};
    let denied = |reason: &str| PluginError::Security(reason.into());
    if url.scheme() != "https"
        || url.port_or_known_default() != Some(443)
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(denied("invalid fixture authority"));
    }
    let q = |key: &str| {
        url.query_pairs()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.to_string())
            .unwrap_or_default()
    };
    let data: Value = body
        .and_then(|b| serde_json::from_slice(b).ok())
        .unwrap_or(Value::Null);
    let authenticated = headers.iter().any(|(k, v)| {
        k.eq_ignore_ascii_case("cookie")
            && v.split(';').map(str::trim).any(|c| {
                matches!(
                    c,
                    "sessionid=qishui-local-only"
                )
            })
    });
    let total = 67usize;
    let song = |n: usize| json!({"id":format!("874{:05}",n+1),"name":format!("月光练习曲 {:02}",n+1),"artists":[{"id":"51","name":"回声实验室"}],"album":{"name":"灯塔现场"},"duration_ms":18000});
    let list = |id: &str, name: &str| json!({"id":id,"name":name,"count_tracks":total,"owner":{"nickname":"离线听众"},"type":1});
    let (mime,bytes)=match (url.host_str(),url.path(),method.as_str()){
       (Some("api.qishui.com"),"/passport/web/get_qrcode/","GET")=>("application/json",serde_json::to_vec(&phone.issue())?),
       (Some("api.qishui.com"),"/passport/web/check_qrconnect/","POST")=>{
           let token=url::form_urlencoded::parse(body.unwrap_or_default()).find(|(k,_)|k=="token").map(|(_,v)|v.into_owned()).unwrap_or_default();
           ("application/json",serde_json::to_vec(&phone.poll(&token))?)
       }
       (Some("api.qishui.com"),"/luna/search/track","GET")|(Some("api.qishui.com"),"/luna/search/playlist","GET")=>{
           if q("q")=="离线故障"{return Err(PluginError::Network("搜索服务暂时不可用（隔离夹具）".into()))}
           let start=q("cursor").parse::<usize>().unwrap_or(0);let count=q("count").parse::<usize>().unwrap_or(30).min(12);
           let lists=url.path().ends_with("playlist");let n=if lists{2}else{total};
           let end=start.saturating_add(count).min(n);let items:Vec<Value>=(start..end).map(|i|if lists{list(&format!("44{}",i+1),&format!("月光歌单 {}",i+1))}else{song(i)}).collect();
           let val=if lists{json!({"total":n,"playlists":items,"result_groups":[{"has_more":end<n,"next_cursor":end}]})}else{json!({"total":n,"tracks":items,"result_groups":[{"has_more":end<n,"next_cursor":end}]})};
           ("application/json",serde_json::to_vec(&val)?)
       }
       (Some("api.qishui.com"),"/luna/pc/me","GET") if authenticated=>("application/json",serde_json::to_vec(&json!({"my_info":{"id":"461","nickname":"离线听众"}}))?),
       (Some("api.qishui.com"),"/luna/pc/me/playlist","GET") if authenticated=>("application/json",serde_json::to_vec(&json!({"playlists":[list("441","我喜欢的音乐"),list("442","月光歌单")]}))?),
       (Some("api.qishui.com"),"/luna/playlist/detail","POST")=>{
           let start=data["cursor"].as_str().and_then(|c|c.parse::<usize>().ok()).unwrap_or(0);
           if !matches!(data["playlist_id"].as_str(),Some("441"|"442")){return Err(denied("unknown fixture playlist"))}
           let end=start.saturating_add(17).min(total);
           ("application/json",serde_json::to_vec(&json!({"media_resources":(start..end).map(song).collect::<Vec<_>>(),"has_more":end<total,"next_cursor":end.to_string()}))?)
       }
       (Some("api.qishui.com"),"/luna/discover/mix","POST")=>("application/json",serde_json::to_vec(&json!({"inner_block":[{"resources":[{"playlist":list("442","月光歌单")}]}]}))?),
       (Some("beta-luna.douyin.com"),"/luna/h5/seo_track","GET")=>("application/json",serde_json::to_vec(&json!({"lyric":{"content":"[00:00.00]夜色轻轻落下\n[00:02.00]风从海面来"}}))?),
       (Some("api.qishui.com"),"/luna/pc/track_v2","POST") if authenticated=>{
           let id=data["track_id"].as_str().or_else(||data["track_ids"].get(0).and_then(Value::as_str)).unwrap_or("");
           if !id.starts_with("874"){return Err(denied("unknown fixture track"))}
           let url=MEDIA_URL;
           let p=if id=="87400003"{json!({"encrypt":true})}else{json!({"audio_url":url})};
           ("application/json",serde_json::to_vec(&json!({"track_player":p}))?)
       }
       (Some("music.douyin.com"),"/qishui/share/track","GET") if q("track_id")=="87400003"=>("text/html",b"<script>_ROUTER_DATA = {\"loaderData\":{\"track_page\":{\"audioWithLyricsOption\":{\"track_id\":\"87400003\",\"encrypt\":true}}}};</script>".to_vec()),
       _=>return Err(denied(&format!("No offline Qishui fixture for {} {}",method,url.path()))),
    };
    Ok(crate::proxy::SafeHttpResponse {
        url: url.to_string(),
        status: 200,
        headers: vec![("content-type".into(), mime.into())],
        etag: None,
        body: bytes,
    })
}

// This origin is never contacted: only an exact URL match in the explicitly
// offline client serves bytes. Ordinary media policy still checks the URL first.
pub(crate) const MEDIA_URL: &str = "https://api.qishui.com/fixture-licensed/audio.wav";
pub(crate) fn media(
    url: &url::Url,
    headers: &[(String, String)],
) -> crate::Result<reqwest::Response> {
    use reqwest::ResponseBuilderExt as _;
    if url.as_str() != MEDIA_URL
        || headers
            .iter()
            .any(|(k, _)| matches!(k.to_ascii_lowercase().as_str(), "cookie" | "authorization"))
    {
        return Err(crate::PluginError::Security(
            "Unscoped offline audio request".into(),
        ));
    }
    static WAVE: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    let wave = WAVE.get_or_init(|| {
        let n = 48_000u32 * 18;
        let bytes = n * 2;
        let mut w = Vec::with_capacity(44 + bytes as usize);
        w.extend(b"RIFF");
        w.extend((bytes + 36).to_le_bytes());
        w.extend(b"WAVEfmt ");
        w.extend(16u32.to_le_bytes());
        w.extend(1u16.to_le_bytes());
        w.extend(1u16.to_le_bytes());
        w.extend(48000u32.to_le_bytes());
        w.extend(96000u32.to_le_bytes());
        w.extend(2u16.to_le_bytes());
        w.extend(16u16.to_le_bytes());
        w.extend(b"data");
        w.extend(bytes.to_le_bytes());
        for i in 0..n {
            w.extend(
                (((i as f64 * 440. * std::f64::consts::TAU / 48000.).sin() * 7500.).round() as i16)
                    .to_le_bytes(),
            );
        }
        w
    });
    let (a, b) = headers
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case("range"))
        .and_then(|(_, v)| v.strip_prefix("bytes="))
        .and_then(|v| v.split_once('-'))
        .ok_or_else(|| crate::PluginError::InvalidInput("expected a bounded media range".into()))?;
    let start = a.parse::<usize>().unwrap_or(usize::MAX);
    let end = b.parse::<usize>().unwrap_or(usize::MAX).min(wave.len() - 1);
    let resp = http::Response::builder()
        .url(url.clone())
        .header("content-type", "audio/wav")
        .header("accept-ranges", "bytes");
    let r = if start > end {
        resp.status(416)
            .header("content-range", format!("bytes */{}", wave.len()))
            .body(reqwest::Body::from(Vec::new()))
    } else {
        resp.status(206)
            .header(
                "content-range",
                format!("bytes {start}-{end}/{}", wave.len()),
            )
            .header("content-length", (end - start + 1).to_string())
            .body(reqwest::Body::from(wave[start..=end].to_vec()))
    };
    r.map(Into::into)
        .map_err(|e| crate::PluginError::InvalidInput(e.to_string()))
}
