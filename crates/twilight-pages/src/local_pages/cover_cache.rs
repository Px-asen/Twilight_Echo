use gpui::{
    App, AppContext, Entity, ImageCache, ImageCacheError, ImageCacheItem, RenderImage, Resource,
    Window,
};
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

const MAX_ENTRIES: usize = 256;
const MAX_DECODED_BYTES: usize = 128 * 1024 * 1024;
const RECENT_USE: Duration = Duration::from_millis(250);

struct Entry {
    item: ImageCacheItem,
    last_used: Instant,
    decoded_bytes: usize,
    accounted: bool,
}

#[derive(Default)]
pub(super) struct CoverCache {
    entries: HashMap<u64, Entry>,
    last_trim: Option<Instant>,
}

impl CoverCache {
    pub fn new(cx: &mut App) -> Entity<Self> {
        let cache = cx.new(|_| Self::default());
        cx.observe_release(&cache, |cache, cx| {
            for (_, entry) in cache.entries.drain() {
                if let Some(Ok(image)) = entry.item.get() {
                    cx.drop_image(image, None);
                }
            }
        })
        .detach();
        cache
    }

    fn trim(&mut self, now: Instant, window: &mut Window, cx: &mut App) {
        self.last_trim = Some(now);
        let mut total_bytes = 0usize;
        for entry in self.entries.values_mut() {
            if !entry.accounted
                && let Some(result) = entry.item.get()
            {
                entry.accounted = true;
                if let Ok(image) = result {
                    entry.decoded_bytes = (0..image.frame_count())
                        .filter_map(|frame| image.as_bytes(frame).map(<[u8]>::len))
                        .sum();
                }
            }
            total_bytes = total_bytes.saturating_add(entry.decoded_bytes);
        }
        if self.entries.len() <= MAX_ENTRIES && total_bytes <= MAX_DECODED_BYTES {
            return;
        }
        // Keep images touched by the current viewport while its rows are painted.
        let mut inactive: Vec<_> = self
            .entries
            .iter()
            .filter(|(_, entry)| now.duration_since(entry.last_used) >= RECENT_USE)
            .map(|(&key, entry)| (entry.last_used, key))
            .collect();
        inactive.sort_unstable();
        for (_, key) in inactive {
            if self.entries.len() <= MAX_ENTRIES && total_bytes <= MAX_DECODED_BYTES {
                break;
            }
            if let Some(entry) = self.entries.remove(&key) {
                total_bytes = total_bytes.saturating_sub(entry.decoded_bytes);
                if let Some(Ok(image)) = entry.item.get() {
                    cx.drop_image(image, Some(window));
                }
            }
        }
    }
}

impl ImageCache for CoverCache {
    fn load(
        &mut self,
        resource: &Resource,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Result<Arc<RenderImage>, ImageCacheError>> {
        let now = Instant::now();
        let entry = self
            .entries
            .entry(gpui::hash(resource))
            .or_insert_with(|| Entry {
                item: ImageCacheItem::new(resource, cx),
                last_used: now,
                decoded_bytes: 0,
                accounted: false,
            });
        entry.last_used = now;
        let result = entry.item.use_image(window);
        if self
            .last_trim
            .is_none_or(|last| now.duration_since(last) >= Duration::from_millis(50))
        {
            self.trim(now, window, cx);
        }
        result
    }
}
