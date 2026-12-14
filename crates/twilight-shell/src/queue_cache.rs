//! One cache per mounted drawer. Only the background task calls the source.
use super::{PLAYBACK_QUEUE_OVERSCAN, QueueDrawerState, QueueRowViewModel, QueueRowsSource};
use gpui::Context;
use std::{collections::VecDeque, ops::Range, sync::Arc};

const PAGE_SIZE: usize = 32;
const MAX_PAGES: usize = 6;

type Row = Arc<QueueRowViewModel>;
type PageResult = Result<Vec<Row>, String>;

struct Page {
    start: usize,
    rows: PageResult,
}

struct Request {
    generation: u64,
    range: Range<usize>,
    editing: bool,
}

pub(super) enum Slot<'a> {
    Ready(Row),
    Editing(Row),
    Loading,
    Error(&'a str),
}

pub(super) struct QueueCache {
    queue_id: String,
    revision: u64,
    total: usize,
    source: QueueRowsSource,
    editing: bool,
    generation: u64,
    loading: bool,
    pages: VecDeque<Page>,
    visible: Range<usize>,
    retained: Vec<Row>,
}

impl QueueCache {
    pub(super) fn new(queue: &QueueDrawerState, source: &QueueRowsSource) -> Self {
        Self {
            queue_id: queue.queue_id.clone(),
            revision: queue.revision,
            total: queue.total,
            source: source.clone(),
            editing: queue.busy,
            generation: 0,
            loading: false,
            pages: VecDeque::new(),
            visible: 0..0,
            retained: Vec::new(),
        }
    }

    pub(super) fn bind(
        &mut self,
        queue: &QueueDrawerState,
        source: &QueueRowsSource,
        focused: bool,
    ) {
        let same_queue = self.queue_id == queue.queue_id;
        if !same_queue
            || self.revision != queue.revision
            || self.total != queue.total
            || !Arc::ptr_eq(&self.source.read, &source.read)
        {
            // An edit can commit before the busy frame is drawn. Keep the mounted
            // occurrences inert until the entire new viewport is ready.
            // A playlist dialog may still hold a return-focus handle while artwork reloads.
            let keep = same_queue
                && (self.editing || queue.busy || focused || self.revision == queue.revision);
            let retained = if keep {
                self.visible
                    .clone()
                    .filter_map(|i| match self.slot(i) {
                        Slot::Ready(row) | Slot::Editing(row) => Some(row),
                        _ => None,
                    })
                    .collect()
            } else {
                Vec::new()
            };
            self.invalidate();
            self.retained = retained;
            self.queue_id.clone_from(&queue.queue_id);
            self.revision = queue.revision;
            self.total = queue.total;
            self.source = source.clone();
        }
        self.editing = queue.busy;
    }

    pub(super) fn invalidate(&mut self) {
        // An old read still occupies the single worker slot. Its completion will
        // drain the latest demand, but cannot populate this generation (even A/B/A).
        self.generation = self.generation.wrapping_add(1);
        self.pages.clear();
        self.retained.clear();
        self.visible = 0..0;
    }

    fn show(&mut self, range: Range<usize>) {
        self.visible = range;
        for start in page_starts(&self.visible) {
            if let Some(index) = self.pages.iter().position(|page| page.start == start) {
                let page = self.pages.remove(index).unwrap();
                self.pages.push_front(page);
            }
        }
        // Never mix two revisions of one occurrence in a cross-page reorder.
        self.retained
            .retain(|row| self.visible.contains(&row.index));
        if !self.retained.is_empty() && page_starts(&self.visible).all(|s| self.page(s).is_some()) {
            self.retained.clear();
        }
    }

    fn page(&self, start: usize) -> Option<&Page> {
        self.pages.iter().find(|page| page.start == start)
    }

    pub(super) fn slot(&self, index: usize) -> Slot<'_> {
        if !self.retained.is_empty() {
            return self
                .retained
                .iter()
                .find(|row| row.index == index)
                .cloned()
                .map_or(Slot::Loading, Slot::Editing);
        }
        let start = page_start(index);
        match self.page(start).map(|page| &page.rows) {
            Some(Ok(rows)) => Slot::Ready(rows[index - start].clone()),
            Some(Err(error)) => Slot::Error(error),
            None => Slot::Loading,
        }
    }

    fn next_request(&mut self) -> Option<Request> {
        if self.loading || self.visible.is_empty() {
            return None;
        }
        let expanded = self.visible.start.saturating_sub(PLAYBACK_QUEUE_OVERSCAN)
            ..self
                .visible
                .end
                .saturating_add(PLAYBACK_QUEUE_OVERSCAN)
                .min(self.total);
        let start = page_starts(&self.visible)
            .chain(page_starts(&expanded))
            .find(|&start| self.page(start).is_none())?;
        self.loading = true;
        Some(Request {
            generation: self.generation,
            range: start..start.saturating_add(PAGE_SIZE).min(self.total),
            editing: self.editing,
        })
    }

    fn complete(&mut self, request: Request, rows: PageResult) -> bool {
        self.loading = false;
        if request.generation != self.generation {
            return false;
        }
        let start = request.range.start;
        let visible =
            request.range.start < self.visible.end && request.range.end > self.visible.start;
        self.pages.push_front(Page { start, rows });
        self.pages.truncate(MAX_PAGES);
        visible
    }

    pub(super) fn viewport(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        self.show(range);
        self.load(cx);
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let Some(request) = self.next_request() else {
            return;
        };
        let source = self.source.clone();
        let work = cx.background_executor().spawn(async move {
            let rows = (source.read)(request.range.clone(), request.editing)
                .and_then(|rows| index_rows(&request.range, rows));
            (request, rows)
        });
        cx.spawn(async move |cache, cx| {
            let (request, rows) = work.await;
            let _ = cache.update(cx, |cache, cx| {
                if cache.complete(request, rows) {
                    cx.notify();
                }
                cache.load(cx);
            });
        })
        .detach();
    }
}

fn page_start(index: usize) -> usize {
    index / PAGE_SIZE * PAGE_SIZE
}

fn page_starts(range: &Range<usize>) -> impl Iterator<Item = usize> {
    (page_start(range.start)..range.end).step_by(PAGE_SIZE)
}

fn index_rows(range: &Range<usize>, rows: Vec<QueueRowViewModel>) -> PageResult {
    // The production reader returns an ordered, contiguous slice of absolute positions.
    // A partial or shifted result must never make the next entry actionable in its place.
    if rows.iter().map(|row| row.index).ne(range.clone()) {
        return Err("Queue changed. Refresh to reload.".into());
    }
    Ok(rows.into_iter().map(Arc::new).collect())
}

#[cfg(test)]
#[path = "queue_cache_tests.rs"]
mod tests;
