use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::sync::Weak;
use twilight_plugins::runtime::filesystem::MAX_DECODER_READ_BYTES;
use twilight_plugins::runtime::manager::DecoderSession;

pub(crate) struct PluginDecoderHost {
    manager: Weak<PluginManager>,
    io: Arc<IoRuntimeGuard>,
}

impl PluginDecoderHost {
    pub(super) fn new(manager: &Arc<PluginManager>, io: &Arc<IoRuntimeGuard>) -> Self {
        Self {
            manager: Arc::downgrade(manager),
            io: io.clone(),
        }
    }

    pub(crate) fn supports(&self, path: &Path) -> bool {
        !crate::scanner::is_supported_audio_path(path)
            && !crate::scanner::is_cue_sheet_path(path)
            && self
                .manager
                .upgrade()
                .is_some_and(|m| m.decoder_supports(path))
    }

    pub(crate) fn extensions(&self) -> Vec<String> {
        self.manager
            .upgrade()
            .map(|m| m.decoder_extensions())
            .unwrap_or_default()
    }

    fn start(&self, path: &Path, method: &'static str) -> Result<(DecoderSession, Value), String> {
        let manager = self.manager.upgrade().ok_or("plugin manager stopped")?;
        let route = manager.select_decoder(path).map_err(|e| e.to_string())?;
        let path = json!(path);
        self.io
            .run_blocking(async move {
                let session = manager.decoder_session(route).await?;
                let result = session.call(method, &[path]).await?;
                Ok::<_, PluginError>((session, result))
            })
            .ok_or("decoder runtime stopped")?
            .map_err(|e| e.to_string())
    }

    pub(crate) fn probe(&self, path: &Path) -> Result<Value, String> {
        self.start(path, "probe").map(|(_, v)| v)
    }

    pub(super) fn open(&self, path: &Path) -> Result<Box<dyn SeekableInputStream>, String> {
        let (session, result) = self.start(path, "open")?;
        let handle = &result["handleId"];
        if !handle.is_i64() && !handle.as_str().is_some_and(|s| !s.is_empty()) {
            return Err("invalid decoder handleId".into());
        }
        let stream = DecoderStream {
            session: Arc::new(session),
            handle: handle.clone(),
            size: result["size"].as_i64().unwrap_or(-1),
            io: self.io.clone(),
            cancelled: AtomicBool::new(false),
        };
        if !(0..=9_007_199_254_740_991).contains(&stream.size) {
            return Err("invalid decoder size".into());
        }
        Ok(Box::new(stream))
    }
}

struct DecoderStream {
    session: Arc<DecoderSession>,
    handle: Value,
    size: i64,
    io: Arc<IoRuntimeGuard>,
    cancelled: AtomicBool,
}

impl SeekableInputStream for DecoderStream {
    fn size(&self) -> i64 {
        self.size
    }

    fn read_at(&self, offset: u64, dst: &mut [u8]) -> i32 {
        if self.cancelled.load(Ordering::Acquire) {
            return -1;
        }
        let count = (self.size as u64)
            .saturating_sub(offset)
            .min(dst.len().min(MAX_DECODER_READ_BYTES) as u64) as usize;
        if count == 0 {
            return 0;
        }
        let session = self.session.clone();
        let args = [self.handle.clone(), json!(offset), json!(count)];
        let Some(Ok(Value::String(encoded))) = self
            .io
            .run_blocking(async move { session.call("readAt", &args).await })
        else {
            return -1;
        };
        if self.cancelled.load(Ordering::Acquire) || encoded.len() > count.div_ceil(3) * 4 {
            return -1;
        }
        match STANDARD.decode_slice(encoded, &mut dst[..count]) {
            Ok(n) if n > 0 => n as i32,
            _ => -1,
        }
    }

    fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

impl Drop for DecoderStream {
    fn drop(&mut self) {
        let session = self.session.clone();
        let handle = self.handle.clone();
        self.io.spawn(async move {
            let _ = session.call("close", &[handle]).await;
        });
    }
}
