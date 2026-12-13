use super::{
    LibraryRowsSource, LibrarySampleWindow, LibraryTrackItem, LocalPagesAction, LocalPagesActions,
    RowsReadError,
};
use gpui::{App, EntityId, Window};
use std::{cell::RefCell, collections::VecDeque, ops::Range, rc::Rc, sync::Arc};

const CACHED_RANGES: usize = 4;
const ROW_BATCH: usize = 64;
type TrackRow = (usize, Arc<LibraryTrackItem>);

struct PendingCover {
    index: usize,
    handle: String,
    checked: Option<u64>,
}

struct Page {
    range: Range<usize>,
    rows: Vec<Option<Arc<LibraryTrackItem>>>,
    sample: Option<LibrarySampleWindow>,
    error: Option<RowsReadError>,
    pending: Vec<PendingCover>,
}

impl Page {
    fn loaded(
        range: Range<usize>,
        rows: Vec<(usize, LibraryTrackItem)>,
        sample: Option<LibrarySampleWindow>,
    ) -> Self {
        let mut indexed = vec![None; range.len()];
        let mut pending = Vec::new();
        for (index, mut row) in rows {
            if !range.contains(&index) {
                continue;
            }
            if let Some(handle) = row
                .cover_url
                .take_if(|s| s.starts_with("twilight-media://image/native-"))
            {
                pending.push(PendingCover {
                    index,
                    handle,
                    checked: None,
                });
            }
            indexed[index - range.start] = Some(Arc::new(row));
        }
        Self {
            range,
            rows: indexed,
            sample,
            error: None,
            pending,
        }
    }

    // Only an actual provider handle can become ready. An absent local cover
    // stays absent until the row source changes, regardless of broker traffic.
    fn resolve_visible(
        &mut self,
        visible: &Range<usize>,
        revision: u64,
        mut lookup: impl FnMut(&str) -> Option<Arc<str>>,
    ) {
        self.pending.retain_mut(|cover| {
            if !visible.contains(&cover.index) || cover.checked == Some(revision) {
                return true;
            }
            cover.checked = Some(revision);
            let Some(uri) = lookup(&cover.handle) else {
                return true;
            };
            if let Some(row) = &mut self.rows[cover.index - self.range.start] {
                Arc::make_mut(row).cover_url = Some(uri.to_string());
            }
            false
        });
    }
}

#[derive(Default)]
struct State {
    source: Option<LibraryRowsSource>,
    pages: VecDeque<Page>,
    sample: Option<LibrarySampleWindow>,
    loading: bool,
    wanted: Option<Range<usize>>,
    artwork: Option<Arc<twilight_core::ArtworkBroker>>,
}

#[derive(Clone, Default)]
pub(crate) struct RowCache(Rc<RefCell<State>>);

impl RowCache {
    pub fn sync_source(&self, source: Option<&LibraryRowsSource>) {
        let mut state = self.0.borrow_mut();
        let same = match (&state.source, source) {
            (Some(current), Some(source)) => Arc::ptr_eq(&current.read, &source.read),
            (None, None) => true,
            _ => false,
        };
        if !same {
            state.source = source.cloned();
            state.pages.clear();
            state.sample = None;
            state.wanted = None;
        }
    }

    pub fn sample(&self) -> Option<LibrarySampleWindow> {
        self.0.borrow().sample.clone()
    }

    /// Rows already loaded for `range`, without asking for any more.
    pub fn peek(&self, range: Range<usize>) -> Vec<Option<TrackRow>> {
        let state = self.0.borrow();
        range
            .map(|i| {
                state
                    .pages
                    .iter()
                    .find(|p| p.range.contains(&i))
                    .and_then(|p| p.rows[i - p.range.start].clone())
                    .map(|row| (i, row))
            })
            .collect()
    }

    pub fn set_artwork(&self, broker: Option<&Arc<twilight_core::ArtworkBroker>>) {
        self.0.borrow_mut().artwork = broker.cloned();
    }

    pub fn awaiting_artwork(&self) -> bool {
        self.0
            .borrow()
            .pages
            .iter()
            .any(|page| !page.pending.is_empty())
    }

    pub fn get(
        &self,
        source: &LibraryRowsSource,
        range: Range<usize>,
        owner: EntityId,
        actions: &LocalPagesActions,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<Vec<Option<TrackRow>>, RowsReadError> {
        if range.is_empty() {
            return Ok(Vec::new());
        }
        let mut state = self.0.borrow_mut();
        if !state
            .source
            .as_ref()
            .is_some_and(|active| Arc::ptr_eq(&active.read, &source.read))
        {
            return Ok(vec![None; range.len()]);
        }
        let batch = if source.read_render.is_some() {
            twilight_core::twilight_db::library::LIBRARY_PAGE_SIZE
        } else {
            ROW_BATCH
        };
        let aligned = range.start / batch * batch
            ..range
                .end
                .div_ceil(batch)
                .saturating_mul(batch)
                .min(source.total);
        if let Some(page_index) = state.pages.iter().position(|page| {
            if source.read_render.is_some() {
                page.range == aligned
            } else {
                page.range.start <= range.start && page.range.end >= range.end
            }
        }) {
            let mut page = state.pages.remove(page_index).expect("cached page");
            if !page.pending.is_empty()
                && let Some(art) = &state.artwork
            {
                page.resolve_visible(&range, art.revision(), |id| {
                    art.observe(id, twilight_core::ArtworkSize::Row)
                });
            }
            let result = if let Some(error) = &page.error {
                Err(error.clone())
            } else {
                if let Some(sample) = &page.sample
                    && state.sample.as_ref() != Some(sample)
                {
                    state.sample = Some(sample.clone());
                    if let Some(sample_slot) = &source.sample
                        && let Ok(mut published) = sample_slot.try_lock()
                    {
                        *published = sample.clone();
                    }
                    window.on_next_frame(move |_, cx| cx.notify(owner));
                }
                Ok(range
                    .map(|index| {
                        page.rows[index - page.range.start]
                            .clone()
                            .map(|row| (index, row))
                    })
                    .collect())
            };
            state.pages.push_front(page);
            // A uniform list can measure a row before asking for the viewport.
            // A cached viewport cancels that speculative request.
            state.wanted = None;
            return result;
        }

        self.request(&mut state, aligned, owner, actions, cx);
        Ok(vec![None; range.len()])
    }

    fn request(
        &self,
        state: &mut State,
        range: Range<usize>,
        owner: EntityId,
        actions: &LocalPagesActions,
        cx: &mut App,
    ) {
        if state.wanted.replace(range).is_none() && !state.loading {
            let cache = self.clone();
            let actions = actions.clone();
            cx.defer(move |cx| cache.load(owner, actions, cx));
        }
    }

    fn load(&self, owner: EntityId, actions: LocalPagesActions, cx: &mut App) {
        let (range, source) = {
            let mut state = self.0.borrow_mut();
            if state.loading {
                return;
            }
            let Some(range) = state.wanted.take() else {
                return;
            };
            let Some(source) = state.source.clone() else {
                return;
            };
            state.loading = true;
            (range, source)
        };
        let reader = source.clone();
        let requested = range.clone();
        let work = cx.background_executor().spawn(async move {
            let (rows, sample) = if let Some(read) = &reader.read_render {
                let (rows, sample) = read(requested.clone())?;
                (rows, Some(sample))
            } else {
                ((reader.read)(requested.clone())?, None)
            };
            Ok::<_, RowsReadError>(Page::loaded(requested, rows, sample))
        });
        let cache = Rc::downgrade(&self.0);
        cx.spawn(async move |cx| {
            let result = work.await;
            let Some(cache) = cache.upgrade() else { return };
            let mut state = cache.borrow_mut();
            state.loading = false;
            state.wanted = None;
            if state
                .source
                .as_ref()
                .is_some_and(|active| Arc::ptr_eq(&active.read, &source.read))
            {
                let page = match result {
                    Ok(page) => page,
                    Err(error) => {
                        match &error {
                            RowsReadError::Stale => {
                                actions.dispatch(&LocalPagesAction::RefreshStaleRows)
                            }
                            RowsReadError::Failed(message) => {
                                actions.dispatch(&LocalPagesAction::ReportError(message.clone()))
                            }
                        }
                        Page {
                            range,
                            rows: Vec::new(),
                            sample: None,
                            error: Some(error),
                            pending: Vec::new(),
                        }
                    }
                };
                state.pages.retain(|older| older.range != page.range);
                state.pages.push_front(page);
                state.pages.truncate(CACHED_RANGES);
            }
            drop(state);
            let _ = cx.update(|cx| cx.notify(owner));
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn artwork_updates_only_visible_grants_and_preserves_the_previous_frame() {
        let rows = [
            None,
            Some("twilight-media://image/native-one"),
            Some("file:///local.png"),
            Some("twilight-media://image/native-two"),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, cover)| {
            (
                64 + i,
                LibraryTrackItem {
                    cover_url: cover.map(str::to_owned),
                    ..Default::default()
                },
            )
        })
        .collect();
        let mut page = Page::loaded(64..68, rows, None);
        let previous = page.rows.clone();
        let mut calls = 0;
        for _ in 0..50 {
            page.resolve_visible(&(64..67), 0, |id| {
                assert!(id.ends_with("one"));
                calls += 1;
                None
            });
        }
        assert_eq!(calls, 1);
        page.resolve_visible(&(64..67), 1, |_| Some("file:///one.png".into()));
        page.resolve_visible(&(67..68), 1, |id| {
            assert!(id.ends_with("two"));
            Some("file:///two.png".into())
        });
        assert!(previous[1].as_ref().unwrap().cover_url.is_none());
        assert!(page.pending.is_empty());
        page.resolve_visible(&(64..68), 2, |_| panic!("no more pending covers"));
        let urls: Vec<_> = page
            .rows
            .iter()
            .map(|row| row.as_ref().unwrap().cover_url.as_deref())
            .collect();
        assert_eq!(
            urls,
            [
                None,
                Some("file:///one.png"),
                Some("file:///local.png"),
                Some("file:///two.png")
            ]
        );
    }
}
