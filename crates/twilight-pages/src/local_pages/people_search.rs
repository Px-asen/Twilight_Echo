//! Inline people/work search. Track search and network-provider results have different
//! identities and lifetimes; neither authors this panel's scope, cursor or selected ID.
mod css;
mod performance;
mod view;
use gpui::{prelude::*, *};
use serde_json::{Value, json};
use std::{
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use twilight_core::TwilightRuntime;
use twilight_ui::{ActiveLocaleState, ActiveThemeState, BohrSelect, SelectOption, UiLocale, l};

fn read_error(error: twilight_core::CoreError, locale: UiLocale) -> String {
    match error {
        twilight_core::CoreError::Db(twilight_core::twilight_db::DbError::InvalidArgument(
            message,
        ))
        | twilight_core::CoreError::Conflict(message) => message,
        other => {
            if locale.is_en() {
                format!("Failed to load people & works: {other}")
            } else {
                format!("读取人物与作品失败：{other}")
            }
        }
    }
}
fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}
fn txt<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or("")
}
fn label(kind: &str, locale: UiLocale) -> &'static str {
    match kind {
        "artist" => l(locale, "人物", "Person"),
        "work" => l(locale, "作品", "Work"),
        "performance" => l(locale, "演绎", "Performance"),
        "recording" => l(locale, "录音", "Recording"),
        "release" => l(locale, "具体发行", "Release"),
        "album_project" => l(locale, "专辑项目", "Album Project"),
        _ => l(locale, "资料", "Entry"),
    }
}
fn count(v: &Value) -> usize {
    v.as_u64().unwrap_or(0) as usize
}
fn detail_probe_is_stale(state: &Value, observed: &Value, stamp: &[i64], context: &str) -> bool {
    let current = &state["detail"]["token"];
    // A polling result belongs to the detail it observed, not a newer reload
    // or the reread following this view's own committed mutation.
    !observed.is_null()
        && current == observed
        && state["loading"] != true
        && state["saving"] != true
        && (current["contextKey"].as_str() != Some(context)
            || ["revision", "catalogRevision", "contentRevision", "metadataRevision"]
                .map(|key| current[key].as_i64().unwrap_or(-1)).as_slice() != stamp)
}

pub struct ExpansionChanged;
impl EventEmitter<ExpansionChanged> for Panel {}
pub struct Panel {
    inline_reference: bool,
    pub(super) host_scroll: ScrollHandle,
    scroll: ScrollHandle,
    reveal_card: bool,
    rt: Arc<TwilightRuntime>,
    pub query: String,
    pub scope: String,
    pub page: Value,
    pub error: String,
    pub loading: bool,
    pub selected: String,
    pub card: Value,
    pub card_error: String,
    revision: u64,
    card_revision: u64,
    open_select: Option<&'static str>,
    vm: Option<crate::view_session::ViewSession>,
    pub detail_frame: Value,
    personal: Option<(String, String, Entity<super::people_personal::Section>)>,
    reveal_editor: bool,
    detail_scope: String,
    role: String,
}
impl Panel {
    /// Paint the saved search body with private scroll/editor state and no queries.
    pub(super) fn detached(&self, host_scroll: ScrollHandle, cx: &mut App) -> Self {
        let scroll = ScrollHandle::new();
        scroll.set_offset(self.scroll.offset());
        let personal = self.personal.as_ref().map(|(id, kind, section)| {
            let copy = section.read(cx).detached();
            (id.clone(), kind.clone(), cx.new(|_| copy))
        });
        Self {
            inline_reference:self.inline_reference, host_scroll, scroll, reveal_card:false,
            rt:self.rt.clone(), query:self.query.clone(), scope:self.scope.clone(), page:self.page.clone(),
            error:self.error.clone(), loading:self.loading, selected:self.selected.clone(), card:self.card.clone(),
            card_error:self.card_error.clone(), revision:self.revision, card_revision:self.card_revision,
            open_select:None, vm:None, detail_frame:self.detail_frame.clone(), personal,
            reveal_editor:false, detail_scope:self.detail_scope.clone(), role:self.role.clone(),
        }
    }
    pub fn new(rt: Arc<TwilightRuntime>, q: String, cx: &mut Context<Self>) -> Self {
        let mut p = Self {
            inline_reference: false,
            scroll: ScrollHandle::new(),
            host_scroll: ScrollHandle::new(),
            reveal_card: false,
            rt,
            query: String::new(),
            scope: "library".into(),
            page: Value::Null,
            error: String::new(),
            loading: false,
            selected: String::new(),
            card: Value::Null,
            card_error: String::new(),
            revision: 0,
            card_revision: 0,
            open_select: None,
            vm: None,
            detail_frame: Value::Null,
            personal: None,
            reveal_editor: false,
            detail_scope: "library".into(),
            role: String::new(),
        };
        p.set_query(q, cx);
        p.watch(cx);
        p
    }
    /// A song credit carries an exact public reference; it must never become a name search.
    pub fn for_reference(
        rt: Arc<TwilightRuntime>,
        reference: Value,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::for_reference_in_scope(rt, reference, "track-info".into(), cx)
    }
    /// The reference, owner scope, and lifetime travel together. A local artist
    /// profile must not inherit the unrelated TrackInfo editor scope.
    pub fn for_reference_in_scope(
        rt: Arc<TwilightRuntime>,
        reference: Value,
        scope: String,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut p = Self::new(rt, String::new(), cx);
        p.inline_reference = true;
        p.detail_scope = scope.clone();
        p.scope = scope.clone();
        p.selected = reference.to_string();
        match crate::view_session::ViewSession::with(
            include_str!("../../assets/people-view.js"),
            "peopleAction",
            "peopleFrame",
        ) {
            Ok(vm) => {
                p.vm = Some(vm);
                p.detail_act("setContext", json!([null, reference, scope]), cx);
            }
            Err(e) => p.card_error = e,
        }
        p
    }
    pub fn attach_host_scroll(&mut self, scroll: ScrollHandle) {
        self.host_scroll = scroll;
    }
    fn watch(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(950))
                    .await;
                let probe = match weak.update(cx, |p, cx| {
                    if p.detail_frame["state"]["detail"]["token"]["expiresAt"]
                        .as_i64()
                        .is_some_and(|at| at <= now())
                    {
                        p.detail_act("clock", json!([]), cx);
                    }
                    (!p.loading && p.error.is_empty() && (!p.page.is_null() || p.inline_reference))
                        .then(|| {
                            (
                                p.rt.clone(),
                                p.revision,
                                if p.inline_reference {
                                    p.detail_frame["state"]["detail"]["token"].clone()
                                } else {
                                    p.page["token"].clone()
                                },
                                p.detail_frame["state"]["detail"]["token"].clone(),
                            )
                        })
                }) {
                    Ok(Some(v)) => v,
                    Ok(None) => continue,
                    Err(_) => return,
                };
                let (rt, generation, t, detail_token) = probe;
                let result =
                    gpui_tokio::Tokio::spawn(cx, async move { rt.people_search_stamp().await })
                        .await;
                if weak
                    .update(cx, |p, cx| {
                        if p.revision != generation {
                            return;
                        }
                        match result {
                            Ok(Ok((stamp, context))) => {
                                if p.inline_reference {
                                    if detail_probe_is_stale(
                                        &p.detail_frame["state"], &detail_token, &stamp, &context,
                                    )
                                    {
                                        p.invalidate_detail(false, cx);
                                    }
                                    return;
                                }
                                let before = [
                                    "revision",
                                    "catalogRevision",
                                    "contentRevision",
                                    "metadataRevision",
                                ]
                                .map(|k| t[k].as_i64().unwrap_or(-1));
                                if t["contextKey"].as_str() != Some(context.as_str()) {
                                    p.clear_card(cx);
                                    p.read(0, false, false, cx);
                                } else if before.as_slice() != stamp.as_slice() {
                                    if detail_probe_is_stale(
                                        &p.detail_frame["state"], &detail_token, &stamp, &context,
                                    )
                                    {
                                        p.invalidate_detail(false, cx);
                                    }
                                    p.read(count(&p.page["offset"]), false, true, cx);
                                }
                            }
                            Ok(Err(e)) => {
                                let locale = ActiveLocaleState::current(cx);
                                p.block(read_error(e, locale), cx);
                            }
                            Err(e) => p.block(e.to_string(), cx),
                        }
                    })
                    .is_err()
                {
                    return;
                }
            }
        })
        .detach();
    }
    fn block(&mut self, error: String, cx: &mut Context<Self>) {
        self.revision += 1;
        self.loading = false;
        self.page = Value::Null;
        self.error = error;
        if self.detail_frame["state"]["detail"]["token"]["expiresAt"]
            .as_i64()
            .is_some_and(|t| t <= now())
        {
            self.detail_act("clock", json!([]), cx);
        }
        if self.detail_frame["state"]["blocked"] != true {
            self.invalidate_detail(false, cx);
        }
        cx.notify();
    }
    fn clear_card(&mut self, cx: &mut Context<Self>) {
        if !self.selected.is_empty() {
            cx.emit(ExpansionChanged);
        }
        self.host_scroll.set_offset(gpui::Point::default());
        self.scroll.set_offset(gpui::Point::default());
        self.reveal_card = false;
        self.card_revision += 1;
        self.selected.clear();
        self.vm = None;
        self.personal = None;
        self.detail_frame = Value::Null;
        self.reveal_editor = false;
        self.card = Value::Null;
        self.card_error.clear();
        self.detail_scope = "library".into();
        self.role.clear();
    }
    pub fn set_query(&mut self, q: String, cx: &mut Context<Self>) {
        if self.query != q {
            self.query = q;
            self.clear_card(cx);
            self.revision += 1;
            let revision = self.revision;
            self.page = Value::Null;
            self.loading = true;
            self.error.clear();
            cx.spawn(async move |weak, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(180))
                    .await;
                let _ = weak.update(cx, |p, cx| {
                    if p.revision == revision {
                        p.read(0, false, false, cx)
                    }
                });
            })
            .detach();
            cx.notify();
        }
    }
    fn read(&mut self, offset: usize, fenced: bool, keep: bool, cx: &mut Context<Self>) {
        self.revision += 1;
        let generation = self.revision;
        self.error.clear();
        self.loading = true;
        let mut query = json!({"search":self.query,"scope":self.scope,"kinds":["artist","work","performance"],"offset":offset,"limit":10});
        if fenced {
            query["token"] = self.page["token"].clone();
        }
        if !keep {
            self.page = Value::Null;
        }
        let locale = ActiveLocaleState::current(cx);
        let rt = self.rt.clone();
        let run = gpui_tokio::Tokio::spawn(cx, async move {
            let mut page = rt.people_search(query.clone()).await?;
            let n = count(&page["total"]);
            if offset > 0 && offset >= n {
                query["offset"] = json!(n.saturating_sub(1) / 10 * 10);
                query["token"] = page["token"].clone();
                page = rt.people_search(query).await?;
            }
            Ok::<_, twilight_core::CoreError>(page)
        });
        cx.spawn(async move |weak, cx| {
            let r = run.await;
            let _ = weak.update(cx, |p, cx| {
                if p.revision != generation {
                    return;
                }
                match r {
                    Ok(Ok(page)) => {
                        p.loading = false;
                        p.page = page;

                        if let Some(at) = p.page["token"]["expiresAt"].as_i64() {
                            let delay = (at - now()).max(0) as u64;
                            cx.spawn(async move |weak, cx| {
                                cx.background_executor()
                                    .timer(Duration::from_millis(delay))
                                    .await;
                                let _ = weak.update(cx, |p, cx| {
                                    if p.revision == generation {
                                        p.block(
                                            l(
                                                locale,
                                                "资料缓存已到期，请重新读取",
                                                "Cached data expired; please reload",
                                            )
                                            .into(),
                                            cx,
                                        );
                                    }
                                });
                            })
                            .detach();
                        }
                    }
                    Ok(Err(e)) => p.block(read_error(e, locale), cx),
                    Err(e) => p.block(e.to_string(), cx),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn invalidate_detail(&mut self, epoch: bool, cx: &mut Context<Self>) {
        if self.vm.is_some() {
            self.detail_act("invalidate", json!([epoch]), cx);
        }
    }
    fn detail_act(&mut self, name: &str, args: Value, cx: &mut Context<Self>) {
        let Some(vm) = &self.vm else { return };
        let prev_editor = !self.detail_frame["state"]["editor"].is_null();
        let prev_delete = !self.detail_frame["state"]["deleteId"].is_null();
        let packet = match vm.call(name, args) {
            Ok(v) => v,
            Err(e) => {
                self.card_error = e;
                cx.notify();
                return;
            }
        };
        let s = &packet["state"];
        if (!prev_editor && !s["editor"].is_null()) || (!prev_delete && !s["deleteId"].is_null()) {
            self.reveal_editor = true;
        }
        self.detail_scope = txt(s, "scope").into();
        self.role = txt(s, "role").into();
        self.card_error = txt(s, "error").into();
        self.card = if s["detail"].is_null() {
            Value::Null
        } else {
            json!({"detail":s["detail"],"relations":s["relations"]})
        };
        let who = &s["detail"]["entity"];
        let id = txt(who, "id");
        let kind = txt(who, "kind");
        if matches!(kind, "artist" | "work") {
            if !self
                .personal
                .as_ref()
                .is_some_and(|(a, b, _)| a == id && b == kind)
            {
                let section = cx.new(|cx| {
                    super::people_personal::Section::new(
                        self.rt.clone(),
                        id.into(),
                        kind.into(),
                        cx,
                    )
                });
                self.personal = Some((id.into(), kind.into(), section));
            }
        } else {
            self.personal = None;
        }
        let generation = self.card_revision;
        for ev in packet["events"].as_array().into_iter().flatten() {
            let id = count(&ev["id"]);
            let op = txt(ev, "op").to_owned();
            let q = ev["q"].clone();
            let rt = self.rt.clone();
            let task =
                gpui_tokio::Tokio::spawn(cx, async move { rt.people_detail_op(op, q).await });
            cx.spawn(async move |wk, cx| {
                let result = task.await;
                let _ = wk.update(cx, |p, cx| {
                    if p.card_revision != generation {
                        return;
                    }
                    match result {
                        Ok(Ok(v)) => p.detail_act("resolve", json!([id, v]), cx),
                        Ok(Err(e)) => {
                            let stale = matches!(
                                e,
                                twilight_core::CoreError::Db(
                                    twilight_core::twilight_db::DbError::ExplorationChanged
                                )
                            );
                            let locale = ActiveLocaleState::current(cx);
                            p.detail_act("reject", json!([id, read_error(e, locale), stale]), cx);
                        }
                        Err(e) => p.detail_act("reject", json!([id, e.to_string()]), cx),
                    }
                });
            })
            .detach();
        }
        self.detail_frame = packet;
        cx.notify();
    }
    fn pick(&mut self, id: String, nested: bool, cx: &mut Context<Self>) {
        if nested {
            let row = self.card["relations"]["items"]
                .as_array()
                .and_then(|rows| rows.iter().find(|r| r["entity"]["id"] == id))
                .map(|r| r["entity"].clone());
            if let Some(entity) = row {
                self.reveal_card = true;
                self.detail_act("navigate", json!([entity]), cx)
            }
        } else {
            if self.selected == id && self.vm.is_some() {
                return;
            }
            self.clear_card(cx);
            self.reveal_card = true;
            self.selected = id.clone();
            cx.emit(ExpansionChanged);
            match crate::view_session::ViewSession::with(
                include_str!("../../assets/people-view.js"),
                "peopleAction",
                "peopleFrame",
            ) {
                Ok(vm) => {
                    self.vm = Some(vm);
                    self.detail_act("setContext", json!([id, null, "people"]), cx);
                }
                Err(e) => {
                    self.card_error = e;
                    cx.notify();
                }
            }
        }
    }
    fn select(&self, id: &'static str, cx: &mut Context<Self>) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let key = match id {
            "people-scope" => self.scope.as_str(),
            "people-card-scope" => self.detail_scope.as_str(),
            "people-picker-scope" => txt(&self.detail_frame["state"], "pickerScope"),
            _ => self.role.as_str(),
        };
        let opts = if id == "people-role" {
            super::exploration::EXPLORATION_ROLES
                .iter()
                .map(|(value, _)| {
                    SelectOption::new(
                        if *value == "all" { "" } else { *value },
                        super::exploration::exploration_role_label_for(value, locale),
                    )
                })
                .collect()
        } else if id == "people-picker-scope" {
            vec![
                SelectOption::new("library", l(locale, "实际入库录音", "Library Recordings")),
                SelectOption::new(
                    "catalog",
                    l(locale, "已缓存目录录音", "Cached Catalog Recordings"),
                ),
            ]
        } else if id == "people-card-scope" {
            vec![
                SelectOption::new("library", l(locale, "实际入库内容", "In Library")),
                SelectOption::new("catalog", l(locale, "已缓存外部目录", "Cached Catalog")),
            ]
        } else {
            vec![
                SelectOption::new("library", l(locale, "库内参与内容", "Library Only")),
                SelectOption::new(
                    "catalog",
                    l(locale, "含外部目录缓存", "Include Catalog Cache"),
                ),
            ]
        };
        let toggle = cx.entity().downgrade();
        let choose = toggle.clone();
        let outside = toggle.clone();
        div()
            .relative()
            .on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(id.into(), b, cx))
            .child(
                BohrSelect::new(id, key.to_string(), opts)
                    .css_semantic(
                        if id == "people-scope" {
                            css::Component::Search
                        } else {
                            css::Component::Panel
                        }
                        .semantic("select", &[]),
                    )
                    .css_full_style()
                    .inline_metrics(36., 13.)
                    .w(px(148.))
                    .disabled(id != "people-scope" && self.detail_frame["ready"] != true)
                    .open(self.open_select == Some(id))
                    .on_toggle(move |yes, _, cx| {
                        let _ = toggle.update(cx, |p, cx| {
                            p.open_select = yes.then_some(id);
                            cx.notify();
                        });
                    })
                    .on_menu_outside(move |_, _, cx| {
                        let _ = outside.update(cx, |p, cx| {
                            p.open_select = None;
                            cx.notify();
                        });
                    })
                    .on_select(move |value, _, cx| {
                        let _ = choose.update(cx, |p, cx| {
                            p.open_select = None;
                            match id {
                                "people-scope" => {
                                    if p.scope != value.as_ref() {
                                        p.scope = value.to_string();
                                        p.clear_card(cx);
                                        p.read(0, false, false, cx);
                                    }
                                }
                                "people-card-scope" => {
                                    p.detail_act("setScope", json!([value.as_ref()]), cx)
                                }
                                "people-picker-scope" => {
                                    p.detail_act("pickerScope", json!([value.as_ref()]), cx)
                                }
                                _ => p.detail_act("setRole", json!([value.as_ref()]), cx),
                            }
                            cx.notify();
                        });
                    }),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod validity_tests {
    use super::detail_probe_is_stale;
    use serde_json::{Value, json};
    fn token(revision: i64, at: i64) -> Value {
        json!({"revision":revision,"catalogRevision":2,"contentRevision":3,"metadataRevision":4,
            "contextKey":"catalog-context","asOf":at,"expiresAt":null})
    }
    fn detail(token: Value) -> Value {
        json!({"detail":{"token":token},"loading":false,"saving":false,
            "editor":{"title":"explicit draft","recordings":[{"id":"recording-a"}]}})
    }
    #[test]
    fn old_poll_cannot_withdraw_a_newly_reloaded_detail() {
        let observed = token(1, 100);
        let current = detail(token(2, 200));
        assert!(!detail_probe_is_stale(&current, &observed, &[1,2,3,4], "catalog-context"));
        assert!(!detail_probe_is_stale(&current, &observed, &[2,2,3,4], "catalog-context"));
    }
    #[test]
    fn owned_save_and_followup_read_are_not_revoked_by_the_search_watch() {
        let observed = token(1, 100);
        for phase in ["saving", "loading"] {
            let mut state = detail(observed.clone());
            state[phase] = json!(true);
            assert!(!detail_probe_is_stale(&state, &observed, &[2,2,3,4], "catalog-context"));
        }
    }
    #[test]
    fn unowned_revision_and_context_changes_still_revoke_the_observed_draft() {
        let observed = token(1, 100);
        let state = detail(observed.clone());
        assert!(detail_probe_is_stale(&state, &observed, &[2,2,3,4], "catalog-context"));
        assert!(detail_probe_is_stale(&state, &observed, &[1,2,3,4], "changed-context"));
        assert!(!detail_probe_is_stale(&state, &observed, &[1,2,3,4], "catalog-context"));
        assert_eq!(state["editor"]["title"], "explicit draft");
    }
}
#[derive(Clone)]
enum Action {
    Page(usize),
    Retry,
    Pick(String, bool),
    Close,
    View(&'static str, Value),
    Back,
    CardPage(usize),
}
impl Panel {
    fn button(
        &self,
        id: String,
        name: String,
        action: Action,
        enabled: bool,
        active: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.button_parts(id, name, None, action, enabled, active, cx)
    }
    fn button_parts(
        &self,
        id: String,
        name: String,
        suffix: Option<String>,
        action: Action,
        enabled: bool,
        active: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let h = cx.entity().downgrade();
        let component = match &action {
            Action::Page(_) | Action::Retry | Action::Close | Action::Pick(_, false) => {
                css::Component::Search
            }
            _ => css::Component::Panel,
        };
        let entity_link = matches!(&action, Action::Pick(_, true));
        let content = if let Some(suffix) = &suffix {
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(name.clone())
                .child(component.text("span", &[], suffix.clone()))
                .into_any_element()
        } else {
            div().child(name.clone()).into_any_element()
        };
        let full = if let Some(suffix) = suffix {
            format!("{name} {suffix}")
        } else {
            name
        };
        let locale = ActiveLocaleState::current(cx);
        let full = match &action {
            Action::View("addRecording", args) => {
                if locale.is_en() {
                    format!("Add recording {}", txt(&args[0], "id"))
                } else {
                    format!("加入录音 {}", txt(&args[0], "id"))
                }
            }
            Action::View("moveRecording", args) => {
                let idx = count(&args[0]) + 1;
                if locale.is_en() {
                    format!(
                        "{} recording {idx}",
                        if args[1].as_i64().unwrap_or_default() < 0 {
                            "Move up"
                        } else {
                            "Move down"
                        }
                    )
                } else {
                    format!(
                        "{}录音 {idx}",
                        if args[1].as_i64().unwrap_or_default() < 0 {
                            "上移"
                        } else {
                            "下移"
                        }
                    )
                }
            }
            Action::View("removeRecording", args) => {
                if locale.is_en() {
                    format!("Remove recording {}", count(&args[0]) + 1)
                } else {
                    format!("移除录音 {}", count(&args[0]) + 1)
                }
            }
            _ => full,
        };
        let aid = id.clone();
        let button = div()
            .on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(aid.clone(), b, cx))
            .id(SharedString::from(id))
            .role(Role::Button)
            .aria_label(full)
            .aria_selected(active)
            .aria_disabled(!enabled)
            .flex_shrink_0()
            .when(enabled, |e| {
                e.focusable()
                    .tab_stop(true)
                    .cursor_pointer()
                    .on_click(move |_, _, cx| {
                        let _ = h.update(cx, |p, cx| p.act(action.clone(), cx));
                    })
            })
            .child(content);
        let mut semantic =
            component.semantic("button", if entity_link { &["entity-link"] } else { &[] });
        semantic.state.disabled = !enabled;
        if matches!(component, css::Component::Search) {
            semantic = semantic.attribute("aria-pressed", if active { "true" } else { "false" });
        }
        css::button(button, semantic, None)
    }
    fn act(&mut self, a: Action, cx: &mut Context<Self>) {
        match a {
            Action::Page(o) => self.read(o, true, true, cx),
            Action::Retry => self.read(0, false, false, cx),
            Action::Pick(id, n) => self.pick(id, n, cx),
            Action::Close => self.clear_card(cx),
            Action::Back => self.detail_act("back", json!([]), cx),
            Action::View(name, args) => self.detail_act(name, args, cx),
            Action::CardPage(o) => self.detail_act("page", json!([o]), cx),
        }
        cx.notify();
    }
    fn pagination(&self, page: &Value, card: bool, cx: &mut Context<Self>) -> AnyElement {
        let offset = count(&page["offset"]);
        let total = count(&page["total"]);
        let n = if card { 12 } else { 10 };
        let end = offset + page["items"].as_array().map_or(0, Vec::len);
        let ready = if card {
            self.detail_frame["ready"] == true
        } else {
            !self.loading
        };
        let prefix = if card { "people-card" } else { "people" };
        let cmd = |o| {
            if card {
                Action::CardPage(o)
            } else {
                Action::Page(o)
            }
        };
        let locale = ActiveLocaleState::current(cx);
        let component = if card {
            css::Component::Panel
        } else {
            css::Component::Search
        };
        component
            .surface(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        self.button(
                            format!("{prefix}-prev"),
                            (if card {
                                l(locale, "上一页关系", "Prev Relations")
                            } else {
                                l(locale, "上一页", "Previous")
                            })
                            .into(),
                            cmd(offset.saturating_sub(n)),
                            offset > 0 && ready,
                            false,
                            cx,
                        ),
                    )
                    .child(component.text("span", &[], format!("{}–{} / {total}", offset + 1, end)))
                    .child(
                        self.button(
                            format!("{prefix}-next"),
                            (if card {
                                l(locale, "下一页关系", "Next Relations")
                            } else {
                                l(locale, "下一页", "Next")
                            })
                            .into(),
                            cmd(offset + n),
                            end < total && ready,
                            false,
                            cx,
                        ),
                    ),
                "nav",
                &[],
            )
            .into_any_element()
    }
}
