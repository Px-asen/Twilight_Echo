//! Create the same original H.264 test card used by the DirectX movie acceptance tests.
#[path="../tests/support/mv_fixture.rs"]
mod fixture;
fn main()->anyhow::Result<()>{
 let output=std::path::PathBuf::from(std::env::args_os().nth(1).ok_or_else(||anyhow::anyhow!("expected new output.mp4"))?);
 anyhow::ensure!(!output.exists(),"output exists");fixture::clip(&output)
}
