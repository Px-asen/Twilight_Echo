//! Offline collection service for Bilibili 0.1.18. The normal 701 search and QR fixtures are separate.
use crate::{Result, proxy::SafeHttpResponse};
use serde_json::json;
use std::sync::Mutex;
use url::Url;
pub(crate) const BV: &str = "BV1Qx411c7A1";
pub(crate) const BLUE: &str = "BV1Rx411c7A2";
const AID: u64 = 49011;
#[derive(Default)]
pub(crate) struct Folders {
    stored: Mutex<Option<bool>>,
}
impl Folders {
    pub(crate) fn reply(
        &self,
        u: &Url,
        headers: &[(String, String)],
        body: Option<&[u8]>,
    ) -> Result<Option<SafeHttpResponse>> {
        if u.host_str() != Some("api.bilibili.com") {
            return Ok(None);
        }
        // This distinct demo session owns this server. Never inspect an arbitrary real credential.
        if !headers.iter().any(|(k, v)| {
            k.eq_ignore_ascii_case("cookie")
                && v.split(';').any(|s| s.trim() == "bili_jct=favorite-qa")
        }) {
            return Ok(None);
        }
        let q = |k: &str| {
            u.query_pairs()
                .find(|(n, _)| n == k)
                .map(|(_, v)| v.into_owned())
                .unwrap_or_default()
        };
        let mut guard = self.stored.lock().unwrap();
        let stored = *guard.get_or_insert(true);
        let main = json!({"id":AID,"type":2,"attr":0,"title":"海岬声景","bvid":BV,"page":2,"first_cid":8401,"duration":36,"upper":{"name":"东岸录音组","mid":871}});
        let extra = json!({"id":49012,"type":2,"attr":0,"title":"钟楼底噪","bvid":BLUE,"page":1,"first_cid":8501,"duration":18,"upper":{"name":"东岸录音组","mid":871}});
        let v = match u.path() {
            "/x/v3/fav/folder/created/list-all" => {
                json!({"code":0,"data":{"list":[{"id":41001,"title":"默认收藏夹","attr":0,"media_count":if stored{4}else{3},"fav_state":if q("rid")==AID.to_string()&&stored {1}else{0}},{"id":41002,"title":"另一个空夹","attr":2,"media_count":0,"fav_state":0}]}})
            }
            "/x/v3/fav/resource/list" => {
                let mut all = vec![];
                if q("media_id") == "41001" {
                    if stored {
                        all.push(main);
                    }
                    all.extend([json!({"id":48101,"type":12,"attr":0,"title":"非视频资源"}),json!({"id":48102,"type":2,"attr":9,"bvid":"BV1dead00000","title":"失效资源"}),extra]);
                }
                let n = q("ps").parse::<usize>().unwrap_or(20).max(1);
                let page = q("pn").parse::<usize>().unwrap_or(1);
                let start = page.saturating_sub(1) * n;
                let more = start + n < all.len();
                let members = all.into_iter().skip(start).take(n).collect::<Vec<_>>();
                json!({"code":0,"data":{"info":{"id":41001,"title":"默认收藏夹"},"medias":members,"has_more":more}})
            }
            "/x/web-interface/view" if q("bvid") == BV || q("bvid") == BLUE => {
                if q("bvid") == BV {
                    json!({"code":0,"data":{"aid":AID,"bvid":BV,"cid":8401,"title":"海岬声景","pages":[{"cid":8401,"part":"潮汐序曲","page":1,"duration":18},{"cid":8402,"part":"夜航返场","page":2,"duration":18}]}})
                } else {
                    json!({"code":0,"data":{"aid":49012,"bvid":BLUE,"cid":8501,"title":"钟楼底噪","pages":[{"cid":8501,"part":"钟楼","page":1,"duration":18}]}})
                }
            }
            "/x/v3/fav/resource/deal" => {
                let form: std::collections::HashMap<_, _> =
                    url::form_urlencoded::parse(body.unwrap_or_default())
                        .into_owned()
                        .collect();
                if form.get("rid").is_some_and(|s| s == &AID.to_string())
                    && form.get("csrf").is_some_and(|s| s == "favorite-qa")
                {
                    if form.get("add_media_ids").is_some_and(|s| s == "41001") {
                        *guard = Some(true);
                        json!({"code":0,"data":{}})
                    } else if form.get("del_media_ids").is_some_and(|s| s == "41001") {
                        *guard = Some(false);
                        json!({"code":0,"data":{}})
                    } else {
                        json!({"code":400,"message":"unrecognized fixture folder"})
                    }
                } else {
                    json!({"code":403,"message":"synthetic session or member missing"})
                }
            }
            "/x/player/wbi/playurl" => {
                let cid = q("cid");
                if !["8401", "8402", "8501"].contains(&cid.as_str()) {
                    return Ok(None);
                };
                json!({"code":0,"data":{"dash":{"audio":[{"id":30280,"bandwidth":128000,"mimeType":"audio/mp4","codecs":"mp4a.40.2","baseUrl":format!("https://test-audio.bilivideo.com/collection/{cid}.wav")}]}}})
            }
            _ => return Ok(None),
        };
        Ok(Some(SafeHttpResponse {
            url: u.to_string(),
            status: 200,
            headers: vec![("content-type".into(), "application/json".into())],
            etag: None,
            body: serde_json::to_vec(&v)?,
        }))
    }
}
