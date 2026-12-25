//! Offline service responses for the unchanged pinned KuGou provider, including signed
//! account/catalog requests, pagination, quality fallback and compressed KRC lyrics.
use crate::{PluginError, Result, proxy::SafeHttpResponse};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use md5::{Digest, Md5};
use serde_json::{Value, json};
use std::{collections::BTreeMap, io::Write};
use url::Url;

/// Artist and album endpoints nest the track under `base` and `audio_info`.
fn entity_track() -> Value {
    json!({"base":{"audio_name":"月光练习曲","author_name":"回声实验室","album_id":"9","album_audio_id":"3"},"audio_info":{"hash":"KUGOU0003","duration":1000},"authors":[{"base":{"author_id":"41","author_name":"回声实验室"}}]})
}

pub(crate) fn api(url: &Url, body: Option<&[u8]>) -> Result<SafeHttpResponse> {
    let mut query: BTreeMap<String, String> = url
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    let signature = query.remove("signature").unwrap_or_default();
    let web = url.host_str() == Some("login-user.kugou.com");
    let salt = if web {
        "NVPh5oo715z5DIWAeQlhMDsWXXQV4hwt"
    } else {
        "LnT6xpN3khm36zse0QzvmgTZ3waWdRSA"
    };
    let values = query
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<String>();
    let payload = if web {
        ""
    } else {
        std::str::from_utf8(body.unwrap_or_default()).unwrap_or("")
    };
    let expected = format!(
        "{:x}",
        Md5::digest(format!("{salt}{values}{payload}{salt}"))
    );
    if signature != expected {
        return Err(PluginError::InvalidInput(
            "invalid KuGou request signature".into(),
        ));
    }
    let get = |key: &str| query.get(key).map(String::as_str).unwrap_or("");
    let track = |index: usize| json!({"hash":format!("KUGOU{:04}",if index == 54 { 3 } else {index}),"filename":format!("回声实验室 - 月光练习曲 {index}"),"songname":format!("月光练习曲 {index}"),"singername":"回声实验室","duration":1,"album_id":"9","album_audio_id":index});
    let data = match url.path() {
        "/v2/qrcode" => json!({"status":1,"data":{"qrcode":"native-kg-login"}}),
        "/v2/get_userinfo_qrcode" => {
            json!({"status":1,"data":{"status":4,"token":"offline-kugou-token","userid":"713"}})
        }
        "/v3/get_my_info" => {
            if get("token") != "offline-kugou-token" || get("userid") != "713" {
                return Err(PluginError::InvalidInput(
                    "missing KuGou credentials".into(),
                ));
            }
            let input: Value = serde_json::from_slice(body.unwrap_or_default())?;
            if input["p"].as_str().is_none_or(|p| p.len() != 256) {
                return Err(PluginError::InvalidInput(
                    "missing KuGou RSA account payload".into(),
                ));
            }
            json!({"status":1,"data":{"userid":713,"nickname":"原生酷狗听众"}})
        }
        "/v7/get_all_list" => {
            json!({"status":1,"data":{"list":[{"global_collection_id":"84","name":"我喜欢的音乐","song_count":55,"is_owner":1}]}})
        }
        "/pubsongs/v2/get_other_list_file_nofilt" => {
            let start = get("begin_idx").parse::<usize>().unwrap_or(0);
            let count = get("pagesize").parse::<usize>().unwrap_or(50);
            json!({"status":1,"data":{"info":(start..(start+count).min(55)).map(track).collect::<Vec<_>>(),"total":55}})
        }
        "/v2/special_recommend" => {
            let input: Value = serde_json::from_slice(body.unwrap_or_default())?;
            let count = if input["special_recommend"]["categoryid"] == 11292 { 8 } else { 1 };
            let lists = (0..count).map(|i| json!({"global_collection_id":(84+i).to_string(),"name":format!("Hi-Res 原生测试集 {}",i+1),"song_count":55})).collect::<Vec<_>>();
            json!({"status":1,"data":{"special_list":lists,"total":count,"has_next":0}})
        }
        "/everyday_song_recommend" | "/v2/personal_recommend" | "/openapi/kmr/v2/rank/audio" => {
            json!({"status":1,"data":{"song_list":[track(1),track(3),track(1)]}})
        }
        "/openapi/kmr/v2/audio_group/author" => {
            if get("author_id") != "41" || get("sort") != "1" {
                return Err(PluginError::InvalidInput("unexpected KuGou artist request".into()));
            }
            json!({"status":1,"data":{"total":1,"songs":[entity_track()]}})
        }
        "/v1/album_audio/lite" => json!({"status":1,"data":{"total":1,"songs":[entity_track()]}}),
        "/kmr/v1/author/albums" => {
            let input: Value = serde_json::from_slice(body.unwrap_or_default())?;
            let size = input["pagesize"].as_u64().unwrap_or(30);
            let start = (input["page"].as_u64().unwrap_or(1) - 1) * size;
            json!({"status":1,"total":51,"data":(start..(start+size).min(51)).map(|i| json!({"album_id":(9+i).to_string(),"album_name":format!("原生测试集 {i}"),"author_name":"回声实验室","publish_date":"2026-01-02"})).collect::<Vec<_>>()})
        }
        "/kmr/v3/author" => json!({"status":1,"data":{"author_id":"41","intro":"回声实验室简介"}}),
        "/v5/url" => {
            if get("token") != "offline-kugou-token" {
                return Err(PluginError::InvalidInput(
                    "unauthenticated KuGou playback".into(),
                ));
            }
            let key = format!(
                "{:x}",
                Md5::digest(format!(
                    "{}185672dd44712f60bb1736df5a377e82{}{}{}",
                    get("hash"),
                    get("appid"),
                    get("mid"),
                    get("userid")
                ))
            );
            if get("key") != key {
                return Err(PluginError::InvalidInput(
                    "incorrect KuGou playback key".into(),
                ));
            }
            if get("quality") == "flac" {
                json!({"status":1,"url":[]})
            } else {
                json!({"status":1,"url":["https://fixture.kugou.com/fixture.wav"]})
            }
        }
        "/v1/search" => {
            json!({"status":1,"candidates":[{"id":"lyric-1","accesskey":"offline-lyrics"}]})
        }
        "/download" => {
            let text = "[0,1000]<0,500,0>月光<500,500,0>练习曲\n[1000,1000]<0,1000,0>原生歌词";
            let mut compressor =
                flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
            compressor.write_all(text.as_bytes())?;
            let compressed = compressor.finish()?;
            let key = [
                64, 71, 97, 119, 94, 50, 116, 71, 81, 54, 49, 45, 206, 210, 110, 105,
            ];
            let mut krc = b"krc1".to_vec();
            krc.extend(
                compressed
                    .iter()
                    .enumerate()
                    .map(|(i, b)| b ^ key[i % key.len()]),
            );
            json!({"status":1,"contenttype":0,"content":STANDARD.encode(krc)})
        }
        _ => {
            return Err(PluginError::NotFound(format!(
                "missing KuGou fixture: {}",
                url.path()
            )));
        }
    };
    Ok(SafeHttpResponse {
        url: url.to_string(),
        status: 200,
        headers: vec![("content-type".into(), "application/json".into())],
        etag: None,
        body: serde_json::to_vec(&data)?,
    })
}
