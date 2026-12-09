//! Selection on the bounded StreamingSearch page, in the displayed row order.
use twilight_shell::hub_pages::StreamingPageModel;

pub(super) fn reset(m: &mut StreamingPageModel) {
    m.selected_track_ids.clear();
    m.search_status.selection_anchor = None;
}

pub(super) fn begin(m: &mut StreamingPageModel) {
    let context = (
        m.search_query.clone(),
        m.search_kind,
        m.search_source_filter.clone(),
    );
    if m.search_status.detail.is_some()
        || m.search_status.selection_context.as_ref() != Some(&context)
    {
        reset(m);
    }
    m.search_status.selection_context = Some(context);
}

pub(super) fn prune(m: &mut StreamingPageModel) {
    // A page change replaces the visible list, not the query. Vue's list watcher
    // retains IDs that still occur; the ordinal anchor is ignored with no selection.
    m.selected_track_ids
        .retain(|id| m.search_tracks.iter().any(|t| &t.id == id));
}

pub(super) fn toggle(m: &mut StreamingPageModel, index: usize) {
    let Some(track) = m.search_tracks.get(index) else {
        return;
    };
    if !m.selected_track_ids.remove(&track.id) {
        m.selected_track_ids.insert(track.id.clone());
    }
    m.search_status.selection_anchor = Some(index);
}

pub(super) fn click(
    m: &mut StreamingPageModel,
    row: usize,
    id: &str,
    count: usize,
    control: bool,
    shift: bool,
) -> bool {
    if m.search_loading
        || m.search_status.busy
        || m.search_tracks.get(row).is_none_or(|t| t.id != id)
    {
        return false;
    }
    let double = m.search_status.double_click_to_play;
    // StreamingSearch ignores click(detail>1). In double-click mode its dblclick
    // listener then calls the same selection handler once, using the new selection.
    if count != 1 && !(double && count == 2) {
        return false;
    }
    if shift
        && !m.selected_track_ids.is_empty()
        && let Some(anchor) = m.search_status.selection_anchor
    {
        let (first, last) = (
            anchor.min(row),
            anchor.max(row).min(m.search_tracks.len() - 1),
        );
        m.selected_track_ids = m.search_tracks[first..=last]
            .iter()
            .map(|t| t.id.clone())
            .collect();
    } else if control || !m.selected_track_ids.is_empty() {
        toggle(m, row);
    } else if !double || count == 2 {
        reset(m);
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use twilight_shell::hub_pages::StreamingTrackItem;
    fn tracks(ids: &[&str]) -> Vec<StreamingTrackItem> {
        ids.iter().map(|id|serde_json::from_value(serde_json::json!({"id":id,"title":id,"artist":"","album":"","durationSec":1,"explicit":false,"liked":false,"downloadable":false})).unwrap()).collect()
    }
    #[test]
    fn page_replacement_keeps_only_overlapping_ids_and_query_change_resets_anchor() {
        let mut m = StreamingPageModel {
            search_query: "query".into(),
            search_tracks: tracks(&["A", "B", "C"]),
            ..Default::default()
        };
        begin(&mut m);
        toggle(&mut m, 0);
        toggle(&mut m, 1);
        m.search_status.offset = 30;
        begin(&mut m);
        m.search_tracks = tracks(&["D", "A", "E"]);
        prune(&mut m);
        assert_eq!(
            m.selected_track_ids
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            ["A"]
        );
        assert!(!click(&mut m, 2, "E", 1, false, true));
        assert_eq!(
            m.selected_track_ids
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            ["A", "E"]
        );
        assert!(!click(&mut m, 0, "A", 1, true, false)); // stale index/key tuple must not select D.
        assert_eq!(m.selected_track_ids.len(), 2);
        m.search_query = "other".into();
        begin(&mut m);
        assert!(m.selected_track_ids.is_empty());
        assert!(m.search_status.selection_anchor.is_none());
        assert!(click(&mut m, 0, "D", 1, false, true)); // Single-click setting: Shift alone is ordinary activation.
    }
}
