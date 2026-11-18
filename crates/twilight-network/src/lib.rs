//! Network music sources, stream caching, and remote metadata providers.

use serde::{Deserialize, Serialize};
use url::Url;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NetworkSourceKind {
    Subsonic,
    Navidrome,
    Jellyfin,
    WebDav,
    TwilightServer,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkSourceEndpoint {
    pub kind: NetworkSourceKind,
    pub base_url: Url,
}
