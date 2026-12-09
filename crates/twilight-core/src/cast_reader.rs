//! The receiver only sees the Cast token. Live self-host range reads continue through
//! the provider reader, including its generation check even for a cached or rendered segment.
use std::{
    future::Future,
    io::{self, SeekFrom},
    path::PathBuf,
    pin::Pin,
    sync::Arc,
};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use twilight_plugins::mv_media::MediaReader;
pub struct Reader {
    live: Arc<MediaReader>,
    file: Option<PathBuf>,
    len: u64,
}
impl std::fmt::Debug for Reader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CastMediaReader").finish_non_exhaustive()
    }
}
impl Reader {
    pub fn new(live: Arc<MediaReader>, file: Option<PathBuf>) -> io::Result<Self> {
        let len = if let Some(path) = &file {
            std::fs::metadata(path)?.len()
        } else {
            live.byte_len()
        };
        Ok(Self { live, file, len })
    }
}
impl twilight_bridge::remote::CastMediaReader for Reader {
    fn len(&self) -> u64 {
        self.len
    }
    fn read_at<'a>(
        &'a self,
        off: u64,
        out: &'a mut [u8],
    ) -> Pin<Box<dyn Future<Output = io::Result<usize>> + Send + 'a>> {
        Box::pin(async move {
            if let Some(p) = &self.file {
                self.live.read_at(0, &mut []).await?;
                if out.is_empty() {
                    return Ok(0);
                }
                let mut f = tokio::fs::File::open(p).await?;
                f.seek(SeekFrom::Start(off)).await?;
                let n = f.read(out).await?;
                if let Err(e) = self.live.read_at(0, &mut []).await {
                    out[..n].fill(0);
                    return Err(e);
                }
                Ok(n)
            } else {
                self.live.read_at(off, out).await
            }
        })
    }
}
