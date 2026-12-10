use super::*;

// The original copy is a block, not a flex column. Collapse its two adjacent
// vertical margins after the cascade without changing either paragraph's CSS.
pub(super) fn collapse_top_margin<E: Styled>(
    element: E,
    style: Option<&twilight_theme::native_style::ComputedStyle>,
    previous: Node,
    w: &Window,
    cx: &mut App,
) -> E {
    let element = css::native_box(element, style, w);
    let (Some(style), Some(parent)) = (style, twilight_ui::native_style_scope::current(w, cx)) else {
        return element;
    };
    let bottom = css::number(&parent.compute(previous), "margin-bottom", 0., w);
    let top = css::number(style, "margin-top", 0., w);
    let collapsed = bottom.max(top).max(0.) + bottom.min(top).min(0.);
    element.mt(px(collapsed - bottom))
}

impl Profile {
    pub(super) fn manager_view(&self, d: &Value, p: &BohrPalette, cx: &mut Context<Self>, w: &mut Window) -> Div {
        let marker = css::MANAGER;
        let editable = !self.busy && !self.writing();
        let providers = self.task_view["providers"].as_array().is_some_and(|v| !v.is_empty());
        let update_copy = component(col()
            .child(component(div().font_weight(FontWeight::BOLD).child("公开资料"), marker, "h3", &[])
                .css_baseline("line-height", "1.18"))
            .child(component(div().child("按已确认 ID 组合各来源简介与授权照片，保留手工内容。"), marker, "p", &[])
                .resolve_style(move |e, s, w, cx| collapse_top_margin(e, s, component_node(marker, "h3", &[]), w, cx))),
            marker, "div", &[]);
        let update = component_button(marker, "update", if self.updating { "正在提交…" } else { "更新资料" },
            &["update-button"], !self.busy && !self.updating && providers, None,
            cx.listener(|s, _, _, cx| s.tasks(true, cx)));
        let mut body = col().child(component(row().justify_between().flex_wrap().child(update_copy).child(update),
            marker, "div", &["update-row"])
            .observe_bounds(|b, _, cx| twilight_ui::audit::record("artist-update-row".into(), vec![b], cx)));
        let mut previous = None;
        if d["targetId"].is_null() {
            body = body.child(component_text(marker, "p", &["hint"], "确认人物身份后，即可更新公开资料。"));
            previous = Some(component_node(marker, "p", &["hint"]));
        }
        for key in ["hint", "notice"] {
            if let Some(value) = self.task_view[key].as_str().filter(|s| !s.is_empty()) {
                let classes: &[&str] = if key == "hint" { &["hint"] } else { &[] };
                let name = format!("artist-task-{key}");
                let status = component(div().id(SharedString::from(name.clone())).role(Role::Status)
                    .child(value.to_owned()), marker, "p", classes)
                    .observe_bounds(move |b, _, cx| twilight_ui::audit::record(name.clone(), vec![b], cx));
                body = body.child(if let Some(prev) = previous.take() {
                    status.resolve_style(move |e, s, w, cx| collapse_top_margin(e, s, prev, w, cx))
                } else { status });
                previous = Some(component_node(marker, "p", classes));
            }
        }
        if let Some(error) = self.task_view["error"].as_str().filter(|s| !s.is_empty()) {
            body = body.child(component(row().id("artist-task-error").role(Role::Alert).flex_wrap()
                .child(error.to_owned()).child(component_button(marker, "task-retry", "重新读取任务", &[],
                    !self.updating, None, cx.listener(|s, _, _, cx| s.tasks(false, cx)))), marker, "p", &[]));
            previous = None;
        }
        if let Some(jobs) = self.task_view["jobs"].as_array().filter(|v| !v.is_empty()) {
            let mut list = col();
            for job in jobs.iter().take(10) {
                let provider = label(val(job, "provider"));
                let kind = if job["provider"] == "public-artwork" { "人物照片" }
                    else if job["type"] == "enrich" { "人物资料" } else { "身份识别" };
                let status = val(job, "label").strip_prefix(&format!("{provider} · ")).unwrap_or_else(|| val(job, "label"));
                list = list.child(component(row().justify_between().flex_wrap()
                    .child(component_text(marker, "span", &[], format!("{provider} · {kind}")))
                    .child(component_text(marker, "span", &[], status)), marker, "li", &[]));
            }
            body = body.child(component(list.id("artist-update-jobs").role(Role::List).aria_label("艺术家资料任务"),
                marker, "ul", &["artist-update-jobs"]));
            previous = None;
        }
        if !self.notice.is_empty() {
            body = body.child(component_status(marker, "manager-notice", &self.notice, false, &[]));
            previous = Some(component_node(marker, "p", &[]));
        }
        if d["shared"] == true {
            let id = d["subject"].as_str().map(str::to_owned);
            return body.child(component(row().flex_wrap()
                .child("当前自动展示公开资料，手工编辑只影响当前库内条目。")
                .when_some(id, |b, id| b.child(component_button(marker, "edit-current", "编辑当前条目", &[],
                    editable, None, cx.listener(move |s, _, _, cx| s.select_subject(id.clone(), cx))))),
                marker, "p", &["hint"]));
        }
        if !d["editor"].is_null() || self.editors.introduction.draft.is_some() || self.editors.personal.draft.is_some() {
            body = body.child(self.introduction_view(d, previous, cx, w)).child(self.personal_view(d, cx, w));
        }
        if d["preference"].is_object() {
            body = body.child(self.preference_view(d, p, cx));
        }
        if let Some(error) = d["photoError"].as_str() {
            body = body.child(component_status(css::PERSONAL, "photo-error", error, true, &[]));
        }
        if let Some(error) = d["preferenceError"].as_str() {
            body = body.child(component_status(css::PREFERENCES, "pref-error", format!("偏好读取失败：{error}"), true, &["alert-note"]))
                .child(component_button(css::PREFERENCES, "pref-read", "重新读取偏好", &["ghost-btn"],
                    editable, None, cx.listener(|s, _, _, cx| s.refresh(cx))));
        }
        body
    }
}
