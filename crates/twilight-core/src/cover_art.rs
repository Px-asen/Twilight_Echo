//! Public provider artwork. Renderers observe a display URI; network I/O, image decoding
//! and derivative creation never run on the paint/audio thread. One origin serves all sizes.
use super::IoRuntimeGuard;
use crate::settings::SettingsStore;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use image::{ImageFormat, ImageReader, codecs::jpeg::JpegEncoder};
use parking_lot::Mutex;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs,
    io::{Cursor, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, OnceLock, Weak,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::{OnceCell, Semaphore, watch};
use twilight_plugins::{
    ProxyAwareHttpClient,
    mv_media::cover::{MAX_IMAGE_BYTES, cover_origin, fetch_cover},
};

/// A grid can outlive the broker's bounded search grants. Keep its approved
/// origins private, and request a derivative only when a card is visible.
#[derive(Clone, PartialEq, Eq)]
pub struct CollectionCover(Arc<str>);

impl std::fmt::Debug for CollectionCover {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CollectionCover")
    }
}

impl CollectionCover {
    pub fn new(origin: &str) -> Option<Self> {
        cover_origin(origin).map(|url| Self(url.as_str().into()))
    }

    pub fn observe(&self, broker: &Arc<ArtworkBroker>) -> Option<Arc<str>> {
        broker.observe(&self.0, ArtworkSize::Grid)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ArtworkSize {
    Row,
    Grid,
    Full,
    /// Original-resolution reference for the 1024 px CD presentation texture.
    Scene,
}
impl ArtworkSize {
    fn width(self) -> u32 {
        match self {
            Self::Row => 128,
            Self::Grid => 256,
            Self::Full => 500,
            Self::Scene => 1024,
        }
    }
    fn quality(self) -> u8 {
        match self {
            Self::Row => 80,
            Self::Grid => 82,
            Self::Full => 85,
            Self::Scene => 90,
        }
    }
}
#[derive(Clone)]
struct Content {
    mime: &'static str,
    bytes: Arc<[u8]>,
}
struct Origin {
    image: Content,
    disk: bool,
}
type Key = (String, Option<PathBuf>);
struct Entry {
    base: Arc<OnceCell<Result<Origin, ()>>>,
    displays: HashMap<ArtworkSize, Display>,
    access: Instant,
}
enum Display {
    Pending,
    Failed,
    Ready {
        uri: Arc<str>,
        _file: Option<tempfile::TempPath>,
    },
}
const MAX_ENTRIES: usize = 192;
const MEM_BUDGET: usize = 64 << 20;
// Encoded cache bytes don't include the RGBA working set of concurrent decoders.
// All callers run on blocking workers; never wait for pixels on an async executor.
const DECODE_BUDGET: u64 = 128 << 20;
static DECODE_BYTES: Mutex<u64> = Mutex::new(0);
static DECODE_READY: parking_lot::Condvar = parking_lot::Condvar::new();

struct DecodeReservation(u64);
impl DecodeReservation {
    fn acquire(bytes: u64) -> Self {
        let bytes = bytes.min(DECODE_BUDGET);
        let mut used = DECODE_BYTES.lock();
        while *used + bytes > DECODE_BUDGET {
            DECODE_READY.wait(&mut used);
        }
        *used += bytes;
        Self(bytes)
    }
}
impl Drop for DecodeReservation {
    fn drop(&mut self) {
        *DECODE_BYTES.lock() -= self.0;
        DECODE_READY.notify_all();
    }
}
const TTL: Duration = Duration::from_secs(7 * 86400);
#[derive(Default)]
struct Grants {
    by_id: HashMap<String, String>,
    by_origin: HashMap<String, String>,
    order: std::collections::VecDeque<String>,
}
pub struct ArtworkBroker {
    grants: Mutex<Grants>,
    plugins: Arc<twilight_plugins::PluginManager>,
    http: ProxyAwareHttpClient,
    settings: Arc<SettingsStore>,
    legacy: Vec<PathBuf>,
    io: Weak<IoRuntimeGuard>,
    throttle: Semaphore,
    cache: Mutex<HashMap<Key, Entry>>,
    temp: OnceLock<tempfile::TempDir>,
    generation: AtomicU64,
    closed: AtomicBool,
    stop: watch::Sender<bool>,
}
impl ArtworkBroker {
    pub(super) fn new(
        plugins: Arc<twilight_plugins::PluginManager>,
        http: ProxyAwareHttpClient,
        settings: Arc<SettingsStore>,
        legacy: Option<&Path>,
        io: &Arc<IoRuntimeGuard>,
    ) -> Arc<Self> {
        Arc::new(Self {
            grants: Default::default(),
            plugins,
            http,
            settings,
            legacy: legacy
                .into_iter()
                .flat_map(|dir| [dir.join("music-cache/cover-cache"), dir.join("cover-cache")])
                .collect(),
            io: Arc::downgrade(io),
            throttle: Semaphore::new(4),
            cache: Default::default(),
            temp: OnceLock::new(),
            generation: AtomicU64::new(0),
            closed: AtomicBool::new(false),
            stop: watch::channel(false).0,
        })
    }
    /// A bounded public search projection can name an image without publishing the CDN URL.
    pub fn grant(&self, raw: &str) -> Option<String> {
        if raw.starts_with("twilight-media://image/native-selfhost-"){return self.plugins.selfhost_image_active(raw).then(||raw.to_string())}
        let url = cover_origin(raw)?.to_string();
        let mut g = self.grants.lock();
        if let Some(id) = g.by_origin.get(&url) {
            return Some(id.clone());
        }
        while g.order.len() >= 2048 {
            if let Some(id) = g.order.pop_front()
                && let Some(u) = g.by_id.remove(&id)
            {
                g.by_origin.remove(&u);
            }
        }
        let id = format!("twilight-media://image/native-{}", uuid::Uuid::new_v4());
        g.by_origin.insert(url.clone(), id.clone());
        g.by_id.insert(id.clone(), url);
        g.order.push_back(id.clone());
        Some(id)
    }
    /// Supply original bytes for tag embedding only for an already-granted image handle.
    pub(super) async fn download_image(&self, handle: &str) -> Option<(Vec<u8>, String)> {
        let image = if handle.starts_with("twilight-media://image/native-selfhost-") {
            self.plugins.fetch_selfhost_image(handle).await.ok()?
        } else {
            let origin = self.grants.lock().by_id.get(handle)?.clone();
            fetch_cover(&self.http, &cover_origin(&origin)?).await.ok()?
        };
        (image.bytes.len() <= twilight_media::tag_writer::MAX_COVER_BYTES
            && matches!(image.mime.as_str(),"image/png"|"image/jpeg")).then_some((image.bytes,image.mime))
    }
    /// A deliberate source refresh can retry failed images; successful images and in-flight requests stay shared.
    pub fn retry_failed(&self) {
        self.cache
            .lock()
            .retain(|_, e| !e.base.get().is_some_and(Result::is_err));
    }
    pub fn revision(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }
    pub(super) fn shutdown(&self) {
        self.closed.store(true, Ordering::Release);
        self.stop.send_replace(true);
        self.cache.lock().clear();
    }
    /// A miss schedules only this requested size. Completion increments revision for all windows.
    pub fn observe(self: &Arc<Self>, raw: &str, size: ArtworkSize) -> Option<Arc<str>> {
        if self.closed.load(Ordering::Acquire) {
            return None;
        }
        let io = self.io.upgrade()?;
        let key = if raw.starts_with("twilight-media://image/native-selfhost-") {
            if !self.plugins.selfhost_image_active(raw){return None;}
            (raw.to_string(),None)
        } else {
            let granted= if raw.starts_with("twilight-media://image/native-"){self.grants.lock().by_id.get(raw)?.clone()}else{raw.to_owned()};
            (cover_origin(&granted)?.to_string(),self.settings.cover_cache_root())
        };
        let now = Instant::now();
        let mut map = self.cache.lock();
        if let Some(e) = map.get_mut(&key) {
            e.access = now;
            match e.displays.get(&size) {
                Some(Display::Ready { uri, .. }) => return Some(uri.clone()),
                Some(Display::Pending | Display::Failed) => return None,
                _ => {}
            }
        }
        if !map.contains_key(&key) && map.len() >= MAX_ENTRIES {
            evict(&mut map, None);
        }
        let e = map.entry(key.clone()).or_insert_with(|| Entry {
            access: now,
            base: Arc::new(OnceCell::new()),
            displays: Default::default(),
        });
        e.displays.insert(size, Display::Pending);
        let base = e.base.clone();
        drop(map);
        let this = self.clone();
        let mut stop = self.stop.subscribe();
        io.spawn(async move{
            let result=tokio::select!{biased;_=stop.wait_for(|s|*s)=>return,r=this.materialize(&key,&base,size)=>r};
            let mut map=this.cache.lock();if let Some(e)=map.get_mut(&key)&&Arc::ptr_eq(&e.base,&base){
                e.displays.insert(size,result.unwrap_or(Display::Failed));
                // Bound encoded originals AND no-store data URIs; visible entries get renewed on observation.
                while map.len()>1 && map.values().map(bytes_used).sum::<usize>()>MEM_BUDGET{evict(&mut map,Some(&key));}
                this.generation.fetch_add(1,Ordering::Release);
            }
        });
        None
    }
    async fn materialize(
        self: &Arc<Self>,
        key: &Key,
        base: &Arc<OnceCell<Result<Origin, ()>>>,
        size: ArtworkSize,
    ) -> Result<Display, ()> {
        let _permit = self.throttle.acquire().await.map_err(|_| ())?;
        if !self
            .cache
            .lock()
            .get(key)
            .is_some_and(|e| Arc::ptr_eq(&e.base, base))
        {
            return Err(());
        }
        let origin = base
            .get_or_init(|| async {
                match self.load(key).await {
                    Ok(origin) => Ok(origin),
                    Err(()) => self.load(key).await, // Recover a transient failure once per origin, not on every repaint.
                }
            })
            .await
            .as_ref()
            .map_err(|_| ())?;
        let content = origin.image.clone();
        let allowed = origin.disk;
        let owner = self.clone();
        tokio::task::spawn_blocking(move || {
            let img = derivative(content, size)?;
            if !allowed {
                return Ok(Display::Ready {
                    uri: format!("data:{};base64,{}", img.mime, STANDARD.encode(&img.bytes)).into(),
                    _file: None,
                });
            }
            if owner.temp.get().is_none() {
                let _ = owner.temp.set(
                    tempfile::Builder::new()
                        .prefix("twilight-cover-display-")
                        .tempdir()
                        .map_err(|_| ())?,
                );
            }
            let mut f = tempfile::Builder::new()
                .suffix(extension(img.mime))
                .tempfile_in(owner.temp.get().ok_or(())?.path())
                .map_err(|_| ())?;
            f.write_all(&img.bytes).map_err(|_| ())?;
            let file = f.into_temp_path();
            let uri = url::Url::from_file_path(&file)
                .map_err(|_| ())?
                .to_string()
                .into();
            Ok(Display::Ready {
                uri,
                _file: Some(file),
            })
        })
        .await
        .map_err(|_| ())?
    }
    async fn load(&self, key: &Key) -> Result<Origin, ()> {
        if key.0.starts_with("twilight-media://image/native-selfhost-"){
            let r=self.plugins.fetch_selfhost_image(&key.0).await.map_err(|_|())?;
            let img=tokio::task::spawn_blocking(move||normalize(r.bytes,&r.mime)).await.map_err(|_|())??;
            return Ok(Origin{image:img,disk:false});
        }
        let root = key.1.clone();
        // The original Electron cache is keyed by the SHA-256 of the normalized source URL,
        // not its bytes. Matching that filename permits real offline reuse after migration.
        let name = format!("{:x}.remote", Sha256::digest(key.0.as_bytes()));
        let legacy = self.legacy.clone();
        if let Some(r) = root.clone() {
            let n = name.clone();
            if let Some(img) = tokio::task::spawn_blocking(move || {
                std::iter::once(r)
                    .chain(legacy)
                    .find_map(|dir| read_cache(&dir.join(&n)))
            })
            .await
            .map_err(|_| ())?
            {
                return Ok(Origin {
                    image: img,
                    disk: true,
                });
            }
        }
        let url = cover_origin(&key.0).ok_or(())?;
        let response = fetch_cover(&self.http, &url).await.map_err(|_| ())?;
        let disk = response.cacheable && root.is_some();
        let settings = self.settings.clone();
        let img = tokio::task::spawn_blocking(move || {
            let image = normalize(response.bytes, &response.mime)?;
            if disk
                && let Some(root) = root
                && settings.cover_cache_root().as_ref() == Some(&root)
            {
                let _ = write_cache(&root, &name, &image);
            }
            Ok::<_, ()>(image)
        })
        .await
        .map_err(|_| ())??;
        Ok(Origin { image: img, disk })
    }
}
fn evict(map: &mut HashMap<Key, Entry>, except: Option<&Key>) {
    if let Some(k) = map
        .iter()
        .filter(|(k, _)| Some(*k) != except)
        .min_by_key(|(_, e)| e.access)
        .map(|(k, _)| k.clone())
    {
        map.remove(&k);
    }
}
fn bytes_used(e: &Entry) -> usize {
    e.base
        .get()
        .and_then(|r| r.as_ref().ok())
        .map_or(0, |s| s.image.bytes.len())
        + e.displays
            .values()
            .map(|v| match v {
                Display::Ready { uri, .. } => uri.len(),
                _ => 0,
            })
            .sum::<usize>()
}
fn read_cache(path: &Path) -> Option<Content> {
    let meta = fs::metadata(path).ok()?;
    if meta.len() > MAX_IMAGE_BYTES as u64 + 256 || meta.modified().ok()?.elapsed().ok()? > TTL {
        return None;
    }
    let b = fs::read(path).ok()?;
    let sep = b.iter().take(256).position(|v| *v == b'\n')?;
    let mime = std::str::from_utf8(&b[..sep]).ok()?;
    normalize(b[sep + 1..].to_vec(), mime).ok()
}
fn write_cache(dir: &Path, name: &str, img: &Content) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    let mut f = tempfile::NamedTempFile::new_in(dir)?;
    writeln!(f, "{}", img.mime)?;
    f.write_all(&img.bytes)?;
    f.persist(dir.join(name))?;
    Ok(())
}
fn extension(m: &str) -> &'static str {
    match m {
        "image/jpeg" => ".jpg",
        "image/png" => ".png",
        "image/gif" => ".gif",
        "image/webp" => ".webp",
        "image/bmp" => ".bmp",
        "image/tiff" => ".tiff",
        "image/x-icon" => ".ico",
        _ => ".img",
    }
}
fn normalize(bytes: Vec<u8>, mime: &str) -> Result<Content, ()> {
    if mime == "image/svg+xml" || bytes.starts_with(b"<svg") {
        return raster_svg(&bytes);
    }
    let format = image::guess_format(&bytes).map_err(|_| ())?;
    let mime = match format {
        ImageFormat::Jpeg => "image/jpeg",
        ImageFormat::Png => "image/png",
        ImageFormat::WebP => "image/webp",
        ImageFormat::Gif => "image/gif",
        ImageFormat::Bmp => "image/bmp",
        ImageFormat::Tiff => "image/tiff",
        ImageFormat::Ico => "image/x-icon",
        _ => return Err(()),
    };
    let content = Content {
        bytes: bytes.into(),
        mime,
    };
    derivative_checked(content, ArtworkSize::Scene, true)
}
fn derivative(img: Content, size: ArtworkSize) -> Result<Content, ()> {
    derivative_checked(img, size, false)
}
fn derivative_checked(img: Content, size: ArtworkSize, verify: bool) -> Result<Content, ()> {
    use image::ImageDecoder;
    let mut rd = ImageReader::new(Cursor::new(img.bytes.as_ref()))
        .with_guessed_format().map_err(|_| ())?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(160 << 20);
    rd.limits(limits.clone());
    let mut decoder = rd.into_decoder().map_err(|_| ())?;
    let (w, h) = decoder.dimensions();
    if w == 0 || h == 0 || w > 16384 || h > 16384 || u64::from(w) * u64::from(h) > 32 * 1024 * 1024
    {
        return Err(());
    }
    let target = size.width();
    let passthrough = w <= target || !matches!(img.mime, "image/png" | "image/webp" | "image/jpeg");
    if passthrough && !verify {
        drop(decoder);
        return Ok(img);
    }
    // Match ImageReader::decode's output-buffer reservation and decoder limits.
    limits.reserve(decoder.total_bytes()).map_err(|_| ())?;
    decoder.set_limits(limits).map_err(|_| ())?;
    let pixels = u64::from(w) * u64::from(h);
    let _reservation = DecodeReservation::acquire(decoder.total_bytes().max(pixels * 4));
    let bitmap = image::DynamicImage::from_decoder(decoder).map_err(|_| ())?;
    if passthrough {
        return Ok(img);
    }
    let bitmap = bitmap
        .resize_exact(
            target,
            ((u64::from(h) * target as u64) / w as u64).max(1) as u32,
            image::imageops::FilterType::Triangle,
        )
        .into_rgb8();
    let mut out = vec![];
    JpegEncoder::new_with_quality(&mut out, size.quality())
        .encode_image(&bitmap)
        .map_err(|_| ())?;
    Ok(Content {
        mime: "image/jpeg",
        bytes: out.into(),
    })
}
fn raster_svg(bytes: &[u8]) -> Result<Content, ()> {
    // A downloaded SVG is artwork, not a way to read paths on this computer.
    let mut opt = resvg::usvg::Options::default();
    opt.image_href_resolver.resolve_string = Box::new(|_, _| None);
    let tree = resvg::usvg::Tree::from_data(bytes, &opt).map_err(|_| ())?;
    let s = tree.size();
    let scale = (1024. / s.width().max(s.height())).min(1.);
    let mut pix = resvg::tiny_skia::Pixmap::new(
        (s.width() * scale).ceil().max(1.) as u32,
        (s.height() * scale).ceil().max(1.) as u32,
    )
    .ok_or(())?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pix.as_mut(),
    );
    Ok(Content {
        mime: "image/png",
        bytes: pix.encode_png().map_err(|_| ())?.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_decode_waits_for_other_pixels_and_releases_its_budget() {
        let one = DecodeReservation::acquire(1);
        let (tx, rx) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            let all = DecodeReservation::acquire(DECODE_BUDGET + 1);
            tx.send(all.0).unwrap();
        });
        assert!(rx.recv_timeout(Duration::from_millis(40)).is_err());
        drop(one);
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), DECODE_BUDGET);
        worker.join().unwrap();

        // A valid header gets past dimension checks; corrupt the pixel stream itself.
        let mut png = Cursor::new(Vec::new());
        image::DynamicImage::new_rgba8(128, 128).write_to(&mut png, ImageFormat::Png).unwrap();
        let mut bytes = png.into_inner();
        let idat = bytes.windows(4).position(|w| w == b"IDAT").unwrap();
        bytes.truncate(idat + 6);
        assert_eq!(ImageReader::with_format(Cursor::new(&bytes), ImageFormat::Png)
            .into_dimensions().unwrap(), (128, 128));
        assert!(normalize(bytes, "image/png").is_err());
        assert_eq!(*DECODE_BYTES.lock(), 0);
    }
}
