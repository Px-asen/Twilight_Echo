//! Facade used by the bundled provider. The lower-level Rust NOS service retains its original calls.
use super::gateway::{
    NcmCryptoMode as Mode, NcmGatewayResponse as Response, PureRustNcmGateway as Gateway,
};
use crate::{PluginError, Result, proxy::SafeFetchOptions};
use serde_json::{Map, Value, json};
use url::Url;

fn required(q: &Map<String, Value>, key: &str) -> Result<String> {
    q.get(key)
        .and_then(|s| {
            s.as_str()
                .map(str::to_owned)
                .or_else(|| s.as_u64().map(|n| n.to_string()))
        })
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| PluginError::InvalidInput(format!("云盘参数缺少 {key}")))
}
fn checked(r: Response, step: &str) -> Result<Response> {
    if !(200..300).contains(&r.status) || r.body["code"].as_i64() != Some(200) {
        return Err(PluginError::Network(format!(
            "{step}失败（{}）",
            r.body["code"]
        )));
    }
    Ok(r)
}
pub(super) async fn prepare(g: &Gateway, q: &Map<String, Value>, cookie: &str) -> Result<Response> {
    let md5 = required(q, "md5")?;
    let filename = required(q, "filename")?;
    let size = required(q, "fileSize")?;
    let bitrate = required(q, "bitrate").unwrap_or_else(|_| "999000".into());
    let check = checked(
        g.dispatch_api(
            "/eapi/cloud/upload/check",
            &json!({"bitrate":bitrate,"ext":"","length":size,"md5":md5,"songId":"0","version":1}),
            cookie,
            Mode::Eapi,
        )
        .await?,
        "检查云盘文件",
    )?;
    let bucket = "jd-musicrep-privatecloud-audio-public";
    let (stem, ext) = filename.rsplit_once('.').unwrap_or((&filename, "mp3"));
    let clean: String = stem
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| if c == '.' { '_' } else { c })
        .collect();
    let token=checked(g.dispatch_api("/weapi/nos/token/alloc",&json!({"bucket":bucket,"ext":ext,"filename":clean,"local":false,"nos_product":3,"type":"audio","md5":md5}),cookie,Mode::Weapi).await?,"申请上传凭证")?;
    let out = &token.body["result"];
    let object = out["objectKey"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| PluginError::Network("网易云未返回上传对象".into()))?;
    let need = check.body["needUpload"]
        .as_bool()
        .ok_or_else(|| PluginError::Network("网易云未返回文件检查结果".into()))?;
    let upload = if need {
        let lb = if g.config().allow_loopback_http {
            format!("{}/lbs", g.config().nos_upload_domain.trim_end_matches('/'))
        } else {
            "https://wanproxy.127.net/lbs".into()
        };
        let mut lb =
            Url::parse(&lb).map_err(|_| PluginError::InvalidInput("无效上传服务".into()))?;
        lb.query_pairs_mut()
            .append_pair("version", "1.0")
            .append_pair("bucketname", bucket);
        let lbs = g
            .http_client()
            .get_safe(
                lb.as_str(),
                &[],
                SafeFetchOptions {
                    allow_loopback_http: g.config().allow_loopback_http,
                    max_bytes: 64 * 1024,
                    max_redirects: 0,
                },
            )
            .await?;
        let v: Value = serde_json::from_slice(&lbs.body)?;
        let server = v["upload"][0]
            .as_str()
            .and_then(|s| Url::parse(s).ok())
            .ok_or_else(|| PluginError::Network("无法获得云盘存储地址".into()))?;
        let mut url = server;
        url.path_segments_mut()
            .map_err(|_| PluginError::Network("无效云盘存储地址".into()))?
            .pop_if_empty()
            .push(bucket)
            .push(object);
        url.set_query(Some("offset=0&complete=true&version=1.0"));
        url.to_string()
    } else {
        String::new()
    };
    Ok(Response {
        status: 200,
        body: json!({"code":200,"data":{"needUpload":need,"songId":check.body["songId"],"resourceId":out["resourceId"],"uploadToken":out["token"],"objectKey":object,"uploadUrl":upload,"md5":md5,"filename":filename,"fileSize":size}}),
        cookie: check.cookie,
    })
}
pub(super) async fn complete(
    g: &Gateway,
    q: &Map<String, Value>,
    cookie: &str,
) -> Result<Response> {
    let mut data = Map::new();
    for k in ["md5", "filename", "resourceId"] {
        data.insert(k.into(), required(q, k)?.into());
    }
    data.insert("songid".into(), required(q, "songId")?.into());
    for (k, default) in [
        (
            "song",
            data["filename"]
                .as_str()
                .unwrap_or("")
                .rsplit_once('.')
                .map(|(s, _)| s)
                .unwrap_or("")
                .to_string(),
        ),
        ("artist", "未知艺术家".into()),
        ("album", "未知专辑".into()),
        ("bitrate", "999000".into()),
    ] {
        data.insert(k.into(), required(q, k).unwrap_or(default).into());
    }
    let imported = checked(
        g.dispatch_api(
            "/eapi/upload/cloud/info/v2",
            &data.into(),
            cookie,
            Mode::Eapi,
        )
        .await?,
        "导入云盘信息",
    )?;
    let song = imported
        .body
        .get("songId")
        .filter(|s| !s.is_null())
        .ok_or_else(|| PluginError::Network("云盘未返回导入曲目".into()))?;
    let published = checked(
        g.dispatch_api(
            "/eapi/cloud/pub/v2",
            &json!({"songid":song}),
            cookie,
            Mode::Eapi,
        )
        .await?,
        "发布到个人云盘",
    )?;
    Ok(Response {
        status: 200,
        body: json!({"code":200,"data":{"songId":song}}),
        cookie: published.cookie,
    })
}
