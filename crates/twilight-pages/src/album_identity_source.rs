//! Source component structure over the shared, receipt-checked review controller.
use super::*;
use crate::local_pages::artist_style as css;
use twilight_theme::native_style::Element as Node;
use gpui::{Element, Styled, Role, Toggled, ScrollAnchor, ScrollHandle};

const REVIEW: &str = "data-v-te-identity-review";
const HISTORY: &str = "data-v-te-identity-history";
const REFERENCES: &str = "data-v-te-identity-references";
const RATING: &str = "data-v-te-identity-rating-impact";
const PREFERENCE: &str = "data-v-te-identity-preference-impact";
fn node(marker: &str, tag: &str, classes: &[&str]) -> Node { Node::new(tag, classes).attribute(marker, "") }
fn wrap<E: Element + Styled>(e: E, marker: &str, tag: &str, classes: &[&str]) -> twilight_ui::native_style_scope::NativeStyleScope<E> {
    css::node(e, node(marker, tag, classes))
}
fn column() -> Div { div().flex().flex_col().min_w_0() }
fn line() -> Div { div().flex().flex_wrap().items_center().min_w_0() }
fn text(marker: &str, tag: &str, classes: &[&str], value: impl Into<String>) -> AnyElement {
    wrap(div().min_w_0().child(value.into()), marker, tag, classes).into_any_element()
}
struct Source<'p, 'a> { panel: &'p Panel<'a>, m: &'p ReleaseModel }
impl Source<'_, '_> {
    #[allow(clippy::too_many_arguments)]
    fn button(&self, marker: &str, key: &str, title: &str, action: ReleaseIntent, enabled: bool,
        pressed: Option<bool>, w: &mut Window, cx: &mut App) -> AnyElement {
        let id = self.panel.id(key);
        let focus = w.use_keyed_state(format!("{id}-focus"), cx, |_, cx| cx.focus_handle()).read(cx).clone().tab_stop(enabled);
        if enabled && let Some(order) = &self.panel.focus_order { order.borrow_mut().push(focus.clone()); }
        let e = &self.m.identity_editor;
        if enabled && matches!((e.focus_target.as_str(), key), ("read", "read-identity") | ("detach", "identity-detach-now") | ("history", "identity-history")) {
            w.use_keyed_state(format!("{id}-visit-{}-{}", self.m.generation, e.focus_serial), cx,
                |w, cx| { focus.focus(w, cx); true });
        }
        let mut semantic = node(marker, "button", &[]);
        semantic.state.disabled = !enabled;
        if let Some(pressed) = pressed { semantic = semantic.attribute("aria-pressed", if pressed { "true" } else { "false" }); }
        let send = self.panel.send.clone(); let generation = self.m.generation;
        let control = line().id(id.clone()).role(Role::Button).accessibility_id(id.clone()).aria_label(title.to_owned())
            .when_some(pressed, |d, p| d.aria_toggled(if p { Toggled::True } else { Toggled::False }))
            .child(title.to_owned()).when(enabled, |d| d.cursor_pointer().on_click(move |_, _, _|
                send(AlbumRatingIntent::Release(generation, action.clone()))));
        div().on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(id.clone(), b, cx))
            .child(css::control(control, semantic, focus)).into_any_element()
    }
    fn act(&self, marker: &str, key: &str, title: &str, action: IdentityIntent, enabled: bool, w: &mut Window, cx: &mut App) -> AnyElement {
        self.button(marker, key, title, ReleaseIntent::Identity(action), enabled, None, w, cx)
    }
    fn status(&self, marker: &str, key: &str, title: impl Into<String>, error: bool) -> AnyElement {
        wrap(div().id(self.panel.id(key)).role(if error { Role::Alert } else { Role::Status }).child(title.into()), marker, "p", &[]).into_any_element()
    }
    fn refs(&self, key: &str, refs: &[ExternalReference], w: &mut Window, cx: &mut App) -> AnyElement {
        let mut list = column();
        for (index, reference) in refs.iter().enumerate() {
            let mut item = line().child(text(REFERENCES, "span", &[], format!("{} · {}：", reference.provider, reference.id_type)));
            if let Some(url) = reference.public_url() {
                let id = self.panel.id(&format!("identity-ref-{key}-{index}"));
                let focus = w.use_keyed_state(format!("{id}-focus"), cx, |_, cx| cx.focus_handle()).read(cx).clone();
                if let Some(order) = &self.panel.focus_order { order.borrow_mut().push(focus.clone()); }
                let send = self.panel.send.clone(); let generation = self.m.generation; let value = reference.clone();
                item = item.child(css::control(div().id(id).role(Role::Link).aria_label(reference.value.clone()).cursor_pointer()
                    .child(reference.value.clone()).on_click(move |_, _, _| send(AlbumRatingIntent::Release(generation,
                        ReleaseIntent::Identity(IdentityIntent::OpenReference(value.clone()))))),
                    node(REFERENCES, "a", &[]).attribute("href", &url), focus));
            } else { item = item.child(text(REFERENCES, "span", &[], reference.value.clone())); }
            list = list.child(wrap(item, REFERENCES, "li", &[]));
        }
        css::node(list, node(REFERENCES, "ul", &["identity-references"]).attribute(REVIEW, "")).into_any_element()
    }
    fn impact(&self, rating: bool, impact: &Impact, enabled: bool, w: &mut Window, cx: &mut App) -> AnyElement {
        let marker = if rating { RATING } else { PREFERENCE };
        let prefix = if rating { "rating" } else { "pref" };
        let locale = ActiveLocaleState::current(cx);
        let own = value_label(rating, impact.current.as_ref(), locale);
        let target = value_label(rating, impact.target.as_ref(), locale);
        let mut block = column().child(wrap(div().font_weight(FontWeight::BOLD).child(if rating { "个人评分影响" } else { "喜欢与禁播影响" }), marker, "h5", &[]))
            .child(text(marker, "p", &[], if rating { format!("当前条目：{own} · 目标身份：{target}") }
                else { format!("{}：{own} · 目标偏好：{target}", if impact.related.is_empty() { "当前偏好" } else { "当前／关联条目偏好" }) }));
        if impact.conflict {
            block = block.child(text(marker, "p", &[], if rating { "两边评分不同，确认关联前请选择。所选结果将用于目标身份及其关联条目。" }
                else { "明确同一身份的条目有不同偏好，确认关联前请选择。所选结果用于目标身份及其关联条目。" }));
            let noun = if rating { "评分" } else { "偏好" };
            let mut options = vec![("current".to_owned(), format!("采用当前{noun}（{own}）"))];
            if !rating { for related in &impact.related {
                options.push((format!("related:{}", related.entity), format!("采用“{}”偏好（{}）", related.title, value_label(false, Some(&related.value), locale))));
            }}
            options.extend([("target".into(), format!("采用目标{noun}（{target}）")), ("clear".into(), format!("清除目标{noun}"))]);
            let selected = if rating { &self.m.identity_editor.choices.rating } else { &self.m.identity_editor.choices.preference };
            let mut choices = line().id(self.panel.id(&format!("identity-{prefix}-choices"))).role(Role::Group)
                .aria_label(if rating { "解决个人评分冲突" } else { "解决喜欢与禁播冲突" });
            for (choice, title) in options {
                let pressed = selected.as_ref() == Some(&choice);
                choices = choices.child(self.button(marker, &format!("identity-{prefix}-{choice}"), &title,
                    ReleaseIntent::Identity(IdentityIntent::Choice(rating, choice)), enabled, Some(pressed), w, cx));
            }
            block = block.child(wrap(choices, marker, "div", &[]));
        } else {
            let message = match (rating, impact.action.as_str()) {
                (true, "carry") => "确认后把当前评分带入目标身份，并与同身份条目共享。",
                (true, "share") => "确认后使用目标身份已有的共享评分。", (true, _) => "此次关联不改变个人评分。",
                (false, "carry") => "确认后把当前／关联条目偏好带入目标身份，并与同身份条目共享。",
                (false, "share") => "确认后使用目标身份已有的偏好。", _ => "此次关联不改变喜欢与禁播。",
            };
            block = block.child(text(marker, "p", &[], message));
        }
        if !rating { block = block.child(text(marker, "p", &[], "禁播只影响自动选曲，手动播放仍可用。")); }
        css::node(block, node(marker, "section", &[if rating { "identity-rating-impact" } else { "identity-preference-impact" }]).attribute(REVIEW, "")).into_any_element()
    }
    fn compare(&self, preview: &Preview, scroll: &ScrollHandle, w: &mut Window, cx: &mut App) -> AnyElement {
        use IdentityIntent as A;
        let history = matches!(preview.request.origin, Origin::History { .. });
        let marker = if history { HISTORY } else { REVIEW };
        let ready = !self.m.busy && !self.m.blocked && !self.m.identity_editor.invalid;
        let anchor = w.use_keyed_state(self.panel.id("identity-preview-anchor"), cx, |_, _| ScrollAnchor::for_handle(scroll.clone())).read(cx).clone();
        let focus = w.use_keyed_state(self.panel.id("identity-preview-focus"), cx, |_, cx| cx.focus_handle()).read(cx).clone().tab_stop(false);
        if self.m.identity_editor.focus_target == "compare" {
            w.use_keyed_state(self.panel.id(&format!("identity-visit-{}-{}", self.m.generation, self.m.identity_editor.focus_serial)), cx,
                |w, cx| { focus.focus(w, cx); anchor.scroll_to(w, cx); true });
        }
        let mut block = column().id(self.panel.id("identity-preview")).role(Role::Group)
            .aria_label(if history { "历史与当前关联比较" } else { "候选与当前关联比较" }).relative()
            .child(div().id(self.panel.id("identity-reading-anchor")).absolute().top(px(-40.)).size(px(1.)).anchor_scroll(Some(anchor)));
        if let Origin::History { seq, .. } = preview.request.origin {
            let timestamp = self.m.history.as_ref().and_then(|h| h.items.iter().find(|i| i.seq == seq)).map(|i| time(i.changed_at)).unwrap_or_default();
            block = block.child(text(marker, "p", &[], format!("历史确认 #{seq} · {timestamp}")))
                .child(wrap(div().font_weight(FontWeight::BOLD).child("当前关联"), marker, "h5", &[]));
            if preview.current.link.as_ref().is_none_or(|l| l.state != "confirmed") { block = block.child(text(marker, "p", &[], "当前未关联外部身份")); }
            block = block.child(self.refs("compare-current", &preview.current.references, w, cx))
                .child(wrap(div().font_weight(FontWeight::BOLD).child("恢复后的关联"), marker, "h5", &[]))
                .child(self.refs("compare-proposed", &preview.references, w, cx));
        } else {
            block = block.child(wrap(div().font_weight(FontWeight::BOLD).child(preview.evidence["name"].as_str().unwrap_or("").to_owned()), marker, "h5", &[]))
                .child(text(marker, "p", &[], preview.evidence["summary"].as_str().unwrap_or("")))
                .child(self.refs("compare-proposed", &preview.references, w, cx));
            let evidence = &preview.evidence["evidence"];
            let mut list = column();
            for (key, heading) in [("matches", "相符依据"), ("missing", "缺少依据"), ("conflicts", "候选矛盾"), ("provenance", "证据来源")] {
                let value = if key == "provenance" { evidence[key].as_str().unwrap_or_default().to_owned() }
                    else { evidence[key].as_array().into_iter().flatten().filter_map(Value::as_str)
                        .map(|s| evidence_label(s, ActiveLocaleState::current(cx))).collect::<Vec<_>>().join("、") };
                if !value.is_empty() || key == "provenance" { list = list.child(wrap(column().child(text(marker, "dt", &[], heading)).child(text(marker, "dd", &[], value)), marker, "div", &[])); }
            }
            block = block.child(wrap(list, marker, "dl", &["identity-evidence"]));
            if evidence["incomplete"] == true { block = block.child(text(marker, "p", &["identity-hint"], "来源结果或判断依据不完整，请结合当前音源核对。")); }
        }
        if preview.stale { block = block.child(self.status(marker, "identity-preview-stale", if history {
            "此历史依据或来源已变化，请联网重新识别后复核。"
        } else { "候选依据已过期，请联网重新识别后再复核。" }, true)); }
        for (index, conflict) in preview.conflicts.iter().enumerate() { block = block.child(self.status(marker, &format!("identity-conflict-{index}"), evidence_label(conflict, ActiveLocaleState::current(cx)), true)); }
        if history {
            block = block.child(text(marker, "p", &[], if preview.action == "keep" { "当前已使用此身份，无需恢复。" }
                else { "确认后按此身份重新读取自动资料；手动内容与播放来源保留。" }));
        } else {
            if preview.action == "replace" { block = block.child(text(marker, "p", &["identity-warning"], "“确认替换关联”会替换上方当前身份；介绍、图片和人员信息会按新身份重新读取。")); }
            if preview.attach { block = block.child(text(marker, "p", &["identity-hint"], "若确认这是同一人物或同一具体发行，可补充网易云引用而不替换原身份。补充后，共享此身份的曲库条目均可使用网易云兜底资料。")); }
            if preview.evidence["suppressed"] == true { block = block.child(text(marker, "p", &["identity-warning"], "此身份曾被拒绝或解除；手动确认会允许再次关联。")); }
        }
        if let Some(impact) = &preview.rating { block = block.child(self.impact(true, impact, ready, w, cx)); }
        if let Some(impact) = &preview.preference { block = block.child(self.impact(false, impact, ready, w, cx)); }
        let mut actions = line();
        if !history && preview.attach { actions = actions.child(self.act(marker, "identity-attach", "确认同一身份，补充网易云引用", A::Commit(Decision::Attach), ready, w, cx)); }
        actions = actions.child(self.act(marker, "identity-confirm", if history { "确认恢复此关联" } else if preview.action == "replace" { "确认替换关联" } else { "确认关联" },
            A::Commit(Decision::Confirm), ready && self.m.identity_editor.can_confirm(), w, cx));
        if !history { actions = actions.child(self.act(marker, "identity-reject", "拒绝此候选", A::Commit(Decision::Reject), ready && preview.can_reject(), w, cx)); }
        actions = actions.child(self.act(marker, "identity-cancel", if history { "取消恢复" } else { "取消复核" }, A::Cancel, !self.m.identity_editor.saving, w, cx));
        block = block.child(wrap(actions, marker, "div", &[if history { "history-heading" } else { "identity-actions" }]));
        css::control(block, node(marker, "div", &[if history { "history-preview" } else { "identity-preview" }]).attribute("tabindex", "-1"), focus)
    }
}

impl Panel<'_> {
    pub(super) fn source_identity_review(&self, m: &ReleaseModel, scroll: &ScrollHandle, w: &mut Window, cx: &mut App) -> AnyElement {
        use IdentityIntent as A;
        let ui = Source { panel: self, m };
        let e = &m.identity_editor;
        let active = !m.busy && !m.blocked && !e.saving;
        let ready = active && !e.invalid;
        let mut body = column().id(self.id("identity-review")).role(Role::Group).aria_label("身份与候选复核")
            .child(wrap(line().justify_between().child(wrap(div().font_weight(FontWeight::BOLD).child("身份与候选复核"), REVIEW, "h4", &[]))
                .child(ui.act(REVIEW, "read-identity", "读取最新身份", A::Read, active, w, cx)), REVIEW, "header", &[]));
        if m.busy && !e.saving { body = body.child(ui.status(REVIEW, "identity-loading", "正在读取身份与候选…", false)); }
        if !m.error.is_empty() { body = body.child(ui.status(REVIEW, "identity-error", &m.error, true)); }
        if !e.message.is_empty() { body = body.child(ui.status(REVIEW, "identity-notice", &e.message, e.invalid)); }
        if e.invalid { body = body.child(ui.status(REVIEW, "identity-invalid", "身份、评分、偏好或曲库已变化，请读取最新身份后再复核。", true)); }
        if let Some(d) = &m.identity {
            let linked = d.link.as_ref().is_some_and(|l| l.state == "confirmed");
            let state = match &d.link { Some(l) if linked && l.confirmation.as_ref().is_some_and(|c| c.mode == "automatic") => "已自动确认",
                Some(l) if linked => "已确认", Some(l) if l.state == "detached" => "已解除关联", _ => "尚未确认" };
            let kind = match d.kind.as_str() { "artist" => "人物", "recording" => "录音", "release" => "具体发行", _ => "专辑作品" };
            body = body.child(text(REVIEW, "p", &["identity-current"], format!("{kind} · {state}"))).child(ui.refs("current", &d.references, w, cx));
            if !linked { body = body.child(text(REVIEW, "p", &["identity-hint"], if m.candidates.as_ref().is_some_and(|c| c.total > 0) {
                "已找到候选，但名称相同不足以自动确认。请核对人物、曲目与外部引用，再选择“复核此候选”。"
            } else { "尚无已保存候选。可先联网重新识别；若资料源仍未收录，请使用手动图片和介绍。" })); }
            let send = self.send.clone(); let toggle = self.send.clone(); let generation = m.generation;
            let select = twilight_ui::BohrSelect::new(gpui::SharedString::from(self.id("identity-filter")), e.filter().to_owned(),
                ["candidate", "rejected", "confirmed"].into_iter().map(|s| twilight_ui::SelectOption::new(s, state_label(s, ActiveLocaleState::current(cx)))).collect())
                .accessible_label("候选状态").inline_metrics(38., 14.).min_w(px(92.)).css_semantic(node(REVIEW, "select", &[])).css_full_style()
                .disabled(!ready).open(e.menu).on_toggle(move |open, _, _| toggle(AlbumRatingIntent::Release(generation, ReleaseIntent::Identity(A::Menu(open)))))
                .on_select(move |value, _, _| send(AlbumRatingIntent::Release(generation, ReleaseIntent::Identity(A::Filter(value.to_string())))));
            let mut actions = line().child(ui.act(REVIEW, "identity-online", "联网重新识别", A::Identify, ready, w, cx));
            if linked { actions = actions.child(ui.act(REVIEW, "identity-detach", "解除关联", A::Detach, ready, w, cx)); }
            body = body.child(wrap(actions.child(wrap(line().child("候选状态").child(select), REVIEW, "label", &[])), REVIEW, "div", &["identity-actions"]));
            if e.saving { body = body.child(ui.status(REVIEW, "identity-saving", "正在提交并核对结果…", false)); }
            if e.detaching {
                body = body.child(text(REVIEW, "p", &["identity-warning"], "解除后不再使用此身份的自动资料，也不会再次自动关联到它；手动介绍和原播放来源保留。"));
                if d.kind.as_str() == "artist" { body = body.child(text(REVIEW, "p", &["identity-warning"], "解除后此条目不再沿用原艺人身份的喜欢与禁播；共享偏好仍保留在原身份。")); }
                body = body.child(wrap(line().child(ui.act(REVIEW, "identity-detach-now", "确认解除关联", A::DetachNow, ready, w, cx))
                    .child(ui.act(REVIEW, "identity-detach-cancel", "取消", A::Cancel, !e.saving, w, cx)), REVIEW, "div", &["identity-actions"]));
            }
            if let Some(page) = &m.candidates {
                if page.total == 0 { body = body.child(text(REVIEW, "p", &["identity-hint"], "此状态下暂无已保存候选。")); }
                else {
                    let mut list = column();
                    for (index, item) in page.items.iter().enumerate() {
                        let heading = line().child(wrap(div().font_weight(FontWeight::BOLD).child(item["name"].as_str().unwrap_or_default().to_owned()), REVIEW, "strong", &[]))
                            .child(text(REVIEW, "span", &[], item["provider"].as_str().unwrap_or_default()))
                            .child(div().ml_auto().child(ui.act(REVIEW, &format!("identity-candidate-{index}"), "复核此候选", A::Candidate(index), ready, w, cx)));
                        let mut item_body = column().child(wrap(heading, REVIEW, "div", &["identity-candidate-heading"]));
                        if let Some(summary) = item["summary"].as_str().filter(|s| !s.is_empty()) { item_body = item_body.child(text(REVIEW, "p", &[], summary)); }
                        list = list.child(wrap(item_body, REVIEW, "li", &[]));
                    }
                    body = body.child(wrap(list.id(self.id("identity-candidates")).role(Role::List).aria_label("身份候选"), REVIEW, "ul", &["identity-candidates"]));
                }
                if page.total > 6 { body = body.child(wrap(line().child(ui.act(REVIEW, "identity-candidates-prev", "上一页候选", A::Page(e.offset.saturating_sub(6)), ready && e.offset > 0, w, cx))
                    .child(format!("{}–{} / {}", e.offset + 1, e.offset + page.items.len(), page.total))
                    .child(ui.act(REVIEW, "identity-candidates-next", "下一页候选", A::Page(e.offset + 6), ready && e.offset + page.items.len() < page.total, w, cx)), REVIEW, "nav", &[])); }
            }
            if let Some(preview) = &e.preview && matches!(preview.request.origin, Origin::Candidate { .. }) { body = body.child(ui.compare(preview, scroll, w, cx)); }
        }
        let mut history = column().child(ui.button(HISTORY, "identity-history", if m.history.is_some() { "收起关联历史" } else { "查看关联历史" },
            ReleaseIntent::History(if m.history.is_some() { None } else { Some(0) }), active, None, w, cx));
        if let Some(page) = &m.history {
            history = history.child(ui.button(HISTORY, "identity-reload-history", "重新读取历史", ReleaseIntent::History(Some(page.offset)), active, None, w, cx));
            if page.total == 0 { history = history.child(text(HISTORY, "p", &[], "暂无已保存的关联历史。")); }
            let mut list = column();
            for item in &page.items {
                let state = match item.state.as_str() { "confirmed" => "确认关联", "rejected" => "拒绝候选", "detached" => "解除关联", "replaced" => "被替换", x => x };
                let mut heading = line().child(wrap(div().font_weight(FontWeight::BOLD).child(format!("{state}{}", if item.name.is_empty() { String::new() } else { format!(" · {}", item.name) })), HISTORY, "strong", &[]))
                    .child(text(HISTORY, "time", &[], time(item.changed_at)));
                if item.has_snapshot { heading = heading.child(ui.act(HISTORY, &format!("identity-restore-{}", item.seq), "比较并恢复", A::Historical(item.seq), ready, w, cx)); }
                let mut entry = column().child(wrap(heading, HISTORY, "div", &["history-heading"]));
                if let Some(seq) = item.restored_from { entry = entry.child(text(HISTORY, "p", &[], format!("恢复自历史记录 #{seq}"))); }
                entry = entry.child(ui.refs(&format!("history-{}", item.seq), &item.references, w, cx));
                list = list.child(wrap(entry, HISTORY, "li", &[]));
            }
            history = history.child(wrap(list, HISTORY, "ol", &["history-items"]));
            if page.total > 6 { history = history.child(wrap(line().child(ui.button(HISTORY, "identity-prev", "上一页历史", ReleaseIntent::History(Some(page.offset.saturating_sub(6))), active && page.offset > 0, None, w, cx))
                .child(format!("{}–{} / {}", page.offset + 1, page.offset + page.items.len(), page.total))
                .child(ui.button(HISTORY, "identity-next", "下一页历史", ReleaseIntent::History(Some(page.offset + 6)), active && page.offset + page.items.len() < page.total, None, w, cx)), HISTORY, "nav", &[])); }
            if !e.invalid && let Some(preview) = &e.preview && matches!(preview.request.origin, Origin::History { .. }) { history = history.child(ui.compare(preview, scroll, w, cx)); }
        }
        body = body.child(css::node(history, node(HISTORY, "section", &["identity-history"]).attribute(REVIEW, "")));
        css::node(body, node(REVIEW, "section", &["identity-review"]).attribute(css::IDENTITY, "")
            .attribute("aria-busy", if m.busy || e.saving { "true" } else { "false" })).into_any_element()
    }
}
