//! Retain the live browse lease and its last projection together. A scope ID alone
//! cannot keep a portable browse session alive.
use super::*;

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Key {
    pub(super) context: String,
    kind: &'static str,
    id: Value,
}

#[derive(Default)]
pub(super) struct Cache(VecDeque<Detail>);

impl Cache {
    pub fn clear(&mut self) {
        self.0.clear();
    }
    pub fn retain_context(&mut self, context: Option<&str>) {
        self.0.retain(|d| {
            d.key
                .as_ref()
                .is_some_and(|key| Some(key.context.as_str()) == context)
        });
    }
    pub fn take(&mut self, key: &Key) -> Option<Detail> {
        let i = self.0.iter().position(|d| d.key.as_ref() == Some(key))?;
        self.0.remove(i)
    }
    fn insert(&mut self, mut detail: Detail) {
        let Some(key) = &detail.key else { return };
        self.retain_context(Some(&key.context));
        self.take(key);
        detail.reset_requests();
        detail.selected = None;
        detail.selection = Default::default();
        self.0.push_back(detail);
        if self.0.len() > 3 {
            self.0.pop_front();
        }
    }
}

impl Detail {
    pub(super) fn reset_requests(&mut self) {
        self.pending.clear();
        self.failed.clear();
        self.parts.reset_requests();
        self.batch = Default::default();
        self.hearts = Default::default();
    }
    pub(super) fn progress(&self) -> Option<String> {
        self.more.then(|| {
            if self.count > self.loaded {
                format!("已加载 {} / {} 首", self.loaded, self.count)
            } else {
                format!("已加载 {} 首", self.loaded)
            }
        })
    }
    // Follow the visible occurrence when rows were inserted or removed nearby.
    // A repeated song is not necessarily the same playlist entry.
    pub(super) fn restore_position(&self, old: &Self) {
        let mut at = old.list.logical_scroll_top();
        if at.item_ix > 0 && !self.parts.enabled {
            let i = at.item_ix - 1;
            if let Some(track) = old.row(i) {
                let matching = |v: &Value| {
                    if !track["entryId"].is_null() {
                        v["entryId"] == track["entryId"]
                    } else {
                        v["source"] == track["source"] && v["id"] == track["id"]
                    }
                };
                if let Some(n) = self
                    .pages
                    .iter()
                    .flat_map(|(off, rows)| {
                        rows.iter()
                            .enumerate()
                            .filter_map(move |(n, v)| matching(v).then_some(off + n))
                    })
                    .min_by_key(|n| n.abs_diff(i))
                {
                    at.item_ix = n + 1;
                }
            }
        }
        at.item_ix = at.item_ix.min(self.parts.len(self.total));
        self.list.scroll_to(at);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(id: Value) -> Key {
        Key {
            context: "account-1".into(),
            id,
            kind: "playlist",
        }
    }
    fn playlist(id: Value) -> Detail {
        let mut detail = Detail::new(json!({"id":id}));
        detail.key = Some(key(id));
        detail
    }
    #[test]
    fn typed_ids_and_recency_survive_back_navigation() {
        let mut cache = Cache::default();
        for id in [json!(9), json!("9"), json!(2)] {
            cache.insert(playlist(id));
        }
        let mut played = cache.take(&key(json!(9))).unwrap();
        played.query = "sun".into();
        played.sort = "artist";
        played.desc = true;
        played.pending.insert(200);
        cache.insert(played);
        cache.insert(playlist(json!(5)));
        assert!(cache.take(&key(json!("9"))).is_none());
        let restored = cache.take(&key(json!(9))).unwrap();
        assert_eq!(
            (&*restored.query, restored.sort, restored.desc),
            ("sun", "artist", true)
        );
        assert!(restored.pending.is_empty());
        cache.retain_context(Some("account-2"));
        assert!(cache.0.is_empty());
    }
    #[test]
    fn refresh_follows_occurrence_and_keeps_pixel_offset() {
        let mut old = playlist(json!(1));
        old.total = 2005;
        old.refresh_list_len(0, old.total);
        let mut tracks = vec![Value::Null; 200];
        tracks[99] = json!({"id":"river:7","entryId":"later"});
        old.pages.insert(400, tracks.clone());
        old.list.scroll_to(gpui::ListOffset {
            item_ix: 500,
            offset_in_item: px(17.),
        });
        let mut new = playlist(json!(1));
        new.total = 2006;
        new.refresh_list_len(0, new.total);
        tracks.insert(99, json!({"id":"river:7","entryId":"earlier"}));
        new.pages.insert(400, tracks);
        new.restore_position(&old);
        assert_eq!(
            new.list.logical_scroll_top(),
            gpui::ListOffset {
                item_ix: 501,
                offset_in_item: px(17.)
            }
        );
    }
    #[test]
    fn continuation_is_never_a_selectable_track() {
        let mut d = playlist(json!(3));
        d.more = true;
        d.total = 73;
        d.loaded = 73;
        d.count = 73;
        assert_eq!(d.display_len(), 74);
        assert_eq!(d.total, 73);
        assert_eq!(d.progress().as_deref(), Some("已加载 73 首"));
        d.more = false;
        assert_eq!(d.display_len(), 73);
        assert!(d.progress().is_none());
    }
}

impl Library {
    pub(super) fn playlist_key(&self, card: &Value) -> Option<Key> {
        if self.main_recent
            || card["section"] == true
            || !(card["id"].is_string() || card["id"].is_number())
        {
            return None;
        }
        let kind = match self.sections.songs.as_ref() {
            None => "playlist",
            Some(twilight_core::NcmSongs::Liked(_)) => "liked",
            Some(twilight_core::NcmSongs::Ranking) => "ranking",
            _ => return None,
        };
        let context = match &self.external {
            Some(src) => src.playlist_cache_context()?,
            None => self.home.as_ref()?.playlist_cache_context()?,
        };
        Some(Key {
            context,
            kind,
            id: card["id"].clone(),
        })
    }
    pub(super) fn keep_detail(&mut self) {
        if let Some(d) = self.detail.take()
            && d.scope.is_some()
            && !self.shelf_dirty
            && (d.total != 0 || d.pending.is_empty())
        {
            self.detail_cache.insert(d);
        }
    }
}
