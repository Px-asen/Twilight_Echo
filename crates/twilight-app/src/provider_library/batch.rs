//! Batch actions resolve the selected occurrences in the current browse order.
use super::*;
use std::ops::Range;
use twilight_core::{BrowseCommand, BrowseSelection};

pub(super) struct Removal {
    scope: ProviderBrowse,
    selection: BrowseSelection,
    pub pending: bool,
}

fn selected_occurrences(
    selection: &BrowseSelection,
    rows: Vec<Value>,
) -> Vec<(BrowseSelection, Value)> {
    selection
        .ranges
        .iter()
        .flat_map(Clone::clone)
        .zip(rows)
        .map(|(row, track)| {
            (
                BrowseSelection {
                    row,
                    track_id: track["id"].as_str().unwrap_or_default().to_owned(),
                    ranges: vec![row..row + 1],
                    order: selection.order.clone(),
                },
                track,
            )
        })
        .collect()
}

fn same_selection(scope: &ProviderBrowse, selection: &BrowseSelection, d: &Detail) -> bool {
    d.scope
        .as_ref()
        .is_some_and(|lease| lease.scope.id == scope.id)
        && d.order == selection.order
        && d.selection.ranges() == selection.ranges
}

#[derive(Default)]
pub(super) struct State {
    identity: Option<(String, Value, Vec<Range<usize>>)>,
    cancel: Option<Flag>,
    pub favorite: Option<bool>,
    pub failed: bool,
}
impl Drop for State {
    fn drop(&mut self) {
        if let Some(cancel) = &self.cancel {
            cancel.store(true, Ordering::Release);
        }
    }
}
impl Library {
    pub(super) fn batch_selection(&self) -> Option<(ProviderBrowse, BrowseSelection)> {
        let d = self.detail.as_ref()?;
        let lease = d.scope.as_ref()?;
        let ranges = d.selection.ranges().to_vec();
        let row = ranges.first()?.start;
        Some((
            lease.scope.clone(),
            BrowseSelection {
                row,
                track_id: d.row(row)?["id"].as_str()?.to_owned(),
                order: d.order.clone(),
                ranges,
            },
        ))
    }
    pub(super) fn refresh_batch_info(&mut self, cx: &mut Context<Self>) {
        let Some((scope, selection)) = self.batch_selection() else {
            if let Some(d) = &mut self.detail {
                if let Some(range) = d.selection.ranges().first() {
                    let row = range.start;
                    self.fetch(row, false, cx);
                } else {
                    d.batch = Default::default();
                }
            }
            return;
        };
        let identity = (
            scope.id.clone(),
            selection.order.clone(),
            selection.ranges.clone(),
        );
        let Some(d) = &mut self.detail else { return };
        if d.batch.identity.as_ref() == Some(&identity) {
            return;
        }
        let Some(rt) = self.rt.clone() else { return };
        let cancel = flag();
        d.batch = State {
            identity: Some(identity),
            cancel: Some(cancel.clone()),
            ..Default::default()
        };
        let pending = cancel.clone();
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            rt.browse_menu_info(&scope, &selection, &cancel).await
        });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |s, cx| {
                if pending.load(Ordering::Acquire) {
                    return;
                }
                if let Some(d) = &mut s.detail {
                    match result {
                        Ok(Ok(info)) => d.batch.favorite = Some(info.favorite),
                        _ => d.batch.failed = true,
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn invalidate_batch_info(&mut self) {
        if let Some(d) = &mut self.detail {
            d.batch = Default::default();
        }
    }
    pub(super) fn batch_favorite(&mut self, cx: &mut Context<Self>) {
        let Some(favorite) = self.detail.as_ref().and_then(|d| d.batch.favorite) else {
            self.invalidate_batch_info();
            self.refresh_batch_info(cx);
            cx.notify();
            return;
        };
        if let Some((scope, selection)) = self.batch_selection() {
            self.run(scope, selection, BrowseCommand::Favorite(!favorite), cx);
        }
    }
    pub(super) fn batch_remove(&mut self, w: &mut gpui::Window, cx: &mut Context<Self>) {
        if self.ncm_owned_detail() {
            self.ncm_batch(true, w, cx);
            return;
        }
        let Some((scope, selection)) = self.batch_selection() else {
            return;
        };
        self.commands.removal = Some(Removal {
            scope,
            selection,
            pending: false,
        });
        self.commands.focus(w, cx);
        cx.notify();
    }

    fn confirm_batch_remove(&mut self, cx: &mut Context<Self>) {
        let Some(request) = self.commands.removal.as_mut().filter(|r| !r.pending) else {
            return;
        };
        let Some(rt) = self.rt.clone() else { return };
        request.pending = true;
        let scope = request.scope.clone();
        let selection = request.selection.clone();
        let captured_scope = scope.clone();
        let captured_selection = selection.clone();
        let cancel = self.commands.action.clone();
        let pending = cancel.clone();
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            let rows = rt
                .collect_browse_tracks(&scope, &selection, &cancel)
                .await?;
            let total = rows.len();
            let mut removed = 0;
            let mut failures = Vec::new();
            for (one, track) in selected_occurrences(&selection, rows) {
                if cancel.load(Ordering::Acquire) {
                    break;
                }
                // The source's Remove action unfavorites the provider first. A
                // provider without likeTrack must not mutate app favorites.
                match rt.browse_provider_like(&scope, &one, false, &cancel).await {
                    Ok(_) => {
                        let db = rt.app().db().clone();
                        let flag = cancel.clone();
                        let saved = tokio::task::spawn_blocking(move || {
                            twilight_core::twilight_db::browse_actions::set_favorites(
                                &db,
                                std::iter::once(Ok(track)),
                                false,
                                &flag,
                            )
                        })
                        .await;
                        match saved {
                            Ok(Ok(())) => removed += 1,
                            Ok(Err(e)) => failures.push(e.to_string()),
                            Err(e) => failures.push(e.to_string()),
                        }
                    }
                    Err(e) => failures.push(e.to_string()),
                }
            }
            Ok::<_, twilight_core::CoreError>((removed, total, failures))
        });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |s, cx| {
                if pending.load(Ordering::Acquire) {
                    return;
                }
                s.commands.removal = None;
                match result {
                    Ok(Ok((removed, total, failures))) => {
                        let card = s.detail.as_mut().and_then(|d| {
                            if !same_selection(&captured_scope, &captured_selection, d) {
                                return None;
                            }
                            d.selection = Default::default();
                            d.batch = Default::default();
                            d.hearts = Default::default();
                            // Sections retain their original browse session;
                            // a real provider playlist is re-read after removal.
                            (removed > 0 && d.card["section"] != true).then(|| d.card.clone())
                        });
                        if removed > 0 {
                            s.shelf_dirty = true;
                        }
                        if let Some(card) = card {
                            s.open_with(card, true, cx);
                        }
                        let failed = failures.len();
                        let message = if failed == 0 {
                            format!("已删除 {removed} 首歌曲")
                        } else {
                            format!(
                                "已删除 {removed}/{total} 首；{failed} 首失败：{}",
                                failures.into_iter().take(3).collect::<Vec<_>>().join("；")
                            )
                        };
                        s.notice(message, failed > 0, cx);
                    }
                    Ok(Err(e)) => s.notice(e.to_string(), true, cx),
                    Err(e) => s.notice(e.to_string(), true, cx),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn batch_remove_overlay(
        &self,
        p: &twilight_ui::BohrPalette,
        w: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        use gpui::{div, point, prelude::*, *};
        use twilight_ui::{BohrButton, BohrButtonVariant};
        let request = self.commands.removal.as_ref()?;
        let count = request
            .selection
            .ranges
            .iter()
            .map(Range::len)
            .sum::<usize>();
        let busy = request.pending;
        let (focus, cancel_focus) = w
            .use_keyed_state("stream-batch-remove-focus", cx, |w, cx| {
                let focus = cx.focus_handle();
                let cancel = cx.focus_handle();
                w.focus(&cancel, cx);
                (focus, cancel)
            })
            .read(cx)
            .clone();
        let buttons = super::view::row()
            .justify_end()
            .gap(px(10.))
            .child(super::view::audit(
                "stream-remove-cancel",
                BohrButton::new("stream-remove-cancel", "取消")
                    .variant(BohrButtonVariant::Secondary)
                    .disabled(busy)
                    .track_focus(cancel_focus)
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.commands.removal = None;
                        cx.notify();
                    })),
            ))
            .child(super::view::audit(
                "stream-remove-confirm",
                BohrButton::new(
                    "stream-remove-confirm",
                    if busy { "移除中…" } else { "确定" },
                )
                .disabled(busy)
                .on_click(cx.listener(|s, _, _, cx| s.confirm_batch_remove(cx))),
            ));
        Some(
            deferred(
                anchored().position(point(px(0.), px(0.))).child(
                    div()
                        .id("stream-remove-scrim")
                        .relative()
                        .occlude()
                        .w(w.viewport_size().width)
                        .h(w.viewport_size().height)
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(p.fg.opacity(0.44))
                        .track_focus(&focus)
                        .on_key_down(cx.listener(move |s, e: &KeyDownEvent, w, cx| {
                            if e.keystroke.key == "escape" && !busy {
                                s.commands.removal = None;
                                w.prevent_default();
                                cx.stop_propagation();
                                cx.notify();
                            }
                        }))
                        .child(
                            super::view::col()
                                .relative()
                                .occlude()
                                .w(px(420.).min(w.viewport_size().width - px(48.)))
                                .p(px(22.))
                                .gap(px(18.))
                                .rounded(px(16.))
                                .bg(p.card_bg)
                                .border_1()
                                .border_color(p.card_border)
                                .child(super::view::ink(
                                    format!("确定删除所选 {count} 首歌曲？"),
                                    16.,
                                    p.fg,
                                    true,
                                ))
                                .child(super::view::ink(
                                    format!("{count} 首将取消收藏。此操作不可撤销。"),
                                    14.,
                                    p.fg_muted,
                                    false,
                                ))
                                .child(buttons),
                        ),
                ),
            )
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn removal_keeps_sparse_occurrences_and_sort_order() {
        let selected = BrowseSelection {
            row: 2,
            track_id: "a".into(),
            ranges: vec![2..4, 8..9],
            order: json!({"sort":"title","descending":true}),
        };
        let calls = selected_occurrences(
            &selected,
            vec![json!({"id":"a"}), json!({"id":"a"}), json!({"id":"b"})],
        );
        assert_eq!(
            calls.iter().map(|(s, _)| s.row).collect::<Vec<_>>(),
            vec![2, 3, 8]
        );
        assert_eq!(
            calls
                .iter()
                .map(|(s, _)| s.track_id.as_str())
                .collect::<Vec<_>>(),
            vec!["a", "a", "b"]
        );
        for (one, _) in calls {
            assert_eq!(one.ranges, vec![one.row..one.row + 1]);
            assert_eq!(one.order, selected.order);
        }
    }
}
