use gpui::{
    App, AppContext, Context, Entity, EntityId, ImageCache, ImageCacheError, ImageCacheItem, Pixels,
    RenderImage, Resource, Window,
};
use std::{
    collections::{HashMap, HashSet, hash_map},
    num::NonZeroU32,
    sync::Arc,
    time::{Duration, Instant},
};

const MAX_ENTRIES: usize = 256;
const MAX_DECODED_BYTES: usize = 128 * 1024 * 1024;
const RECENT_USE: Duration = Duration::from_millis(250);
const MAX_IN_FLIGHT: usize = 4;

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

struct Entry<T> {
    item: T,
    last_used: Instant,
    // None while loading, zero for a cached error.
    decoded_bytes: Option<usize>,
}

struct Images<T> {
    entries: HashMap<Key, Entry<T>>,
    in_flight: Vec<Key>,
    waiting_views: HashSet<EntityId>,
    decoded_bytes: usize,
}

impl<T> Images<T> {
    fn new() -> Self {
        Self {
            entries: HashMap::new(),
            in_flight: Vec::with_capacity(MAX_IN_FLIGHT),
            waiting_views: HashSet::new(),
            decoded_bytes: 0,
        }
    }

    fn request(
        &mut self,
        key: Key,
        view: EntityId,
        now: Instant,
        start: impl FnOnce() -> T,
    ) -> Option<&T> {
        let entry = match self.entries.entry(key) {
            hash_map::Entry::Occupied(entry) => entry.into_mut(),
            hash_map::Entry::Vacant(entry) => {
                // Slow remote fetches must leave at least one slot for local files.
                let limit = if matches!(entry.key().resource, Resource::Uri(_)) {
                    MAX_IN_FLIGHT - 1
                } else {
                    MAX_IN_FLIGHT
                };
                if self.in_flight.len() >= limit {
                    // Retry from the next layout's viewport, not a FIFO of old rows.
                    self.waiting_views.insert(view);
                    return None;
                }
                self.in_flight.push(entry.key().clone());
                entry.insert(Entry {
                    item: start(),
                    last_used: now,
                    decoded_bytes: None,
                })
            }
        };
        entry.last_used = now;
        Some(&entry.item)
    }

    fn finish(
        &mut self,
        now: Instant,
        size: impl Fn(&T) -> Option<usize>,
        wake: impl FnMut(EntityId),
    ) {
        // GPUI may coalesce notifications. Collect every published result, once.
        let before = self.in_flight.len();
        self.in_flight.retain(|key| {
            let entry = self.entries.get_mut(key).expect("in-flight cover");
            let Some(bytes) = size(&entry.item) else {
                return true;
            };
            entry.decoded_bytes = Some(bytes);
            self.decoded_bytes = self.decoded_bytes.saturating_add(bytes);
            // Even a slow decode gets a chance to paint before eviction.
            entry.last_used = now;
            false
        });
        if self.in_flight.len() < before {
            self.waiting_views.drain().for_each(wake);
        }
    }

    fn over_budget(&self) -> bool {
        self.entries.len() > MAX_ENTRIES || self.decoded_bytes > MAX_DECODED_BYTES
    }

    // Returns true when recently used covers still need a later trim.
    fn trim(&mut self, now: Instant, mut discard: impl FnMut(T)) -> bool {
        if !self.over_budget() {
            return false;
        }
        let mut inactive: Vec<_> = self
            .entries
            .iter()
            .filter(|(_, entry)| {
                entry.decoded_bytes.is_some() && now.duration_since(entry.last_used) >= RECENT_USE
            })
            .map(|(key, entry)| (entry.last_used, key.clone()))
            .collect();
        inactive.sort_unstable_by_key(|(last_used, _)| *last_used);
        for (_, key) in inactive {
            if !self.over_budget() {
                break;
            }
            if let Some(entry) = self.entries.remove(&key) {
                self.decoded_bytes -= entry.decoded_bytes.expect("completed cover");
                discard(entry.item);
            }
        }
        self.over_budget()
    }
}

pub(super) struct CoverCache {
    id: EntityId,
    images: Images<ImageCacheItem>,
    trim_scheduled: bool,
}

impl CoverCache {
    pub fn new(cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            cx.observe_self(Self::on_completion).detach();
            cx.on_release(|cache, cx| {
                for (_, entry) in cache.images.entries.drain() {
                    Self::discard(entry.item, cx);
                }
            })
            .detach();
            Self {
                id: cx.entity_id(),
                images: Images::new(),
                trim_scheduled: false,
            }
        })
    }

    fn discard(item: ImageCacheItem, cx: &mut App) {
        if let Some(Ok(image)) = item.get() {
            cx.drop_image(image, None);
        }
    }

    fn on_completion(&mut self, cx: &mut Context<Self>) {
        self.images.finish(
            Instant::now(),
            |item| {
                Some(item.get()?.map_or(0, |image| {
                    (0..image.frame_count())
                        .filter_map(|frame| image.as_bytes(frame).map(<[u8]>::len))
                        .sum()
                }))
            },
            |view| App::notify(cx, view),
        );
        self.trim(cx);
    }

    fn trim(&mut self, cx: &mut Context<Self>) {
        let over_budget = self.images.trim(Instant::now(), |item| Self::discard(item, cx));
        if over_budget && !self.trim_scheduled {
            // The last completion may also be the last event before the page goes idle.
            self.trim_scheduled = true;
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(RECENT_USE).await;
                let _ = this.update(cx, |cache, cx| {
                    cache.trim_scheduled = false;
                    cache.trim(cx);
                });
            })
            .detach();
        }
    }

    fn load_variant(
        &mut self,
        resource: &Resource,
        thumbnail_side: Option<NonZeroU32>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Result<Arc<RenderImage>, ImageCacheError>> {
        let view = window.current_view();
        let key = Key { resource: resource.clone(), thumbnail_side };
        let item = self.images.request(key, view, Instant::now(), || {
            let item = match thumbnail_side {
                Some(side) => ImageCacheItem::new_thumbnail(resource, side, cx),
                None => ImageCacheItem::new(resource, cx),
            };
            let _ = item.use_by(self.id);
            item
        })?;
        item.use_by(view)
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

    fn cover(id: usize) -> Key {
        Key {
            resource: Resource::Embedded(format!("cover-{id}.png").into()),
            thumbnail_side: NonZeroU32::new(128),
        }
    }

    #[test]
    fn scrolling_skips_stale_decodes_and_fills_the_stopped_viewport() {
        const FRAMES: usize = 60;
        const VISIBLE: usize = 24;
        const STRIDE: usize = 8;
        const BYTES: usize = 128 * 128 * 4;
        let view = EntityId::from(1u64);
        let mut images = Images::new();
        let mut eager = HashSet::new();
        let mut started = Vec::new();
        let mut now = Instant::now();
        let draw = |images: &mut Images<usize>, first, now, started: &mut Vec<usize>| {
            // Layout and paint both request the same covers.
            for _ in 0..2 {
                for id in first..first + VISIBLE {
                    let _ = images.request(cover(id), view, now, || {
                        started.push(id);
                        id
                    });
                }
            }
        };

        // A fixed throughput of one completion between consecutive scroll frames.
        for frame in 0..FRAMES {
            if frame > 0 {
                now += Duration::from_millis(16);
                let done = started[frame - 1];
                images.finish(now, |&id| (id == done).then_some(BYTES), |_| {});
            }
            let first = frame * STRIDE;
            eager.extend(first..first + VISIBLE); // Old policy: start every distinct key.
            draw(&mut images, first, now, &mut started);
            assert_eq!(images.in_flight.len(), MAX_IN_FLIGHT);
        }
        let scroll_starts = started.len();
        let completed = FRAMES - 1;
        assert_eq!((eager.len(), scroll_starts), (496, 63));
        assert_eq!((eager.len() - completed, images.in_flight.len()), (437, 4));

        // No more scroll events. Only a wake from the cache can request another batch.
        let last = (FRAMES - 1) * STRIDE;
        for _ in 0..=VISIBLE {
            let mut retry = false;
            images.finish(now, |_| Some(BYTES), |v| retry = v == view);
            if !retry {
                break;
            }
            draw(&mut images, last, now, &mut started);
        }
        assert!(images.in_flight.is_empty());
        for id in last..last + VISIBLE {
            assert_eq!(images.entries[&cover(id)].decoded_bytes, Some(BYTES));
        }
        assert!(started[scroll_starts..].iter().all(|&id| id >= last));
        assert_eq!((eager.len(), started.len()), (496, 86));
        assert_eq!(images.decoded_bytes, started.len() * BYTES);
    }

    #[test]
    fn remote_fetches_leave_a_local_slot_and_completion_wakes_each_waiter_once() {
        let mut images = Images::new();
        let now = Instant::now();
        let a = EntityId::from(1u64);
        let b = EntityId::from(2u64);
        let remote = |id| Key {
            resource: Resource::Uri(format!("https://example.org/{id}.png").into()),
            thumbnail_side: None,
        };
        for id in 0..MAX_IN_FLIGHT - 1 {
            images.request(remote(id), a, now, || id).unwrap();
        }
        assert!(images.request(remote(9), b, now, || panic!()).is_none());
        images.request(cover(3), a, now, || 3).unwrap();
        assert!(images.request(cover(3), b, now, || panic!()).is_some());
        for view in [a, a, b] {
            assert!(images.request(cover(4), view, now, || panic!()).is_none());
        }
        let mut wakes = Vec::new();
        images.finish(
            now,
            |&id| match id {
                0 => Some(0), // cached error
                1 => Some(128),
                _ => None,
            },
            |view| wakes.push(view),
        );
        assert_eq!(wakes.len(), 2);
        assert!(wakes.contains(&a) && wakes.contains(&b));
        assert_eq!(images.in_flight.len(), 2);
        assert_eq!(images.request(remote(0), a, now, || panic!()), Some(&0));
        images.request(cover(4), b, now, || 4).unwrap();
        images.finish(now, |_| Some(1), |_| panic!("duplicate wake"));
        assert_eq!(images.decoded_bytes, 131);
    }

    #[test]
    fn idle_trim_reclaims_excess_bytes_after_slow_decodes_without_another_request() {
        let mut images = Images::new();
        let now = Instant::now();
        let view = EntityId::from(1u64);
        for id in 0..3 {
            images.request(cover(id), view, now, || id).unwrap();
        }
        let done = now + RECENT_USE * 2;
        images.finish(done, |&id| (id < 2).then_some(MAX_DECODED_BYTES), |_| {});
        assert!(images.trim(done, |_| panic!("evicted before first paint")));
        let mut dropped = Vec::new();
        assert!(!images.trim(done + RECENT_USE, |id| dropped.push(id)));
        assert_eq!(dropped.len(), 1);
        assert!(images.entries.contains_key(&cover(2))); // still loading
        assert_eq!(images.decoded_bytes, MAX_DECODED_BYTES);
    }

    #[test]
    fn entry_limit_evicts_the_oldest_inactive_cached_error() {
        let mut images = Images::new();
        let now = Instant::now();
        let view = EntityId::from(1u64);
        for id in 0..=MAX_ENTRIES {
            let time = now + Duration::from_millis(id as u64);
            images.request(cover(id), view, time, || id).unwrap();
            images.finish(time, |_| Some(0), |_| {});
        }
        let later = now + Duration::from_secs(1);
        images.request(cover(0), view, later, || panic!()).unwrap();
        let mut dropped = Vec::new();
        assert!(!images.trim(later, |id| dropped.push(id)));
        assert_eq!(dropped, vec![1]);
        assert_eq!(images.entries.len(), MAX_ENTRIES);
    }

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
