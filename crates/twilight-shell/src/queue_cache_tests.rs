use super::*;

fn source() -> QueueRowsSource {
    QueueRowsSource {
        read: Arc::new(|_, _| panic!("a cache lookup must not invoke the reader")),
    }
}

fn queue(total: usize) -> QueueDrawerState {
    QueueDrawerState {
        queue_id: "queue-a".into(),
        revision: 1,
        total,
        ..Default::default()
    }
}

fn row(index: usize) -> QueueRowViewModel {
    QueueRowViewModel {
        index,
        queue_entry_id: format!("entry-{index}"),
        track_id: "duplicate".into(),
        title: "Same title".into(),
        artist: String::new(),
        cover_url: None,
        unavailable: false,
    }
}

fn finish(cache: &mut QueueCache, request: Request) -> bool {
    let rows = request.range.clone().map(row).collect();
    let result = index_rows(&request.range, rows);
    cache.complete(request, result)
}

fn ready(cache: &QueueCache, i: usize) -> Row {
    let Slot::Ready(row) = cache.slot(i) else {
        panic!("missing row {i}")
    };
    row
}

#[test]
fn one_row_viewport_coalesces_and_shares_hits() {
    let mut cache = QueueCache::new(&queue(1), &source());
    cache.show(0..1);
    let request = cache.next_request().unwrap();
    assert_eq!(request.range, 0..1);
    cache.show(0..1);
    assert!(cache.next_request().is_none());
    assert!(matches!(cache.slot(0), Slot::Loading));
    assert!(finish(&mut cache, request));
    let first = ready(&cache, 0);
    cache.show(0..1);
    assert!(Arc::ptr_eq(&first, &ready(&cache, 0)));
    assert!(cache.next_request().is_none());
}

#[test]
fn scroll_replaces_demand_prioritizes_visible_rows_and_bounds_cache() {
    for total in [1_000, 10_000] {
        let mut cache = QueueCache::new(&queue(total), &source());
        cache.show(500..507);
        let first = cache.next_request().unwrap();
        assert_eq!(first.range, 480..512);
        for i in (510..total - 10).step_by(10) {
            cache.show(i..i + 6);
            assert!(cache.next_request().is_none());
        }
        let end_page = page_start(total - 1);
        cache.show(end_page..end_page + 4);
        assert!(!finish(&mut cache, first));
        let last = cache.next_request().unwrap();
        assert_eq!(last.range, end_page..total);
        assert!(finish(&mut cache, last));
        let prefetch = cache.next_request().unwrap();
        assert_eq!(prefetch.range, end_page - PAGE_SIZE..end_page);
        assert!(!finish(&mut cache, prefetch));
        assert!(cache.next_request().is_none());
        for i in (8..total - 16).step_by(PAGE_SIZE) {
            cache.show(i..i + 7);
            if let Some(request) = cache.next_request() {
                assert!(finish(&mut cache, request));
            }
            assert_eq!(ready(&cache, i).index, i);
            assert!(cache.pages.len() <= MAX_PAGES);
        }
    }
}

#[test]
fn version_queue_total_and_refresh_fence_old_completions_even_after_undo() {
    let source = source();
    let original = queue(100);
    let mut cache = QueueCache::new(&original, &source);
    for changed in [
        QueueDrawerState {
            revision: 2,
            ..original.clone()
        },
        QueueDrawerState {
            queue_id: "queue-b".into(),
            ..original.clone()
        },
        QueueDrawerState {
            total: 0,
            ..original.clone()
        },
    ] {
        cache.show(0..5);
        let old = cache.next_request().unwrap();
        cache.bind(&changed, &source, false);
        cache.bind(&original, &source, false);
        cache.show(0..5);
        assert!(cache.next_request().is_none());
        assert!(!finish(&mut cache, old));
        assert!(matches!(cache.slot(0), Slot::Loading));
    }
    let old = cache.next_request().unwrap();
    cache.invalidate();
    assert!(!finish(&mut cache, old));
    assert!(cache.next_request().is_none());
    cache.show(0..5);
    let fresh = cache.next_request().unwrap();
    assert!(finish(&mut cache, fresh));
    cache.bind(
        &QueueDrawerState {
            queue_id: "b".into(),
            ..original
        },
        &source,
        true,
    );
    assert!(matches!(cache.slot(0), Slot::Loading));
}

#[test]
fn same_revision_artwork_rebind_discards_old_prefetch_and_reloads_visible_cover() {
    let queue = queue(64);
    let original = source();
    let mut cache = QueueCache::new(&queue, &original);
    cache.show(26..31);
    let first = cache.next_request().unwrap();
    finish(&mut cache, first);
    let old = cache.next_request().unwrap();
    cache.bind(&queue, &original.clone(), true);
    assert!(ready(&cache, 26).cover_url.is_none());
    // The playlist picker may own focus when the artwork generation changes.
    cache.bind(&queue, &source(), false);
    cache.show(26..31);
    assert!(matches!(cache.slot(26), Slot::Editing(_)));
    assert!(!finish(&mut cache, old));
    let next = cache.next_request().unwrap();
    assert_eq!(next.range, 0..32);
    let mut rows: Vec<_> = next.range.clone().map(row).collect();
    rows[26].cover_url = Some("cover.jpg".into());
    let result = index_rows(&next.range, rows);
    assert!(cache.complete(next, result));
    cache.show(26..31);
    assert_eq!(ready(&cache, 26).cover_url.as_deref(), Some("cover.jpg"));
}

#[test]
fn cross_page_edit_never_publishes_mixed_occurrences() {
    let mut queue = queue(64);
    let original = source();
    let mut cache = QueueCache::new(&queue, &original);
    cache.show(30..35);
    for _ in 0..2 {
        let request = cache.next_request().unwrap();
        finish(&mut cache, request);
    }
    queue.busy = true;
    cache.bind(&queue, &original, false);
    assert_eq!(ready(&cache, 31).queue_entry_id, "entry-31");
    queue.busy = false;
    queue.revision += 1;
    cache.bind(&queue, &source(), false);
    cache.show(30..35);
    for (from, to) in [(31, 32), (32, 31)] {
        let request = cache.next_request().unwrap();
        let mut rows: Vec<_> = request.range.clone().map(row).collect();
        rows[from - request.range.start].queue_entry_id = format!("entry-{to}");
        let result = index_rows(&request.range, rows);
        cache.complete(request, result);
        cache.show(30..35);
        if from == 31 {
            for i in 31..=32 {
                let Slot::Editing(old) = cache.slot(i) else {
                    panic!("mixed revisions")
                };
                assert_eq!(old.queue_entry_id, format!("entry-{i}"));
            }
        }
    }
    assert_eq!(ready(&cache, 31).queue_entry_id, "entry-32");
    assert_eq!(ready(&cache, 32).queue_entry_id, "entry-31");
}

#[test]
fn bad_positions_and_errors_stay_noninteractive_until_retry() {
    assert!(index_rows(&(4..6), vec![row(4)]).is_err());
    assert!(index_rows(&(4..6), vec![row(4), row(4)]).is_err());
    assert!(index_rows(&(4..6), vec![row(5), row(6)]).is_err());
    let mut cache = QueueCache::new(&queue(5), &source());
    cache.show(0..5);
    let request = cache.next_request().unwrap();
    assert!(cache.complete(request, Err("error".into())));
    cache.show(0..5);
    assert!(matches!(cache.slot(3), Slot::Error("error")));
    assert!(cache.next_request().is_none());
    cache.invalidate();
    cache.show(0..5);
    let request = cache.next_request().unwrap();
    assert!(finish(&mut cache, request));
    assert_eq!(ready(&cache, 3).queue_entry_id, "entry-3");
}
