use super::*;
use gpui::{AnyElement, MouseButton, Role};
use twilight_core::BrowseSelection;
use twilight_ui::{BohrPalette, icons::prime_icon};

#[derive(Clone, Copy, PartialEq)]
enum Heart {
    Reading(u64),
    Ready(bool),
    Writing,
    Unavailable,
}
#[derive(Default)]
pub(super) struct Hearts {
    next: u64,
    slots: BTreeMap<String, Heart>,
}

fn member(provider: &str, t: &Value) -> Option<(String, Value)> {
    match provider {
        "bili" if t["source"] == "bili" => {
            let id = t["sourceTrackId"].as_str().or(t["id"].as_str())?;
            let video = id.strip_prefix("bili:").unwrap_or(id).split(':').next()?;
            if !video.starts_with("BV") {
                return None;
            }
            Some((video.into(), json!(id)))
        }
        "ncm" if !t["ncmSongId"].is_null() || t["source"] == "ncm" => {
            let id = t["sourceTrackId"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(|s| json!(s))
                .or_else(|| t.get("ncmSongId").filter(|v| !v.is_null()).cloned())?;
            Some((super::view::label(&id), id))
        }
        _ => None,
    }
}
fn shows(
    provider: &str,
    signed_and_capable: bool,
    main_recent: bool,
    ordinary_playlist: bool,
) -> bool {
    !main_recent
        && ((provider == "ncm" && signed_and_capable) || (provider == "bili" && ordinary_playlist))
}
impl Library {
    pub(super) fn shows_track_hearts(&self) -> bool {
        let Some(provider) = self
            .detail
            .as_ref()
            .and_then(|d| d.scope.as_ref())
            .map(|l| &l.scope.provider)
        else {
            return false;
        };
        let capable = self.active_provider_id().as_deref() == Some(provider)
            && self.active_supports("isTrackLiked")
            && self.active_supports("likeTrack");
        shows(
            provider,
            capable,
            self.main_recent,
            self.sections.songs.is_none()
                && self
                    .detail
                    .as_ref()
                    .is_some_and(|d| d.card["section"] != true),
        )
    }
    #[cfg(feature = "official-provider-tests")]
    pub(crate) fn observed_heart(&self, i: usize) -> Option<bool> {
        let d = self.detail.as_ref()?;
        let (key, _) = member(&d.scope.as_ref()?.scope.provider, d.row(i)?)?;
        match d.hearts.slots.get(&key)? {
            Heart::Ready(v) => Some(*v),
            _ => None,
        }
    }
    #[cfg(feature = "official-provider-tests")]
    pub(crate) fn observed_folder_count(&self, id: &str) -> Option<u64> {
        self.home
            .as_ref()?
            .playlists
            .iter()
            .find(|p| p["id"] == id)?["trackCount"]
            .as_u64()
    }
    fn read_heart(&mut self, key: String, id: Value, cx: &mut Context<Self>) {
        let Some(d) = self.detail.as_mut() else {
            return;
        };
        let Some(lease) = d.scope.clone() else { return };
        let ticket = d.hearts.next;
        d.hearts.next += 1;
        d.hearts.slots.insert(key.clone(), Heart::Reading(ticket));
        let flag = self.nav.clone();
        let cancel = flag.clone();
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            if flag.load(Ordering::Acquire) {
                return None;
            }
            lease
                .rt
                .plugin_manager()
                .invoke_provider(
                    &lease.scope.plugin,
                    &lease.scope.provider,
                    "isTrackLiked",
                    &[id],
                    None,
                )
                .await
                .ok()?
                .as_bool()
        });
        cx.spawn(async move |this, cx| {
            let value = job.await.ok().flatten();
            let _ = this.update(cx, |s, cx| {
                if let Some(d) = s.detail.as_mut()
                    && d.hearts.slots.get(&key) == Some(&Heart::Reading(ticket))
                    && !cancel.load(Ordering::Acquire)
                {
                    d.hearts
                        .slots
                        .insert(key, value.map(Heart::Ready).unwrap_or(Heart::Unavailable));
                    cx.notify();
                }
            });
        })
        .detach();
    }
    pub(super) fn row_heart(
        &mut self,
        i: usize,
        p: &BohrPalette,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let d = self.detail.as_ref()?;
        let provider = &d.scope.as_ref()?.scope.provider;
        let capable = self.active_provider_id().as_deref() == Some(provider)
            && self.active_supports("isTrackLiked")
            && self.active_supports("likeTrack");
        if !shows(
            provider,
            capable,
            self.main_recent,
            self.sections.songs.is_none() && d.card["section"] != true,
        ) {
            return None;
        }
        let bili = provider == "bili";
        let (key, id) = member(provider, d.row(i)?)?;
        // The Bilibili library only opens folders returned by the signed-in account.
        // An item supplied by that folder is already collected, as in useBilibiliFavorites.
        let state = if bili {
            Some(
                *self
                    .detail
                    .as_mut()?
                    .hearts
                    .slots
                    .entry(key.clone())
                    .or_insert(Heart::Ready(true)),
            )
        } else {
            d.hearts.slots.get(&key).copied()
        };
        if state.is_none() {
            self.read_heart(key, id, cx);
        }
        let state = state.unwrap_or(Heart::Reading(0));
        let liked = state == Heart::Ready(true);
        let waiting = matches!(state, Heart::Reading(_) | Heart::Writing);
        let label = if matches!(state, Heart::Unavailable) {
            "重试读取来源收藏状态"
        } else if waiting {
            "正在同步来源收藏"
        } else {
            match (bili, liked) {
                (true, true) => "在 Bilibili 取消收藏",
                (true, false) => "在 Bilibili 收藏",
                (false, true) => "在网易云取消喜欢",
                (false, false) => "在网易云喜欢",
            }
        };
        let color = if liked {
            if p.is_dark {
                gpui::rgb(0xfb923c).into()
            } else {
                gpui::rgb(0xc2410c).into()
            }
        } else {
            p.fg_muted
        };
        let soft: gpui::Hsla = if p.is_dark {
            gpui::rgba(0xfb923c1f).into()
        } else {
            gpui::rgba(0xc2410c17).into()
        };
        let b = super::view::row()
            .id(("stream-row-source-heart", i))
            .role(Role::Button)
            .aria_label(label)
            .aria_toggled(liked.into())
            .focusable()
            .tab_stop(!waiting)
            .justify_center()
            .size(px(32.))
            .rounded_full()
            .when(waiting, |v| v.opacity(0.55))
            .when(!waiting, |v| v.cursor_pointer().hover(move |s| s.bg(soft)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |s, _, _, cx| {
                cx.stop_propagation();
                s.press_heart(i, cx);
            }))
            .child(prime_icon(
                if waiting {
                    "spinner"
                } else if liked {
                    "heart-fill"
                } else {
                    "heart"
                },
                px(14.),
                color,
            ));
        Some(
            super::view::row()
                .w(px(44.))
                .justify_center()
                .child(super::view::audit(&format!("stream-row-like-{i}"), b))
                .into_any_element(),
        )
    }
    fn press_heart(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(d) = self.detail.as_ref() else {
            return;
        };
        let (Some(l), Some(t)) = (&d.scope, d.row(i)) else {
            return;
        };
        let Some((key, id)) = member(&l.scope.provider, t) else {
            return;
        };
        let state = d.hearts.slots.get(&key).copied();
        match state {
            Some(Heart::Ready(v)) => {
                let sel = BrowseSelection {
                    row: i,
                    track_id: t["id"].as_str().unwrap_or_default().into(),
                    order: d.order.clone(),
                    ranges: std::iter::once(i..i + 1).collect(),
                };
                self.write_source_like(l.scope.clone(), sel, !v, true, cx);
            }
            Some(Heart::Unavailable) => {
                self.read_heart(key, id, cx);
                cx.notify();
            }
            _ => (),
        }
    }
    pub(super) fn write_source_like(
        &mut self,
        scope: ProviderBrowse,
        selection: BrowseSelection,
        like: bool,
        inline: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(rt) = self.rt.clone() else { return };
        let mut before = BTreeMap::new();
        if let Some(d) = self.detail.as_mut() {
            for (start, rows) in &d.pages {
                for (offset, t) in rows.iter().enumerate() {
                    if selection
                        .ranges
                        .iter()
                        .any(|r| r.contains(&(start + offset)))
                        && let Some((key, _)) = member(&scope.provider, t)
                    {
                        before
                            .entry(key.clone())
                            .or_insert_with(|| d.hearts.slots.get(&key).copied());
                    }
                }
            }
            if before.values().any(|v| *v == Some(Heart::Writing)) {
                return;
            }
            for k in before.keys() {
                d.hearts.slots.insert(k.clone(), Heart::Writing);
            }
        }
        let cancel = self.commands.action.clone();
        let f = cancel.clone();
        let bili = scope.provider == "bili";
        let reload = inline && bili && !like;
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            rt.browse_provider_like(&scope, &selection, like, &cancel)
                .await
        });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |s, cx| {
                if f.load(Ordering::Acquire) {
                    return;
                }
                if let Some(d) = s.detail.as_mut() {
                    let success = matches!(&result, Ok(Ok(_)));
                    for (k, old) in before {
                        let status = if success {
                            Some(Heart::Ready(like))
                        } else {
                            old.filter(|v| matches!(v, Heart::Ready(_)))
                        };
                        if let Some(status) = status {
                            d.hearts.slots.insert(k, status);
                        } else {
                            d.hearts.slots.remove(&k);
                        }
                    }
                }
                match result {
                    Ok(Ok(msg)) => {
                        if bili {
                            s.shelf_dirty = true;
                        }
                        if reload && let Some(card) = s.detail.as_ref().map(|d| d.card.clone()) {
                            s.open_with(card, true, cx);
                        }
                        s.notice(msg, false, cx);
                    }
                    Ok(Err(e)) => s.notice(e.to_string(), true, cx),
                    Err(e) => s.notice(e.to_string(), true, cx),
                }
            });
        })
        .detach();
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{member, shows};
    #[test]
    fn only_real_source_actions() {
        assert!(!shows("qq", true, false, true));
        assert!(!shows("bili", true, false, false));
        assert!(shows("bili", false, false, true));
        assert!(!shows("ncm", true, true, true));
        assert!(shows("bili", true, false, true));
        assert!(shows("ncm", true, false, false));
        let row = |id| serde_json::json!({"source":"bili","id":id});
        let one = member("bili", &row("bili:BV1Qx411c7A1:8401")).unwrap();
        let two = member("bili", &row("bili:BV1Qx411c7A1:8402")).unwrap();
        assert_eq!(one.0, two.0);
        assert_ne!(one.1, two.1);
        assert!(member("ncm", &row("bili:BV1Qx411c7A1:8402")).is_none());
    }
}
