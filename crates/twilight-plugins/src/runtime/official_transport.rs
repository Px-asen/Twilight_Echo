//! Policy common to reviewed desktop providers. These are service destinations, not URLs
//! supplied by the user; loopback, custom ports, arbitrary web hosts and sockets stay closed.
use url::Url;
/// Only the reviewed entry body may receive the native hooks. A modified or newer
/// package is loaded by the ordinary sandbox and gets no additional capabilities.
pub(super) fn pinned_entry(
    m: &crate::TwilightPluginManifest,
    root: &std::path::Path,
    id: &str,
    version: &str,
    digest: &str,
) -> crate::Result<Option<(std::path::PathBuf, String)>> {
    pinned_entry_permissions(m,root,id,version,digest,&[crate::TwilightPluginPermission::Network])
}
pub(super) fn pinned_entry_permissions(m:&crate::TwilightPluginManifest,root:&std::path::Path,id:&str,version:&str,digest:&str,permissions:&[crate::TwilightPluginPermission])->crate::Result<Option<(std::path::PathBuf,String)>>{
    use sha2::{Digest, Sha256};
    if m.id != id
        || m.version != version
        || m.main.as_deref() != Some("index.mjs")
        || !permissions.iter().all(|p|m.permissions.contains(p))
    {
        return Ok(None);
    }
    let root = root.canonicalize()?;
    let path = root.join("index.mjs").canonicalize()?;
    if !path.starts_with(root) {
        return Err(crate::PluginError::Security(
            "provider entry outside package".into(),
        ));
    }
    let bytes = std::fs::read(&path)?;
    if format!("{:x}", Sha256::digest(&bytes)) != digest {
        return Ok(None);
    }
    let source = String::from_utf8(bytes)
        .map_err(|_| crate::PluginError::InvalidInput("invalid provider entry encoding".into()))?;
    Ok(Some((path, source)))
}
#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub(crate) enum Provider {
    Bilibili,
    QqMusic,
    YoutubeMusic,
    Kugou,
}
impl Provider {
    pub(crate) fn secure(self, u: &Url) -> bool {
        u.scheme() == "https"
            && u.port_or_known_default() == Some(443)
            && u.username().is_empty()
            && u.password().is_none()
    }
    pub(crate) fn api(self, u: &Url) -> bool {
        self.secure(u)
            && match self {
                Self::Bilibili => super::official_bili::allows_api(u),
                Self::Kugou => matches!(
                    (u.host_str(), u.path()),
                    (Some("songsearch.kugou.com"), "/song_search_v2")
                        | (
                            Some("msearchcdn.kugou.com"),
                            "/api/v3/search/special" | "/api/v3/search/singer"
                        )
                        | (Some("gateway.kugou.com"), "/v5/url" | "/v3/get_my_info" | "/v7/get_all_list" | "/pubsongs/v2/get_other_list_file_nofilt" | "/v2/special_recommend" | "/everyday_song_recommend" | "/v2/personal_recommend" | "/openapi/kmr/v2/rank/audio" | "/openapi/kmr/v2/audio_group/author" | "/kmr/v3/author" | "/kmr/v1/author/albums" | "/v1/album_audio/lite")
                        | (Some("userservice.kugou.com"), "/risk/v2/r_register_dev")
                        | (Some("login-user.kugou.com"), "/v2/qrcode" | "/v2/get_userinfo_qrcode")
                        | (Some("lyrics.kugou.com"), "/v1/search" | "/download")
                ),
                Self::YoutubeMusic => matches!(
                    u.host_str(),
                    Some(
                        "music.youtube.com"
                            | "www.youtube.com"
                            | "www.googleapis.com"
                            | "oauth2.googleapis.com"
                    )
                ),
                Self::QqMusic => matches!(
                    u.host_str(),
                    Some(
                        "c.y.qq.com"
                            | "u.y.qq.com"
                            | "mu.y.qq.com"
                            | "y.qq.com"
                            | "api.tencentmusic.com"
                    )
                ),
            }
    }
    /// Part of the KuGou CDN has no certificate for its own host names. Audio there is public,
    /// so it may be read over plain HTTP; no credentials are ever sent to it.
    pub(crate) fn plain_media(self, u: &Url) -> bool {
        self == Self::Kugou
            && u.scheme() == "http"
            && u.port_or_known_default() == Some(80)
            && u.username().is_empty()
            && u.password().is_none()
    }
    pub(crate) fn media(self, u: &Url) -> bool {
        (self.secure(u) || self.plain_media(u))
            && match self {
                Self::Bilibili => super::official_bili::media_host(u),
                Self::Kugou => u.host_str().is_some_and(|h| h.ends_with(".kugou.com") || h.ends_with(".kugou.net")),
                Self::YoutubeMusic => u
                    .host_str()
                    .is_some_and(|h| h.ends_with(".googlevideo.com")),
                Self::QqMusic => u
                    .host_str()
                    .is_some_and(|h| h.ends_with(".stream.qqmusic.qq.com")),
            }
    }
    pub(crate) fn credentials(self, u: &Url) -> bool {
        match self {
            Self::Bilibili => super::official_bili::first_party_audio(u),
            Self::YoutubeMusic | Self::Kugou => false,
            Self::QqMusic => self.media(u),
        }
    }
    pub(crate) fn referer(self) -> &'static str {
        match self {
            Self::Bilibili => "https://www.bilibili.com/",
            Self::Kugou => "https://www.kugou.com/",
            Self::YoutubeMusic => "https://music.youtube.com/",
            Self::QqMusic => "https://y.qq.com/",
        }
    }
}
