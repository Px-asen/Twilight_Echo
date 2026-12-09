//! Narrow network capabilities for two unmodified, pinned desktop plugins. A plugin
//! cannot authorize an origin via its own settings. Only a native account action can.
use crate::{PluginError, Result, TwilightPluginManifest};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use url::Url;
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub(crate) enum Server {
    Jellyfin,
    Navidrome,
}
impl Server {
    pub(crate) fn pair(plugin: &str, source: &str) -> Option<Self> {
        match (plugin, source) {
            ("com.twilightecho.provider.jellyfin", "jellyfin") => Some(Self::Jellyfin),
            ("com.twilightecho.provider.navidrome", "navidrome") => Some(Self::Navidrome),
            _ => None,
        }
    }
    fn spec(self) -> (&'static str, &'static str, &'static str, &'static str) {
        match self {
            Self::Jellyfin => (
                "com.twilightecho.provider.jellyfin",
                "jellyfin",
                "0.1.1",
                "d8b01a1110ee5dc3c4370186bce00ba9bb32958eb7d02c71658d52439bbd6453",
            ),
            Self::Navidrome => (
                "com.twilightecho.provider.navidrome",
                "navidrome",
                "1.0.0",
                "b29258f8ca81b4e2f2e0a5460a7e598a28ca01f32b7b30a06138d19e1fc43b9b",
            ),
        }
    }
    pub(crate) fn verified(m: &TwilightPluginManifest, dir: &Path) -> Result<Option<Self>> {
        for s in [Self::Jellyfin, Self::Navidrome] {
            let (id, _, v, d) = s.spec();
            if super::official_transport::pinned_entry_permissions(
                m,
                dir,
                id,
                v,
                d,
                &[
                    crate::TwilightPluginPermission::Network,
                    crate::TwilightPluginPermission::Settings,
                ],
            )?
            .is_some()
            {
                return Ok(Some(s));
            }
        }
        Ok(None)
    }
    fn base(self, raw: &str) -> Result<Url> {
        let mut u = Url::parse(raw.trim()).map_err(|_| denied())?;
        if !matches!(u.scheme(), "http" | "https")
            || u.host_str().is_none()
            || !u.username().is_empty()
            || u.password().is_some()
            || u.query().is_some()
            || u.fragment().is_some()
        {
            return Err(denied());
        }
        let mut s = u.path().trim_end_matches('/').to_string();
        if self == Self::Navidrome {
            s = s.strip_suffix("/rest").unwrap_or(&s).into();
        }
        s.push('/');
        u.set_path(&s);
        Ok(u)
    }
}
fn denied() -> PluginError {
    PluginError::Security("请在音源账号中连接服务器；请求未获本次服务器授权".into())
}
#[derive(Clone)]
pub(crate) struct Authorities {
    root: PathBuf,
    state: Arc<Mutex<BTreeMap<Server, Slot>>>,
}
#[derive(Default)]
struct Slot {
    covers: BTreeMap<String, (String, Url)>,
    cover_ids: BTreeMap<String, String>,
    cover_order: std::collections::VecDeque<String>,
    tickets: std::collections::VecDeque<(String, Url)>,
    loaded: bool,
    generation: u64,
    active: Option<Url>,
    pending: Option<Url>,
}
#[derive(Clone)]
pub(crate) struct Binding {
    pub(crate) kind: Server,
    pub(crate) auth: Authorities,
}
#[derive(Clone)]
pub(crate) struct MediaPermit {
    binding: Binding,
    generation: u64,
}
#[derive(Clone, Copy)]
pub(crate) enum Purpose {
    Api,
    Audio,
    Cover,
}
pub(crate) struct Attempt {
    b: Binding,
    g: u64,
}
impl Authorities {
    pub(crate) fn new(root: PathBuf) -> Self {
        Self {
            root,
            state: Default::default(),
        }
    }
    pub(crate) fn bind(&self, kind: Server) -> Binding {
        Binding {
            kind,
            auth: self.clone(),
        }
    }
}
impl Binding {
    fn path(&self) -> PathBuf {
        self.auth.root.join(format!("{}.json", self.kind.spec().1))
    }
    fn slot<T>(&self, f: impl FnOnce(&mut Slot) -> Result<T>) -> Result<T> {
        let mut state = self.auth.state.lock().unwrap();
        let s = state.entry(self.kind).or_default();
        if !s.loaded {
            match std::fs::read(self.path()) {
                Ok(raw) => {
                    let v: String = serde_json::from_slice(&raw).map_err(|_| denied())?;
                    s.active = Some(self.kind.base(&v)?)
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
            s.loaded = true;
        }
        f(s)
    }
    pub(crate) fn generation(&self) -> Result<u64> {
        self.slot(|s| Ok(s.generation))
    }
    pub(crate) fn revoke(&self) -> Result<()> {
        let mut guard = self.auth.state.lock().unwrap();
        let s = guard.entry(self.kind).or_default();
        s.loaded = true;
        {
            s.tickets.clear();
            s.covers.clear();
            s.cover_ids.clear();
            s.cover_order.clear();
            s.active = None;
            s.pending = None;
            s.generation = s.generation.wrapping_add(1);
            match std::fs::remove_file(self.path()) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(e.into()),
            }
        }
    }
    pub(crate) fn begin(&self, raw: &str) -> Result<Attempt> {
        let base = self.kind.base(raw)?;
        self.revoke()?;
        let g = self.slot(|s| {
            s.pending = Some(base);
            Ok(s.generation)
        })?;
        Ok(Attempt { b: self.clone(), g })
    }
    pub(crate) fn authorize(&self, u: &Url, method: &str, purpose: Purpose) -> Result<u64> {
        self.slot(|s| {
            let (base, pending) = if let Some(b) = &s.pending {
                (b, true)
            } else {
                (s.active.as_ref().ok_or_else(denied)?, false)
            };
            if base.origin() != u.origin()
                || !u.username().is_empty()
                || u.password().is_some()
                || u.fragment().is_some()
            {
                return Err(denied());
            }
            let path = u.path().strip_prefix(base.path()).ok_or_else(denied)?;
            let lower = path.to_ascii_lowercase();
            if lower.contains("%2f") || lower.contains("%5c") || lower.contains("%2e%2e") {
                return Err(denied());
            }
            let v = path.split('/').collect::<Vec<_>>();
            let permitted = match (self.kind, method, purpose, pending, v.as_slice()) {
                (Server::Jellyfin, "POST", Purpose::Api, true, ["Users", "AuthenticateByName"]) => {
                    true
                }
                (Server::Jellyfin, "GET", Purpose::Api, false, ["Users", id]) if !id.is_empty() => {
                    true
                }
                (
                    Server::Jellyfin,
                    "GET",
                    Purpose::Api,
                    false,
                    ["Items"] | ["Playlists", _, "Items"],
                ) => true,
                (Server::Jellyfin, "GET", Purpose::Audio, false, ["Audio", _, "universal"]) => true,
                (
                    Server::Jellyfin,
                    "GET",
                    Purpose::Cover,
                    false,
                    ["Items", _, "Images", "Primary"],
                ) => true,
                (Server::Navidrome, "GET", Purpose::Api, _, ["rest", "getUser.view"]) => true,
                (
                    Server::Navidrome,
                    "GET",
                    Purpose::Api,
                    false,
                    [
                        "rest",
                        "search3.view"
                        | "getAlbum.view"
                        | "getPlaylists.view"
                        | "getPlaylist.view"
                        | "getLyricsBySongId.view"
                        | "getLyrics.view",
                    ],
                ) => true,
                (Server::Navidrome, "GET", Purpose::Audio, false, ["rest", "stream.view"]) => true,
                (Server::Navidrome, "GET", Purpose::Cover, false, ["rest", "getCoverArt.view"]) => {
                    true
                }
                _ => false,
            };
            if permitted {
                Ok(s.generation)
            } else {
                Err(denied())
            }
        })
    }
    fn cover_ticket(&self, raw: &str) -> Result<String> {
        let u = Url::parse(raw).map_err(|_| denied())?;
        let g = self.authorize(&u, "GET", Purpose::Cover)?;
        // Salted Subsonic signatures change per call; only representation selectors define the image.
        let mut identity = u.clone();
        identity.set_query(None);
        for (k, v) in u
            .query_pairs()
            .filter(|(k, _)| matches!(k.as_ref(), "tag" | "maxWidth" | "size" | "id"))
        {
            identity.query_pairs_mut().append_pair(&k, &v);
        }
        let identity = identity.to_string();
        self.slot(|s| {
            if s.generation != g || s.active.is_none() {
                return Err(denied());
            }
            if let Some(id) = s.cover_ids.get(&identity) {
                return Ok(id.clone());
            }
            if s.cover_order.len() >= 2048
                && let Some(old) = s.cover_order.pop_front()
                && let Some((key, _)) = s.covers.remove(&old)
            {
                s.cover_ids.remove(&key);
            }
            let id = format!(
                "twilight-media://image/native-selfhost-{}-{}",
                self.kind.spec().1,
                uuid::Uuid::new_v4()
            );
            s.cover_ids.insert(identity.clone(), id.clone());
            s.covers.insert(id.clone(), (identity, u));
            s.cover_order.push_back(id.clone());
            Ok(id)
        })
    }
    // Navidrome uses server-local IDs (e.g. "navidrome:42"). Preserve the selected
    // server with newly projected rows so a historical queue cannot silently play
    // another server's different recording under the same ID.
    pub(crate) fn check_record_origin(&self, track: &serde_json::Value) -> Result<()> {
        if let Some(origin) = track["nativeSelfhostOrigin"].as_str() {
            self.slot(|s| {
                if s.active.as_ref().is_some_and(|u| u.as_str() == origin) {
                    Ok(())
                } else {
                    Err(PluginError::Security(
                        "曲目属于另一台服务器，请切回对应音源账号".into(),
                    ))
                }
            })?;
        }
        Ok(())
    }
    pub(crate) fn protect_covers(&self, result: &mut serde_json::Value) {
        match result {
            serde_json::Value::Array(a) => {
                for row in a {
                    self.protect_covers(row)
                }
            }
            serde_json::Value::Object(o) => {
                if self.kind == Server::Navidrome
                    && o.get("source").and_then(|v| v.as_str()) == Some("navidrome")
                    && o.get("id")
                        .and_then(|v| v.as_str())
                        .is_some_and(|id| id.starts_with("navidrome:"))
                    && let Ok(Some(base)) =
                        self.slot(|s| Ok(s.active.as_ref().map(|b| b.as_str().to_string())))
                {
                    o.insert("nativeSelfhostOrigin".into(), base.into());
                }
                for (k, v) in o {
                    if k == "cover" || k == "coverUrl" {
                        if let Some(raw) = v.as_str() {
                            *v = self
                                .cover_ticket(raw)
                                .map(serde_json::Value::String)
                                .unwrap_or_default()
                        }
                    } else {
                        self.protect_covers(v)
                    }
                }
            }
            _ => {}
        }
    }
    fn cover(&self, id: &str) -> Result<(Url, u64)> {
        self.slot(|s| {
            s.covers
                .get(id)
                .map(|t| (t.1.clone(), s.generation))
                .ok_or_else(denied)
        })
    }
    pub(crate) fn ticket(&self, raw: &str) -> Result<String> {
        let url = Url::parse(raw).map_err(|_| denied())?;
        let generation = self.authorize(&url, "GET", Purpose::Audio)?;
        self.slot(|s| {
            if generation != s.generation || s.active.is_none() {
                return Err(denied());
            }
            let token = format!("twilight-selfhost-media:{}", uuid::Uuid::new_v4());
            if s.tickets.len() >= 128 {
                s.tickets.pop_front();
            }
            s.tickets.push_back((token.clone(), url));
            Ok(token)
        })
    }
    pub(crate) fn resolve_ticket(&self, token: &str) -> Result<(Url, MediaPermit)> {
        self.slot(|s| {
            let url = s
                .tickets
                .iter()
                .find(|t| t.0 == token)
                .map(|t| t.1.clone())
                .ok_or_else(denied)?;
            Ok((
                url,
                MediaPermit {
                    binding: self.clone(),
                    generation: s.generation,
                },
            ))
        })
    }
}
impl Authorities {
    fn image_binding(&self, id: &str) -> Option<Binding> {
        [Server::Jellyfin, Server::Navidrome]
            .into_iter()
            .find(|k| {
                id.starts_with(&format!(
                    "twilight-media://image/native-selfhost-{}-",
                    k.spec().1
                ))
            })
            .map(|k| self.bind(k))
    }
    pub(crate) fn image_active(&self, id: &str) -> bool {
        self.image_binding(id).is_some_and(|b| b.cover(id).is_ok())
    }
    pub(crate) async fn fetch_image(
        &self,
        id: &str,
        http: &crate::ProxyAwareHttpClient,
    ) -> Result<crate::mv_media::cover::ImageResponse> {
        let b = self.image_binding(id).ok_or_else(denied)?;
        let (u, g) = b.cover(id)?;
        let r = http
            .send_once(
                reqwest::Method::GET,
                &u,
                &[("Accept".into(), "image/*".into())],
                None,
                Some(std::time::Duration::from_secs(15)),
            )
            .await
            .map_err(|_| denied())?;
        if !r.status().is_success() {
            return Err(denied());
        }
        let mut img = crate::mv_media::cover::read_image_response(r).await?;
        if b.authorize(&u, "GET", Purpose::Cover)? != g {
            return Err(denied());
        }
        img.cacheable = false;
        Ok(img)
    }
}
impl MediaPermit {
    pub(crate) fn check(&self, u: &Url) -> Result<()> {
        if self.binding.authorize(u, "GET", Purpose::Audio)? == self.generation {
            Ok(())
        } else {
            Err(denied())
        }
    }
}
impl Attempt {
    pub(crate) fn commit(self) -> Result<()> {
        self.b.slot(|s| {
            if s.generation != self.g {
                return Err(denied());
            }
            let b = s.pending.as_ref().ok_or_else(denied)?;
            std::fs::create_dir_all(&self.b.auth.root)?;
            crate::package::atomic_write_text(
                &self.b.path(),
                &serde_json::to_string(b.as_str()).map_err(|_| denied())?,
            )?;
            s.active = s.pending.take();
            Ok(())
        })
    }
}
impl Drop for Attempt {
    fn drop(&mut self) {
        let _ = self.b.slot(|s| {
            if s.generation == self.g {
                s.pending = None;
            }
            Ok(())
        });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_account_limits_routes_and_drops_both_kinds_of_cached_media() {
        for kind in [Server::Jellyfin, Server::Navidrome] {
            let root = tempfile::tempdir().unwrap();
            let auth = Authorities::new(root.path().into());
            let b = auth.bind(kind);
            let base = "http://127.0.0.1:2345/library";
            let j = kind == Server::Jellyfin;
            let route = |p: &str| Url::parse(&format!("{base}/{p}")).unwrap();
            let login = route(if j {
                "Users/AuthenticateByName"
            } else {
                "rest/getUser.view"
            });
            let method = if j { "POST" } else { "GET" };
            let stream = route(if j {
                "Audio/track/universal?api_key=sample"
            } else {
                "rest/stream.view?id=track&t=sample"
            });
            let cover = route(if j {
                "Items/id/Images/Primary?tag=t&api_key=s1"
            } else {
                "rest/getCoverArt.view?id=track&t=s1"
            });
            assert!(b.authorize(&login, method, Purpose::Api).is_err());
            {
                let _cancel = b.begin(base).unwrap();
                assert!(b.authorize(&login, method, Purpose::Api).is_ok());
                assert!(b.ticket(stream.as_str()).is_err());
            }
            assert!(b.authorize(&login, method, Purpose::Api).is_err());
            b.begin(base).unwrap().commit().unwrap();
            let token = b.ticket(stream.as_str()).unwrap();
            let (url, permit) = b.resolve_ticket(&token).unwrap();
            assert!(permit.check(&url).is_ok());
            let image = b.cover_ticket(cover.as_str()).unwrap();
            assert_eq!(
                image,
                b.cover_ticket(&cover.as_str().replace("s1", "s2")).unwrap()
            );
            assert!(auth.image_active(&image));
            if !j {
                let mut record = serde_json::json!({"source":"navidrome","id":"navidrome:42"});
                b.protect_covers(&mut record);
                assert!(b.check_record_origin(&record).is_ok());
                record["nativeSelfhostOrigin"] = "http://localhost:2222/other/".into();
                assert!(b.check_record_origin(&record).is_err());
            }
            assert!(b.authorize(&stream, "GET", Purpose::Api).is_err());
            assert!(b.ticket(&stream.as_str().replace("2345", "2346")).is_err());
            assert!(
                b.ticket(&stream.as_str().replace("/library/", "/other/"))
                    .is_err()
            );
            assert!(
                b.authorize(&route("admin/settings"), "GET", Purpose::Api)
                    .is_err()
            );
            let saved = std::fs::read_to_string(b.path()).unwrap();
            assert_eq!(
                serde_json::from_str::<String>(&saved).unwrap(),
                format!("{base}/")
            );
            let recovered = Authorities::new(root.path().into()).bind(kind);
            assert!(recovered.ticket(stream.as_str()).is_ok());
            assert!(recovered.resolve_ticket(&token).is_err());
            {
                let _changing = b.begin("http://127.0.0.1:2346/new").unwrap();
                assert!(permit.check(&url).is_err());
                assert!(b.resolve_ticket(&token).is_err());
                assert!(!auth.image_active(&image));
            }
            assert!(!b.path().exists());
            std::fs::write(b.path(), b"broken fixture").unwrap();
            let c = Authorities::new(root.path().into()).bind(kind);
            assert!(c.ticket(stream.as_str()).is_err());
            c.begin(base).unwrap().commit().unwrap();
            c.revoke().unwrap();
        }
    }
}
