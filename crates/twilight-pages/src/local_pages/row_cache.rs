use super::{
    LibraryRowsSource, LibrarySampleWindow, LibraryTrackItem, LocalPagesAction, LocalPagesActions,
    RowsReadError,
};
use gpui::{App, EntityId, Window};
use std::{cell::RefCell, collections::VecDeque, ops::Range, rc::Rc, sync::Arc};

const CACHED_RANGES: usize = 4;
const ROW_BATCH: usize = 64;
type TrackRow = (usize, Arc<LibraryTrackItem>);

struct Page {
    range: Range<usize>,
    rows: Vec<Option<Arc<LibraryTrackItem>>>,
    sample: Option<LibrarySampleWindow>,
    error: Option<RowsReadError>,
    artwork_revision: u64,
    has_missing_covers: bool,
}

#[derive(Default)]
struct State {
    source: Option<LibraryRowsSource>,
    pages: VecDeque<Page>,
    sample: Option<LibrarySampleWindow>,
    loading: bool,
    wanted: Option<Range<usize>>,
    artwork_revision: u64,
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

    pub fn set_artwork_revision(&self, revision: u64) {
        self.0.borrow_mut().artwork_revision = revision;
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
            let page = state.pages.remove(page_index).expect("cached page");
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
            let refresh =
                page.has_missing_covers && page.artwork_revision != state.artwork_revision;
            let refresh_range = page.range.clone();
            state.pages.push_front(page);
            // A uniform list can measure a row before asking for the viewport.
            // A cached viewport cancels that speculative request.
            state.wanted = None;
            if refresh {
                self.request(&mut state, refresh_range, owner, actions, cx);
            }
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
        let (range, source, artwork_revision) = {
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
            (range, source, state.artwork_revision)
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
            let mut indexed = vec![None; requested.len()];
            let mut has_missing_covers = false;
            for (index, row) in rows {
                if requested.contains(&index) {
                    has_missing_covers |= row.cover_url.is_none();
                    indexed[index - requested.start] = Some(Arc::new(row));
                }
            }
            Ok::<_, RowsReadError>((indexed, sample, has_missing_covers))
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
                    Ok((rows, sample, has_missing_covers)) => Page {
                        range,
                        rows,
                        sample,
                        error: None,
                        artwork_revision,
                        has_missing_covers,
                    },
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
                            artwork_revision,
                            has_missing_covers: false,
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
