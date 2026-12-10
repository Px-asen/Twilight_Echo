use super::*;
use twilight_core::twilight_db::{
    music_preferences::PreferenceDetail, personal::PreferenceState as State,
};
fn state_name(v: State) -> &'static str {
    match v {
        State::Favorite => "喜欢",
        State::Ban => "禁播",
        State::None => "无偏好",
    }
}
impl Profile {
    pub(super) fn preference_view(&self, d: &Value, _: &BohrPalette, cx: &mut Context<Self>) -> AnyElement {
        let marker = css::PREFERENCES;
        let detail = &d["preference"];
        let value = State::parse(detail["value"]["state"].as_str().unwrap_or("none"));
        let ready = !self.writing() && !self.busy;
        let mut out = col().id("artist-personal-preferences").role(Role::Group).aria_label("艺人偏好")
            .child(component(row().justify_between().flex_wrap()
                .child(component(div().child("艺人偏好"), marker, "h4", &[]))
                .child(component_button(marker, "pref-read", "重新读取偏好", &["ghost-btn"], ready, None,
                    cx.listener(|s, _, _, cx| s.refresh(cx)))), marker, "header", &["pref-header"]));
        if self.busy { out = out.child(component_status(marker, "pref-loading", "正在读取偏好…", false, &["status-note"])); }
        if self.saving { out = out.child(component_status(marker, "pref-saving", "正在保存并核对偏好…", false, &["status-note"])); }
        if !self.preference_error.is_empty() {
            out = out.child(component_status(marker, "pref-save-error", &self.preference_error, true, &["alert-note"]));
        }
        if !self.preference_notice.is_empty() {
            out = out.child(component_status(marker, "pref-save-notice", &self.preference_notice, false, &["status-note"]));
        }
        let saved = css::node(div().child(format!("已保存：{}", state_name(value))),
            component_node(marker, "p", &["saved-preference"]).attribute("data-state", detail["value"]["state"].as_str().unwrap_or("none")));
        out = out.child(component(row().justify_between().flex_wrap().child(saved)
            .child(component_text(marker, "p", &["hint"], if detail["scope"] == "identity" {
                "同一已确认身份共享此偏好。"
            } else { "仅此曲库条目的偏好。" })), marker, "div", &["pref-status-row"]));
        out = out.child(component(row().flex_wrap().id("artist-preference-actions").role(Role::Group).aria_label("艺人喜欢与禁播")
            .child(component_button(marker, "pref-favorite", if value == State::Favorite { "取消喜欢" } else { "喜欢" },
                &["pref-btn", "favorite-btn"], ready, Some(value == State::Favorite),
                cx.listener(move |s, _, _, cx| s.save_preference(if value == State::Favorite { State::None } else { State::Favorite }, cx))))
            .child(component_button(marker, "pref-ban", if value == State::Ban { "取消禁播" } else { "禁播" },
                &["pref-btn", "ban-btn"], ready, Some(value == State::Ban),
                cx.listener(move |s, _, _, cx| s.save_preference(if value == State::Ban { State::None } else { State::Ban }, cx)))),
            marker, "div", &["preference-actions"]));
        if let Some((expected, requested)) = &self.pref_draft
            && self.doc.as_ref().and_then(Doc::receipt).is_some_and(|r| r.entity_id == expected.entity_id && r.target_id == expected.target_id)
        {
            let selected = *requested;
            out = out.child(component(col()
                .child(component_text(marker, "p", &[], format!("保留的操作：{}", state_name(selected))))
                .child(component(row().flex_wrap()
                    .child(component_button(marker, "pref-retry", "保存保留的偏好", &["primary-btn"], ready, None,
                        cx.listener(move |s, _, _, cx| s.save_preference(selected, cx))))
                    .child(component_button(marker, "pref-cancel", "放弃保留的操作", &[], !self.saving, None,
                        cx.listener(|s, _, _, cx| { s.pref_draft = None; cx.notify(); }))), marker, "div", &["preference-actions"])),
                marker, "div", &["pref-draft-box"]));
        }
        out = out.child(component_text(marker, "p", &["hint"], "喜欢与禁播互斥。禁播只影响自动选曲，手动播放仍可用。"));
        css::node(out, component_node(marker, "section", &["personal-preferences"]).attribute(css::MANAGER, "")
            .attribute("aria-busy", if self.busy || self.saving { "true" } else { "false" })).into_any_element()
    }
    fn save_preference(&mut self, value: State, cx: &mut Context<Self>) {
        if self.writing() {
            return;
        }
        let (Some(rt), Some(q), Some(doc)) = (self.rt.clone(), self.query.clone(), &self.doc)
        else {
            return;
        };
        let Some(expected) = doc.receipt() else {
            return;
        };
        let Ok(detail) = serde_json::from_value::<PreferenceDetail>(doc.data["preference"].clone())
        else {
            return;
        };
        self.pref_draft = Some((expected.clone(), value));
        self.preference_error.clear();
        self.preference_notice.clear();
        self.saving = true;
        self.read_id += 1;
        let run = self.read_id;
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            rt.change_artist_preference(&q, &expected, detail.token, value)
                .await
        });
        cx.spawn(async move |this, cx| {
            let res = job.await;
            let _ = this.update(cx, |s, cx| {
                if s.read_id != run {
                    return;
                }
                s.saving = false;
                match res {
                    Ok(Ok(doc)) => {
                        s.pref_draft = None;
                        s.preference_notice = "偏好已保存".into();
                        s.install(doc, cx)
                    }
                    e => {
                        s.preference_error = match e {
                            Ok(Err(e)) => e.to_string(),
                            Err(e) => e.to_string(),
                            _ => unreachable!(),
                        };
                        s.refresh(cx)
                    }
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
}
