use super::*;
use std::collections::{HashMap, HashSet};
use twilight_core::twilight_db::{manual_members::Members, playlist_batch};

#[derive(Default)]
pub(super) struct Browsing {
    saved: HashMap<String, (String, String, usize, gpui::Point<gpui::Pixels>)>,
    pub scroll: gpui::ScrollHandle,
    restore: Option<gpui::Point<gpui::Pixels>>,
}

#[derive(Default)]
pub(super) struct Batch {
    pub active: bool,
    pub picked: HashSet<String>,
    anchor: Option<String>,
    confirm: bool,
    focus: Option<gpui::FocusHandle>,
}

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Add,
    Move,
    Next,
    Queue,
    Remove,
}

impl Detail {
    pub(super) fn remember(&mut self) {
        if let Some(id) = self.id.take() {
            let position = self
                .browsing
                .restore
                .unwrap_or_else(|| self.browsing.scroll.offset());
            self.browsing.saved.insert(
                id,
                (self.query.clone(), self.sort.clone(), self.offset, position),
            );
        }
        self.batch = Batch::default();
    }

    pub(super) fn restore_browse(&mut self, id: &str) {
        let (query, sort, offset, pos) = self
            .browsing
            .saved
            .get(id)
            .cloned()
            .unwrap_or_else(|| (String::new(), "playlist".into(), 0, Default::default()));
        self.query = query;
        self.sort = sort;
        self.offset = offset;
        self.browsing.scroll = gpui::ScrollHandle::new();
        self.browsing.restore = Some(pos);
    }

    pub(super) fn sync_browse(&mut self) {
        if let Some(offset) = self.browsing.restore.take() {
            self.browsing.scroll.set_offset(offset);
        }
        if self.batch.active {
            let keys: HashSet<_> = self.keys().map(str::to_owned).collect();
            let previous = self.batch.picked.len();
            self.batch.picked.retain(|id| keys.contains(id));
            if self.batch.picked.len() != previous {
                self.batch.confirm = false;
            }
            if self
                .batch
                .anchor
                .as_ref()
                .is_some_and(|id| !keys.contains(id))
            {
                self.batch.anchor = None;
            }
        }
    }

    fn keys(&self) -> impl Iterator<Item = &str> {
        list(&self.page["keys"]).iter().filter_map(Value::as_str)
    }

    pub(super) fn reset_page(&mut self, offset: usize) {
        self.offset = offset;
        self.browsing.restore = Some(Default::default());
        self.batch.confirm = false;
    }

    pub(super) fn toggle_entry(&mut self, id: &str, shift: bool, cx: &mut Context<Self>) {
        self.batch.active = true;
        self.batch.confirm = false;
        if shift && let Some(anchor) = self.batch.anchor.as_ref() {
            let keys: Vec<_> = self.keys().collect();
            if let (Some(i), Some(j)) = (
                keys.iter().position(|k| *k == anchor),
                keys.iter().position(|k| *k == id),
            ) {
                let range = keys[i.min(j)..=i.max(j)]
                    .iter()
                    .map(|v| v.to_string())
                    .collect::<Vec<_>>();
                self.batch.picked.extend(range);
                cx.notify();
                return;
            }
        }
        if !self.batch.picked.remove(id) {
            self.batch.picked.insert(id.to_owned());
        }
        self.batch.anchor = Some(id.to_owned());
        cx.notify();
    }

    fn select_all(&mut self, invert: bool, cx: &mut Context<Self>) {
        self.batch.active = true;
        self.batch.confirm = false;
        self.batch.anchor = None;
        self.batch.picked = self
            .keys()
            .filter(|k| !invert || !self.batch.picked.contains(*k))
            .map(str::to_owned)
            .collect();
        cx.notify();
    }

    pub fn batch_finished(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.id.as_deref() == Some(id) {
            self.batch = Batch::default();
            self.load(false, cx);
            cx.notify();
        }
    }

    fn submit_batch(&mut self, action: Action, cx: &mut Context<Self>) {
        if self.pending || self.page["query"] != self.query || self.page["sort"] != self.sort {
            return;
        }
        let (Some(svc), Some(id), Some(version)) = (
            self.svc.clone(),
            self.id.clone(),
            self.page["playlistRevision"].as_i64(),
        ) else {
            return;
        };
        let keys: Vec<String> = self
            .keys()
            .filter(|k| self.batch.picked.contains(*k))
            .map(str::to_owned)
            .collect();
        if keys.is_empty() {
            return;
        }
        let n = keys.len();
        let cancel = self.cancel.clone();
        let signal = self.signal.clone();
        self.batch.confirm = false;
        self.notice.clear();
        self.run(
            cx,
            async move {
                let rt = svc.runtime()?;
                let db = rt.app().db();
                if action == Action::Remove {
                    playlist_batch::remove_imported(db, &id, version, &keys)
                        .map_err(|e| e.to_string())?;
                    return Ok(Value::Null);
                }
                let members = Arc::new(
                    Members::capture_imported(db, &id, version, &keys)
                        .map_err(|e| e.to_string())?,
                );
                if cancel.load(Ordering::Acquire) {
                    return Err("操作已取消".into());
                }
                if matches!(action, Action::Add | Action::Move) {
                    signal(Signal::Pick(members, action == Action::Move, n));
                } else {
                    let count = members.tracks.len();
                    rt.enqueue_saved_members(members, action == Action::Next, cancel)
                        .await
                        .map_err(|e| e.to_string())?;
                    signal(Signal::Playing);
                    return Ok(count.into());
                }
                Ok(Value::Null)
            },
            move |s, value, cx| {
                if action == Action::Remove {
                    s.notice = format!("已从导入副本移除 {n} 首");
                    (s.signal)(Signal::Changed);
                    s.batch = Batch::default();
                    s.load(false, cx);
                } else if matches!(action, Action::Queue | Action::Next) {
                    s.batch = Batch::default();
                    let count = value.as_u64().unwrap_or(0) as usize;
                    s.notice = if action == Action::Next {
                        format!("已安排 {count} 首下一首播放")
                    } else {
                        format!("已将 {count} 首加入队列")
                    };
                    if count < n {
                        s.notice += &format!(" · 跳过 {} 首未匹配歌曲", n - count);
                    }
                }
            },
        );
    }

    pub(super) fn toolbar(&self, p: &BohrPalette, cx: &Context<Self>) -> AnyElement {
        let n = self.batch.picked.len();
        let ready = n > 0
            && !self.pending
            && self.page["query"] == self.query
            && self.page["sort"] == self.sort;
        let bar = row()
            .flex_wrap()
            .flex_shrink_0()
            .px(px(16.))
            .py(px(8.))
            .gap(px(8.))
            .bg(p.subtle_bg);
        if self.batch.confirm {
            return bar
                .child(label(format!("从导入副本移除 {n} 首？"), 14., p.fg, true))
                .child(button(
                    "batch-remove-confirm",
                    "确认移除",
                    true,
                    ready,
                    p,
                    cx,
                    |s, cx| s.submit_batch(Action::Remove, cx),
                ))
                .child(button(
                    "batch-remove-back",
                    "取消",
                    false,
                    true,
                    p,
                    cx,
                    |s, cx| {
                        s.batch.confirm = false;
                        cx.notify()
                    },
                ))
                .into_any_element();
        }
        let all = n > 0 && n == list(&self.page["keys"]).len();
        bar.child(label(format!("已选 {n} 首"), 14., p.fg, true))
            .child(button(
                "batch-all",
                if all { "取消全选" } else { "全选" },
                false,
                !self.pending,
                p,
                cx,
                move |s, cx| {
                    if all {
                        s.batch.picked.clear();
                        s.batch.anchor = None;
                        cx.notify()
                    } else {
                        s.select_all(false, cx)
                    }
                },
            ))
            .child(button(
                "batch-invert",
                "反选",
                false,
                !self.pending,
                p,
                cx,
                |s, cx| s.select_all(true, cx),
            ))
            .children(
                [
                    ("batch-add", "添加到歌单", Action::Add),
                    ("batch-move", "移动到歌单", Action::Move),
                    ("batch-queue", "加入队列", Action::Queue),
                    ("batch-next", "下一首播放", Action::Next),
                ]
                .into_iter()
                .map(|(key, title, action)| {
                    button(
                        key,
                        title,
                        action == Action::Add,
                        ready,
                        p,
                        cx,
                        move |s, cx| s.submit_batch(action, cx),
                    )
                }),
            )
            .child(button(
                "batch-remove",
                "移除",
                false,
                ready,
                p,
                cx,
                |s, cx| {
                    s.batch.confirm = true;
                    cx.notify()
                },
            ))
            .child(button(
                "batch-cancel",
                "完成",
                false,
                !self.pending,
                p,
                cx,
                |s, cx| {
                    s.batch = Batch::default();
                    cx.notify()
                },
            ))
            .into_any_element()
    }
    pub(super) fn focus_batch(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let focus = self.batch.focus.get_or_insert_with(|| cx.focus_handle());
        w.focus(focus, cx);
    }
    pub(super) fn focus_handle(&mut self, cx: &mut Context<Self>) -> gpui::FocusHandle {
        self.batch
            .focus
            .get_or_insert_with(|| cx.focus_handle())
            .clone()
    }
    pub(super) fn batch_key(&mut self, e: &KeyDownEvent, cx: &mut Context<Self>) {
        if self.pending || self.selected.is_object() {
            return;
        }
        if e.keystroke.modifiers.control && e.keystroke.key == "a" {
            self.select_all(false, cx);
        } else if self.batch.active && e.keystroke.key == "escape" {
            self.batch = Batch::default();
            cx.notify();
        } else {
            return;
        }
        cx.stop_propagation();
    }
}
