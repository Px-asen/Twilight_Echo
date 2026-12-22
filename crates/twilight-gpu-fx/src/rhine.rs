//! Native Rhine archive. The installed package supplies its authored CD model;
//! all scene ownership, animation and rendering stay in the GPUI/D3D11 process.
//!
//! Motion and material equations adapted from Rhine Lab 0.2.9 by LBEILC and
//! RonaldDeng (MIT). The installed package's LICENSE/NOTICE govern its assets.
mod asset;
mod generated_cover;
mod lighting;
#[cfg(windows)]
mod renderer;
#[cfg(not(windows))]
#[path="portable/rhine_renderer.rs"]
mod renderer;
mod scene;
mod transfers;
pub use generated_cover::generated_album_cover;
pub use lighting::Lighting;

pub use asset::{CaseAsset, CaseMaterial};
pub use renderer::{ArchiveGpuCache, ArchiveSurface};
#[cfg(windows)]
pub use renderer::Dx11ArchiveRenderer;
pub use scene::{
    ArchiveCamera, ArchiveCell, ArchiveColumn, ArchiveFrame, ArchiveOverviewColumn, ArchiveScene,
    ArchiveTone, ArrayMode, CoverBitmap, RenderQuality,
};
