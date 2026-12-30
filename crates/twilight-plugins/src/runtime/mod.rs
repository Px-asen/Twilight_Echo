//! On-demand `rquickjs` sandbox runtime, polyfills, host bridge, concurrency coordinator,
//! Qishui/QQ auth bridge, and lifecycle manager.

pub(crate) mod abort;
pub mod fetch_body;
pub mod coordinator;
pub mod filesystem;
pub mod host_api;
pub mod manager;
pub(crate) mod official_bili;
pub(crate) mod official_transport;
pub(crate) mod selfhost;
pub(crate) mod official_qq;
pub(crate) mod official_youtube;
pub mod wallpaper;
pub(crate) mod official_kugou;
#[cfg(any(test,feature="provider-fixtures"))]
pub mod official_bili_fixture;
#[cfg(any(test,feature="provider-fixtures"))]
pub(crate) mod account_fixture;
#[cfg(any(test,feature="provider-fixtures"))]
pub(crate) mod official_qishui_fixture;
pub mod polyfills;
pub(crate) mod playlist_bridge;
pub mod qishui;
pub mod worker_host;
pub mod worker_protocol;
