use super::*;

pub(super) const SECTION: &str = "@settings-section";

pub(super) fn markers(
    id: &str,
    cx: &mut App,
) -> Rc<std::collections::BTreeMap<String, gpui::FocusHandle>> {
    let mut ids = vec![id, SECTION];
    if let Some(item) = DEFAULT_SETTINGS_SEARCH_ITEMS
        .iter()
        .find(|item| item.id == id)
    {
        ids.extend(item.disclosure_ids);
        ids.extend(item.fallback_id);
    }
    if id.starts_with("appearance-editor-") {
        ids.extend([
            "card-appearance",
            "liquid-glass",
            "background-editor",
            "appearance-workspace",
        ]);
    }
    Rc::new(
        ids.into_iter()
            .map(|id| (id.to_string(), cx.focus_handle().tab_stop(false)))
            .collect(),
    )
}

#[derive(Clone)]
pub struct SettingsAnchors {
    pub(super) flow:crate::presence_motion::FlowScope, pub(super) tier:u32,
    pub(super) state: gpui::Entity<SettingsScrollState>,
    pub(super) markers: Rc<std::collections::BTreeMap<String, gpui::FocusHandle>>,
    pub(super) flash: Option<String>,
    pub(super) primary: gpui::Hsla,
}
impl SettingsAnchors {
    pub fn disclosure(&self,key:&'static str,body:Option<gpui::AnyElement>)->gpui::AnyElement{crate::presence_motion::DisclosureSlot{key,body,tier:self.tier,scope:self.flow.clone()}.into_any_element()}
    pub fn following(&self,key:&str,body:impl IntoElement)->gpui::AnyElement{self.flow.wrap(key,body)}
    pub fn wrap(&self, id: &'static str, content: gpui::Div) -> gpui::Div {
        let state = self.state.clone();
        let mut content = content.relative();
        if let Some(marker) = self.markers.get(id) {
            content = content.track_focus(marker).tab_stop(false);
        }
        if self.flash.as_deref() == Some(id) {
            // Outset ring, as in SettingsPage.css: no added padding or sizing.
            content = content
                .bg(self.primary.opacity(0.07))
                .rounded(px(12.))
                .child(
                    div()
                        .absolute()
                        .top(px(-3.))
                        .bottom(px(-3.))
                        .left(px(-6.))
                        .right(px(-6.))
                        .rounded(px(14.))
                        .border(px(2.))
                        .border_color(self.primary.opacity(0.55)),
                );
        }
        content.child(
            gpui::canvas(
                move |bounds, _, cx| {
                    crate::audit::record(format!("settings-target-{id}"), vec![bounds], cx);
                    state.update(cx, |s, _| {
                        s.targets.insert(id.into(), bounds);
                    });
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0()
            .size_full(),
        )
    }
}

pub(super) fn centered_scroll(
    target: gpui::Bounds<Pixels>,
    section: gpui::Bounds<Pixels>,
    viewport: gpui::Bounds<Pixels>,
    old_y: Pixels,
    max: Pixels,
    inset: Pixels,
    section_only: bool,
) -> Pixels {
    let top = |y: Pixels| y - viewport.top() - old_y - inset;
    let space = if section_only {
        px(0.)
    } else {
        ((viewport.size.height - inset - target.size.height) / 2.).max(px(0.))
    };
    -((top(target.top()) - space)
        .max(top(section.top()))
        .max(px(0.))
        .min(max))
}

pub(super) fn after_frame(
    scroll: gpui::Entity<SettingsScrollState>,
    compact: bool,
    callback: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    window: &mut Window,
    cx: &mut App,
) {
    let locale = crate::locale::ActiveLocaleState::current(cx);
    let mut notify = None;
    let mut flash_revision = None;
    let changed = scroll.update(cx, |s, cx| {
        let Some(id) = s.pending.clone() else {
            return false;
        };
        let search = !s.markers.is_empty();
        let resolved =
            resolve_pending_target_for(&id, &s.targets, DEFAULT_SETTINGS_SEARCH_ITEMS, locale);
        let item = DEFAULT_SETTINGS_SEARCH_ITEMS.iter().find(|it| it.id == id);
        let (target, matched, reason) = if let Some(res) = resolved {
            (
                *res.bounds,
                res.resolved_id.to_string(),
                res.fallback_reason,
            )
        } else if search {
            let fallback = item
                .and_then(|it| {
                    it.disclosure_ids
                        .iter()
                        .rev()
                        .find(|id| s.targets.contains_key(**id))
                        .copied()
                })
                .unwrap_or(SECTION);
            let Some(bounds) = s.targets.get(fallback) else {
                return false;
            };
            (
                *bounds,
                fallback.to_string(),
                item.and_then(|it| it.fallback_reason),
            )
        } else {
            s.pending = None;
            return false;
        };
        let reason = reason.map(str::to_owned).or_else(|| {
            (search && id != matched).then(|| {
                let title = item.map(|it| it.title).unwrap_or(&id);
                if locale.is_en() {
                    format!("\"{title}\" requires enabling or configuring related features first. See the details here.")
                } else {
                    format!("“{title}”需要先启用或配置相关功能，请查看此处的说明。")
                }
            })
        });
        if reason.is_some() && reason != s.fallback_notice {
            // A notice above the category changes every downstream bound. Align after it lays out.
            s.fallback_notice = reason.clone();
            notify = reason;
            return true;
        }
        s.pending = None;
        if let Some(focus) = s.focus.get(&matched) {
            window.focus(focus, cx);
        } else if let Some(container) = s.markers.get(&matched) {
            window.focus(container, cx);
            window.focus_next(cx);
            if !container.contains_focused(window, cx) {
                window.focus(container, cx);
            }
        }
        let viewport = s.handle.bounds();
        let mut offset = s.handle.offset();
        if search {
            let section = s.targets.get(SECTION).copied().unwrap_or(target);
            offset.y = if id == SECTION {
                px(0.)
            } else {
                centered_scroll(
                    target,
                    section,
                    viewport,
                    offset.y,
                    s.handle.max_offset().y,
                    px(if compact { 124. } else { 24. }),
                    matched == SECTION,
                )
            };
            if matched != SECTION {
                s.flash = Some(matched);
                flash_revision = Some(s.revision);
            }
        } else {
            let inset = px(if compact { 116. } else { 16. });
            if target.top() < viewport.top() + inset
                || target.bottom() > viewport.bottom() - px(16.)
            {
                offset.y += viewport.top() + inset - target.top();
            }
        }
        s.handle.set_offset(offset);
        true
    });
    if let Some(reason) = notify
        && let Some(cb) = callback
    {
        cb(reason, window, cx);
    }
    if changed {
        window.refresh();
    }
    if let Some(revision) = flash_revision {
        window
            .spawn(cx, async move |cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(2200))
                    .await;
                let _ = cx.update(|w, cx| {
                    if scroll.read(cx).revision == revision {
                        scroll.update(cx, |s, _| s.flash = None);
                        w.refresh();
                    }
                });
            })
            .detach();
    }
}
