//! First-party current-track MV service. Uses the original Portable Core ranking and
//! fallback order, installed provider methods and normal bounded, credential-free media grants.
use crate::{
    PluginError, PluginManager, Result,
    metadata_realm::{MetadataPort, PortableRealm, Program},
    mv_media::{ProviderMovie, protect},
    proxy::{MediaRoute, ProxyAwareHttpClient},
};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};
use url::Url;

type Store = Arc<Mutex<VecDeque<(String, ProviderMovie)>>>;
fn handle(kind: &str) -> String {
    format!("twilight-media://{kind}/{}", uuid::Uuid::new_v4().simple())
}
fn issue(store: &Store, movie: Option<ProviderMovie>) -> Value {
    let Some(m) = movie else {
        return Value::Null;
    };
    let key = handle("video");
    let result = json!({"url":key,"audioUrl":m.audio.as_ref().map(|_|handle("audio")),"coverUrl":m.cover.as_ref().map(|_|handle("image")),"providerId":m.provider_id,"mvId":m.mv_id,"title":m.title,"durationSeconds":m.duration_seconds,"width":m.width,"height":m.height,"quality":m.quality});
    let mut store = store.lock().unwrap_or_else(|e| e.into_inner());
    while store.len() >= 256 {
        store.pop_front();
    }
    store.push_back((key, m));
    result
}
/// The portable built-in is confined to the public Bilibili JSON API, without account
/// access or redirects. It cannot use this port to request CDN bytes or local resources.
async fn bili_json(http: &ProxyAwareHttpClient, q: &Value) -> std::result::Result<Value, String> {
    let url = Url::parse(q["url"].as_str().ok_or("invalid MV lookup URL")?)
        .map_err(|_| "invalid MV lookup URL")?;
    if url.origin().ascii_serialization() != "https://api.bilibili.com"
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("invalid MV lookup origin".into());
    }
    let headers = q["headers"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(k, _)| {
            matches!(
                k.to_ascii_lowercase().as_str(),
                "accept" | "referer" | "user-agent" | "cookie"
            )
        })
        .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
        .collect::<Vec<_>>();
    let mut r = http
        .media_get(&url, &headers, &mut MediaRoute::Auto)
        .await
        .map_err(|_| "MV provider unavailable")?;
    let status = r.status().as_u16();
    if !(200..300).contains(&status) {
        return Ok(json!({"status":status}));
    }
    let mut bytes = Vec::new();
    while let Some(c) = r.chunk().await.map_err(|_| "MV lookup interrupted")? {
        if bytes.len() + c.len() > 2 << 20 {
            return Err("MV lookup exceeds size limit".into());
        }
        bytes.extend_from_slice(&c);
    }
    let data: Value = serde_json::from_slice(&bytes).map_err(|_| "invalid MV lookup response")?;
    Ok(json!({"status":status,"data":data}))
}

pub struct MovieLookup {
    realm: Arc<PortableRealm>,
    grants: Store,
    next: AtomicU64,
}
struct CancelOnDrop {
    realm: Arc<PortableRealm>,
    id: u32,
    armed: bool,
}
impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        if self.armed
            && let Ok(rt) = tokio::runtime::Handle::try_current()
        {
            let realm = self.realm.clone();
            let id = self.id;
            rt.spawn(async move {
                let _ = realm.act("cancel", json!({"request":id})).await;
            });
        }
    }
}
impl MovieLookup {
    pub async fn start(pm: Arc<PluginManager>, http: ProxyAwareHttpClient) -> Result<Self> {
        let grants: Store = Default::default();
        let owned = grants.clone();
        let transport = http.clone();
        let port: MetadataPort = Arc::new(move |op, q| {
            let (pm, store, http) = (pm.clone(), owned.clone(), transport.clone());
            Box::pin(async move {
                match op.as_str() {
                    "inventory" => Ok(Value::Array(
                        pm.list_providers_in_registration_order()
                            .await
                            .into_iter()
                            .map(|p| json!({"id":p.id,"methods":p.supported_methods}))
                            .collect(),
                    )),
                    "grant" => Ok(issue(&store, protect(&q, "bili", &http))),
                    "http" => bili_json(&http, &q).await,
                    "provider" => {
                        let id = q["providerId"].as_str().ok_or("missing provider")?;
                        let method = q["method"].as_str().ok_or("missing method")?;
                        let args = q["args"].as_array().ok_or("missing arguments")?;
                        let p = pm
                            .list_providers_in_registration_order()
                            .await
                            .into_iter()
                            .find(|p| p.id == id && p.supported_methods.iter().any(|m| m == method))
                            .ok_or("provider method unavailable")?;
                        match method {
                            "searchSongs" => pm
                                .search_movie_songs(&p.plugin_id, id, args)
                                .await
                                .map_err(|_| "MV search failed".into()),
                            "getTrackMv" => {
                                let track = args.first().ok_or("missing track")?;
                                let opts = args.get(1);
                                let quality =
                                    opts.and_then(|v| v["quality"].as_str()).unwrap_or("auto");
                                let force = opts.is_some_and(|v| v["force"] == true);
                                let movie = pm
                                    .resolve_provider_movie(&p.plugin_id, id, track, quality, force)
                                    .await
                                    .map_err(|_| "MV provider failed")?;
                                Ok(issue(&store, movie))
                            }
                            _ => Err("unsupported MV provider method".into()),
                        }
                    }
                    _ => Err("unknown movie port".into()),
                }
            })
        });
        let realm = Arc::new(PortableRealm::start_program(Program::Movie, http, port).await?);
        Ok(Self {
            realm,
            grants,
            next: AtomicU64::new(1),
        })
    }
    pub async fn resolve(
        &self,
        track: Value,
        quality: &str,
        source: &str,
        force: bool,
    ) -> Result<Option<ProviderMovie>> {
        let id = self.next.fetch_add(1, Ordering::Relaxed) as u32;
        let mut guard = CancelOnDrop {
            realm: self.realm.clone(),
            id,
            armed: true,
        };
        let answer=self.realm.act("resolve",json!({"request":id,"track":track,"options":{"quality":quality,"source":source,"force":force}})).await?;
        guard.armed = false;
        if answer.is_null() {
            return Ok(None);
        }
        let store = self.grants.lock().unwrap_or_else(|e| e.into_inner());
        store
            .iter()
            .find(|(key, _)| answer["url"] == key.as_str())
            .map(|(_, m)| Some(m.clone()))
            .ok_or_else(|| PluginError::Security("MV result has no current video grant".into()))
    }
    pub async fn shutdown(&self) {
        self.realm.shutdown().await;
        self.grants
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }
}
