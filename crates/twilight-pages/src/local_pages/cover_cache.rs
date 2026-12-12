use gpui::{
    App, AppContext, Entity, ImageCache, ImageCacheError, ImageCacheItem, Pixels, RenderImage,
    Resource, Window,
};
use std::{
    collections::HashMap,
    num::NonZeroU32,
    sync::Arc,
    time::{Duration, Instant},
};

const MAX_ENTRIES: usize = 256;
const MAX_DECODED_BYTES: usize = 128 * 1024 * 1024;
const RECENT_USE: Duration = Duration::from_millis(250);

#[derive(Clone, Eq, Hash, PartialEq)]
struct Key {
    resource: Resource,
    thumbnail_side: Option<NonZeroU32>,
}

fn thumbnail_bucket(side: Pixels, scale: f32) -> Option<NonZeroU32> {
    const BUCKETS: [u32; 9] = [64, 96, 128, 192, 256, 384, 512, 768, 1024];
    let physical = (side.as_f32() * scale).ceil() as u32;
    let bucket = BUCKETS.into_iter().find(|&bucket| bucket >= physical).unwrap_or(1024);
    (physical > 0).then(|| NonZeroU32::new(bucket).unwrap())
}

struct Entry {
    item: ImageCacheItem,
    last_used: Instant,
    decoded_bytes: usize,
    accounted: bool,
}

#[derive(Default)]
pub(super) struct CoverCache {
    entries: HashMap<Key, Entry>,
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
            .filter(|(_, entry)| {
                !entry.item.is_loading() && now.duration_since(entry.last_used) >= RECENT_USE
            })
            .map(|(key, entry)| (entry.last_used, key.clone()))
            .collect();
        inactive.sort_unstable_by_key(|(last_used, _)| *last_used);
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
    fn load_variant(
        &mut self,
        resource: &Resource,
        thumbnail_side: Option<NonZeroU32>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Result<Arc<RenderImage>, ImageCacheError>> {
        let now = Instant::now();
        let key = Key { resource: resource.clone(), thumbnail_side };
        let entry = self
            .entries
            .entry(key)
            .or_insert_with(|| Entry {
                item: match thumbnail_side {
                    Some(side) => ImageCacheItem::new_thumbnail(resource, side, cx),
                    None => ImageCacheItem::new(resource, cx),
                },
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

impl ImageCache for CoverCache {
    fn load(
        &mut self,
        resource: &Resource,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Result<Arc<RenderImage>, ImageCacheError>> {
        self.load_variant(resource, None, window, cx)
    }

    fn load_thumbnail(
        &mut self,
        resource: &Resource,
        side: Pixels,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Result<Arc<RenderImage>, ImageCacheError>> {
        let bucket = thumbnail_bucket(side, window.scale_factor());
        self.load_variant(resource, bucket, window, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::px;

    #[test]
    fn cover_thumbnail_buckets_share_sizes_and_respect_window_scale() {
        let resource = Resource::Embedded("cover.png".into());
        let key = |side, scale| Key {
            resource: resource.clone(),
            thumbnail_side: thumbnail_bucket(px(side), scale),
        };
        assert!(key(50., 1.) == key(58., 1.));
        assert!(key(50., 1.) != key(50., 2.));
        assert!(key(58., 2.) == key(116., 1.));
        assert_eq!(key(128., 1.5).thumbnail_side.unwrap().get(), 192);
        assert_eq!(key(128.01, 1.5).thumbnail_side.unwrap().get(), 256);
        assert_eq!(key(640., 2.).thumbnail_side.unwrap().get(), 1024);
        assert!(key(0., 1.).thumbnail_side.is_none());
    }
}
