//! Explicit localhost KuGouMusicApi configuration. This capability belongs only to
//! the reviewed fixed provider and reads its saved origin before every request.
use crate::runtime::polyfills::SandboxHostShared;
use crate::{PluginError, Result, package::PluginSettingsRepository};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use rquickjs::{Ctx, Function, promise::Promised};
use serde_json::{Value, json};
use std::{collections::BTreeMap, time::Duration};
use tokio::sync::oneshot;
use url::Url;
const PLUGIN: &str = "com.twilightecho.provider.kugou";
pub(super) fn target(saved: &str, requested: &str) -> Result<Url> {
    let base = Url::parse(saved)
        .map_err(|_| PluginError::Security("KuGou local service is not configured".into()))?;
    let url = Url::parse(requested)
        .map_err(|_| PluginError::InvalidInput("invalid KuGou local request".into()))?;
    let local = |u: &Url| {
        matches!(u.scheme(), "http" | "https")
            && matches!(u.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
            && u.username().is_empty()
            && u.password().is_none()
            && u.fragment().is_none()
    };
    if !local(&base) || !local(&url) || url.origin() != base.origin() {
        return Err(PluginError::Security(
            "KuGou request does not match the saved local service".into(),
        ));
    }
    if !matches!(
        url.path(),
        "/register/dev"
            | "/login/qr/key"
            | "/login/qr/create"
            | "/login/qr/check"
            | "/user/detail"
            | "/user/playlist"
            | "/playlist/track/all"
            | "/top/playlist"
            | "/everyday/recommend"
            | "/personal/fm"
            | "/rank/audio"
            | "/song/url"
            | "/search/lyric"
            | "/lyric"
    ) {
        return Err(PluginError::Security(
            "unapproved KuGou local service route".into(),
        ));
    }
    Ok(url)
}
pub(in crate::runtime) async fn fetch(
    settings: &PluginSettingsRepository,
    requested: &str,
    method: &str,
    headers_json: &str,
    body: Option<String>,
    abort: oneshot::Receiver<()>,
) -> Result<String> {
    let saved = settings.get(PLUGIN, "apiConfig")?.unwrap_or(Value::Null);
    let url = target(saved["externalBaseUrl"].as_str().unwrap_or(""), requested)?;
    let method = match method {
        "GET" => reqwest::Method::GET,
        "POST" => reqwest::Method::POST,
        _ => {
            return Err(PluginError::Security(
                "unapproved KuGou local method".into(),
            ));
        }
    };
    if requested.len() > 65536
        || body.as_ref().is_some_and(|s| s.len() > 65536)
        || headers_json.len() > 16384
    {
        return Err(PluginError::InvalidInput(
            "KuGou local request too large".into(),
        ));
    }
    let headers: BTreeMap<String, String> = serde_json::from_str(headers_json)?;
    if headers.keys().any(|key| {
        !matches!(
            key.to_ascii_lowercase().as_str(),
            "accept" | "authorization" | "content-type"
        )
    }) {
        return Err(PluginError::Security(
            "unapproved KuGou local request header".into(),
        ));
    }
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(12))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| PluginError::Network(e.to_string()))?;
    let mut request = client.request(method, url);
    for (key, value) in headers {
        request = request.header(key, value)
    }
    if let Some(body) = body {
        request = request.body(body)
    }
    let work = async move {
        let response = request
            .send()
            .await
            .map_err(|e| PluginError::Network(e.without_url().to_string()))?;
        if response.status().is_redirection() {
            return Err(PluginError::Security(
                "KuGou local service redirect is not allowed".into(),
            ));
        }
        let status = response.status().as_u16();
        let headers = response
            .headers()
            .iter()
            .filter_map(|(k, v)| {
                v.to_str()
                    .ok()
                    .map(|v| (k.as_str().to_string(), v.to_string()))
            })
            .collect::<Vec<_>>();
        let bytes = crate::proxy::read_response_bounded(response, 32 * 1024 * 1024).await?;
        Ok(json!({"status":status,"headers":headers,"bodyB64":STANDARD.encode(bytes)}).to_string())
    };
    tokio::select! {result=work=>result,_=abort=>Err(PluginError::Aborted("KuGou request cancelled".into()))}
}
pub(in crate::runtime) fn install(
    c: &Ctx<'_>,
    shared: SandboxHostShared,
    settings: PluginSettingsRepository,
) -> Result<()> {
    c.globals().set("__twilight_kugou_external_fetch",Function::new(c.clone(),move |id:u64,url:String,method:String,headers:String,body:Option<String>| {
        let shared=shared.clone();let settings=settings.clone();
        Promised(async move {
            let (tx,rx)=oneshot::channel();shared.fetch_aborts.lock().await.insert(id,tx);
            let result=fetch(&settings,&url,&method,&headers,body,rx).await;
            shared.fetch_aborts.lock().await.remove(&id);
            result.unwrap_or_else(|e|json!({"__twilightError":true,"message":crate::error::redact_sensitive_text(&e.to_string())}).to_string())
        })
    }).map_err(|e|PluginError::Runtime(e.to_string()))?).map_err(|e|PluginError::Runtime(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    #[test]
    fn saved_origin_and_route_are_required() {
        assert!(
            target(
                "http://localhost:3300",
                "http://localhost:3300/song/url?hash=test"
            )
            .is_ok()
        );
        assert!(target("http://[::1]:3300", "http://[::1]:3300/login/qr/key").is_ok());
        for url in [
            "http://localhost:3301/song/url",
            "http://127.0.0.1:3300/song/url",
            "https://example.com/song/url",
            "http://localhost:3300/execute",
            "http://user@localhost:3300/song/url",
        ] {
            assert!(target("http://localhost:3300", url).is_err(), "{url}");
        }
        assert!(target("https://example.com", "https://example.com/song/url").is_err());
        assert!(target("", "http://localhost:3300/song/url").is_err());
    }
    async fn server(
        status: &str,
        body: &str,
        delay: bool,
    ) -> (String, tokio::task::JoinHandle<()>, oneshot::Receiver<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let response = format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nLocation: http://example.com/\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let (ready, rx) = oneshot::channel();
        let job = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut buf = [0; 4096];
            let _ = stream.read(&mut buf).await;
            let _ = ready.send(());
            if delay {
                tokio::time::sleep(Duration::from_secs(2)).await
            }
            let _ = stream.write_all(response.as_bytes()).await;
        });
        (base, job, rx)
    }
    #[tokio::test]
    async fn local_response_errors_cancellation_and_redirects_remain_observable() {
        let tmp = tempfile::tempdir().unwrap();
        let settings = PluginSettingsRepository::new(tmp.path());
        for (status, body) in [
            ("200 OK", "{\"status\":1}"),
            ("503 Service Unavailable", "{\"error_code\":503}"),
        ] {
            let (base, job, _) = server(status, body, false).await;
            settings
                .set(PLUGIN, "apiConfig", json!({"externalBaseUrl":base}), false)
                .unwrap();
            let (_tx, rx) = oneshot::channel();
            let response = fetch(
                &settings,
                &format!("{base}/top/playlist"),
                "GET",
                "{}",
                None,
                rx,
            )
            .await
            .unwrap();
            let value: Value = serde_json::from_str(&response).unwrap();
            assert_eq!(value["status"], status[..3].parse::<u16>().unwrap());
            assert_eq!(
                STANDARD.decode(value["bodyB64"].as_str().unwrap()).unwrap(),
                body.as_bytes()
            );
            job.await.unwrap();
        }
        let (base, job, _) = server("302 Found", "", false).await;
        settings
            .set(PLUGIN, "apiConfig", json!({"externalBaseUrl":base}), false)
            .unwrap();
        let (_tx, rx) = oneshot::channel();
        assert!(
            fetch(
                &settings,
                &format!("{base}/song/url"),
                "GET",
                "{}",
                None,
                rx
            )
            .await
            .unwrap_err()
            .to_string()
            .contains("redirect")
        );
        job.await.unwrap();
        let (base, job, started) = server("200 OK", "{}", true).await;
        settings
            .set(PLUGIN, "apiConfig", json!({"externalBaseUrl":base}), false)
            .unwrap();
        let (tx, rx) = oneshot::channel();
        let s = settings.clone();
        let request = tokio::spawn(async move {
            fetch(&s, &format!("{base}/song/url"), "GET", "{}", None, rx).await
        });
        started.await.unwrap();
        tx.send(()).unwrap();
        assert!(matches!(
            request.await.unwrap(),
            Err(PluginError::Aborted(_))
        ));
        job.abort();
    }
}
