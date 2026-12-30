//! The Portable Core projects the complete session; UI caches only five display pages.
//! Track indices always retain their filtered browse.page meaning.
use super::*;
use gpui::{AnyElement, Window};
use std::rc::Rc;
use twilight_ui::BohrPalette;

#[derive(Clone, Default)]
pub(super) struct PartView {
    pub enabled: bool,
    pages: BTreeMap<usize, Vec<PartRow>>,
    tracks: BTreeMap<usize, Value>,
    grouped: BTreeSet<usize>,
    prefs: BTreeMap<String, Value>,
    pending: BTreeSet<usize>,
    failed: BTreeSet<usize>,
    total: usize,
    revision: u64,
    refocus: Option<String>,
}
#[derive(Clone)]
pub(super) enum PartRow {
    Track {
        index: usize,
        track: Value,
        grouped: bool,
    },
    Group {
        id: String,
        title: String,
        count: usize,
        expanded: bool,
        playing: bool,
        representative: Value,
    },
    Pager {
        id: String,
        title: String,
        page: usize,
        pages: usize,
        total: usize,
    },
}
impl PartRow {
    fn parse(row: &Value) -> Option<Self> {
        let text = |v: &Value, k: &str| v[k].as_str().unwrap_or_default().to_owned();
        let number = |v: &Value, k: &str| v[k].as_u64().unwrap_or(0) as usize;
        let group = &row["group"];
        match row["kind"].as_str()? {
            "track" => Some(Self::Track {
                index: number(row, "index"),
                track: row["track"].clone(),
                grouped: row["grouped"] == true,
            }),
            "group" => Some(Self::Group {
                id: text(group, "id"),
                title: text(group, "title"),
                count: number(group, "count"),
                expanded: row["expanded"] == true,
                playing: group["playing"] == true,
                representative: group["representative"].clone(),
            }),
            "pager" => Some(Self::Pager {
                id: text(group, "id"),
                title: text(group, "title"),
                page: number(row, "page"),
                pages: number(row, "pageCount"),
                total: number(group, "total"),
            }),
            _ => None,
        }
    }
}
impl PartView {
    pub(super) fn reset_requests(&mut self) {
        self.failed.clear();
        self.pending.clear();
    }
    pub(super) fn preferences(&self) -> Value {
        json!(self.prefs)
    }
    pub(super) fn inherit_preferences(&mut self, previous: &Self) {
        self.prefs.clone_from(&previous.prefs);
    }
    pub fn observed(&self) -> Value {
        json!({"enabled":self.enabled,"rows":self.total,"pending":self.pending.len(),"grouped":self.grouped,"preferences":self.prefs})
    }
    pub fn clear(&mut self) {
        let enabled = self.enabled;
        let revision = self.revision.wrapping_add(1);
        *self = Self {
            enabled,
            revision,
            ..Default::default()
        };
    }
    pub fn len(&self, ordinary: usize) -> usize {
        if self.enabled { self.total } else { ordinary }
    }
    pub fn track(&self, index: usize) -> Option<&Value> {
        self.tracks.get(&index)
    }
    pub fn grouped(&self, index: usize) -> bool {
        self.grouped.contains(&index)
    }
    pub fn row(&self, index: usize) -> Option<PartRow> {
        self.pages
            .get(&(index / 200 * 200))?
            .get(index % 200)
            .cloned()
    }
    pub fn track_display(&self, index: usize) -> Option<usize> {
        self.pages.iter().find_map(|(offset, rows)| {
            rows.iter()
                .position(|r| matches!(r,PartRow::Track{index:i,..} if *i==index))
                .map(|n| offset + n)
        })
    }
    pub fn displayed_track_id(&self, id: &str) -> Option<usize> {
        self.pages.iter().find_map(|(offset, rows)| {
            rows.iter()
                .position(|r| matches!(r, PartRow::Track { track, .. } if track["id"].as_str() == Some(id)))
                .map(|index| offset + index)
        })
    }
    pub fn previous_is_part(&self, index: usize) -> bool {
        self.track_display(index)
            .and_then(|display| display.checked_sub(1))
            .and_then(|previous| self.row(previous))
            .is_some_and(|row| matches!(row, PartRow::Track { grouped: true, .. }))
    }
    pub(super) fn receive(&mut self, page: twilight_core::ProviderBrowseRows) {
        self.total = page.total_rows;
        self.pending.remove(&page.offset);
        self.failed.remove(&page.offset);
        if self.pages.len() >= 5 && !self.pages.contains_key(&page.offset) {
            if let Some(key) = self
                .pages
                .keys()
                .max_by_key(|key| key.abs_diff(page.offset))
                .copied()
            {
                self.pages.remove(&key);
            }
        }
        self.pages.insert(
            page.offset,
            page.rows.iter().filter_map(PartRow::parse).collect(),
        );
        self.tracks.clear();
        self.grouped.clear();
        for rows in self.pages.values() {
            for row in rows {
                if let PartRow::Track {
                    index,
                    track,
                    grouped,
                } = row
                {
                    self.tracks.insert(*index, track.clone());
                    if *grouped {
                        self.grouped.insert(*index);
                    }
                }
            }
        }
    }
}
impl Library {
    pub(super) fn fetch_parts(&mut self, offset: usize, cx: &mut Context<Self>) {
        let Some(d) = self.detail.as_mut() else {
            return;
        };
        if !d.parts.enabled {
            return;
        }
        let Some(lease) = d.scope.clone() else { return };
        let display = offset;
        let offset = display / 200 * 200;
        if d.parts.row(display).is_some()
            || d.parts.failed.contains(&offset)
            || !d.parts.pending.insert(offset)
        {
            return;
        }
        let revision = d.parts.revision;
        let order = d.order.clone();
        let groups = json!(d.parts.prefs);
        let cancel = self.query_cancel.clone();
        let flag = cancel.clone();
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            lease
                .rt
                .visible_browse_rows(&lease.scope, display, &order, &groups, &cancel)
                .await
        });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |s, cx| {
                if flag.load(Ordering::Acquire) {
                    return;
                }
                let Some(d) = s.detail.as_mut().filter(|d| d.parts.revision == revision) else {
                    return;
                };
                d.parts.pending.remove(&offset);
                match result {
                    Ok(Ok(page)) => {
                        d.receive_parts(page);
                    }
                    Ok(Err(e)) => {
                        d.parts.failed.insert(offset);
                        s.error = e.to_string();
                    }
                    Err(e) => {
                        d.parts.failed.insert(offset);
                        s.error = e.to_string();
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn change_parts(
        &mut self,
        id: String,
        expanded: bool,
        page: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let Some(d) = self.detail.as_mut() else {
            return;
        };
        let position = d
            .parts
            .pages
            .iter()
            .find_map(|(offset, rows)| {
                rows.iter()
                    .position(|r| matches!(r,PartRow::Group{id:group,..} if group==&id))
                    .map(|i| offset + i)
            })
            .unwrap_or(0);
        let refocus = page.is_some() || !expanded;
        let page = page.unwrap_or_else(|| {
            d.parts
                .prefs
                .get(&id)
                .and_then(|v| v["page"].as_u64())
                .unwrap_or(0) as usize
        });
        d.parts.refocus = refocus.then(|| id.clone());
        d.parts
            .prefs
            .insert(id, json!({"expanded":expanded,"page":page}));
        d.parts.revision = d.parts.revision.wrapping_add(1);
        d.parts.pages.clear();
        d.parts.tracks.clear();
        d.parts.grouped.clear();
        d.parts.pending.clear();
        d.parts.failed.clear();
        // Keep the affected group visible while the complete projection is rebuilt.
        d.list.scroll_to_reveal_item(position + 1);
        self.fetch_parts(position, cx);
        cx.notify();
    }
    pub(super) fn part_group(
        &self,
        r: PartRow,
        display: usize,
        p: &BohrPalette,
        _w: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use crate::streaming_components::parts;
        let Some(d) = &self.detail else {
            return gpui::div().into_any_element();
        };
        let row = match r {
            PartRow::Track { .. } => unreachable!(),
            PartRow::Group {
                id,
                title,
                count,
                expanded,
                playing,
                representative,
            } => {
                let cover = self.css_cover(&representative, twilight_core::ArtworkSize::Row);
                let artist = representative["artist"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                let group = id.clone();
                let refocus =
                    (d.parts.refocus.as_deref() == Some(id.as_str())).then_some(d.parts.revision);
                parts::Group {
                    id,
                    title,
                    count,
                    expanded,
                    playing,
                    cover,
                    artist,
                    dark: p.is_dark,
                    refocus,
                    toggle: Rc::new(cx.listener(move |s, _, _, cx| {
                        s.change_parts(group.clone(), !expanded, None, cx)
                    })),
                }
                .into_any_element()
            }
            PartRow::Pager {
                id,
                title,
                page,
                pages,
                total,
            } => {
                let change = id.clone();
                let collapse = id.clone();
                let view = cx.entity();
                parts::Pager {
                    id,
                    title,
                    page,
                    pages,
                    total,
                    filtered: !d.query.is_empty(),
                    change: Rc::new(move |page, _, cx| {
                        view.update(cx, |s, cx| {
                            s.change_parts(change.clone(), true, Some(page), cx)
                        })
                    }),
                    collapse: Rc::new(cx.listener(move |s, _, _, cx| {
                        s.change_parts(collapse.clone(), false, None, cx)
                    })),
                }
                .into_any_element()
            }
        };
        self.css_list_row(
            row,
            display == 0,
            display + 1 == d.parts.len(d.total),
            !self.shows_track_hearts(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn projection_retains_filtered_track_index_and_complete_group_size() {
        let mut state = PartView {
            enabled: true,
            ..Default::default()
        };
        state.receive(twilight_core::ProviderBrowseRows{offset:0,total_rows:4,filtered_total:411,loaded:411,complete:true,duration:10.,rows:vec![
            json!({"kind":"group","group":{"id":"g","title":"Show","count":410,"total":410,"playing":false,"representative":{"id":"first"}},"expanded":true}),
            json!({"kind":"track","index":400,"track":{"id":"p401","mediaPart":{"index":401}},"grouped":true}),
            json!({"kind":"track","index":410,"track":{"id":"single"},"grouped":false}),
            json!({"kind":"pager","group":{"id":"g","title":"Show","total":410},"page":20,"pageCount":21}),
        ]});
        assert_eq!(state.len(411), 4);
        assert_eq!(state.track(400).unwrap()["id"], "p401");
        assert!(state.grouped(400));
        assert!(!state.previous_is_part(400));
        assert!(state.previous_is_part(410));
        assert!(!state.grouped(410));
        assert!(matches!(
            state.row(3),
            Some(PartRow::Pager {
                page: 20,
                pages: 21,
                total: 410,
                ..
            })
        ));
        assert_eq!(state.track_display(400), Some(1));
        assert_eq!(state.displayed_track_id("p401"), Some(1));
        // A representative on a disclosure is not a visible track.
        assert_eq!(state.displayed_track_id("first"), None);
        assert_eq!(state.displayed_track_id("p402"), None);
        state.clear();
        assert_eq!(state.displayed_track_id("p401"), None);
    }
}
