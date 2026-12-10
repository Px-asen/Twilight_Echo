use super::*;
use gpui::FocusHandle;

fn focus(id: &str, w: &mut Window, cx: &mut App) -> FocusHandle {
    let key = if id == "bio-input" { "artist-bio-input-focus".to_owned() }
        else { format!("artist-control-focus-artist-{id}") };
    w.use_keyed_state(key, cx, |_, cx| cx.focus_handle()).read(cx).clone()
}
fn grouped_count(value: usize) -> String {
    let digits = value.to_string();
    digits.chars().enumerate().fold(String::new(), |mut s, (i, c)| {
        if i > 0 && (digits.len() - i) % 3 == 0 { s.push(','); }
        s.push(c); s
    })
}

impl Profile {
    pub(super) fn restore_editor_focus(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.editors.focus.take() {
            // Selects only GPUI's input recipient, never activates the OS window.
            if id != "source" {
                let handle = focus(&id, w, cx);
                w.defer(cx, move |w, cx| handle.focus(w, cx));
            }
        }
    }
    pub(super) fn introduction_view(&self, doc: &Value, previous: Option<Node>, cx: &mut Context<Self>, w: &mut Window) -> AnyElement {
        let marker = css::INTRODUCTION;
        let editor = &self.editors.introduction;
        let mut out = col();
        if let Some(draft) = &editor.draft {
            let mut form = col().id("artist-introduction-form").role(Role::Group).aria_label("手动介绍编辑");
            if draft.mode == Mode::Text {
                let weak = cx.weak_entity();
                let input = BohrInput::new("artist-bio-input", draft.value.clone())
                    .placeholder("填写自己的介绍；保存后优先显示，不会被后台补全覆盖。")
                    .multiline(7).max_length(20_000).row_metrics(24.5, 10.)
                    .css_semantic(component_node(marker, "textarea", &[])).css_full_style().css_focus_style()
                    .track_focus(focus("bio-input", w, cx)).disabled(editor.saving).w_full()
                    // Baseline textarea paint is transparent in the stock source.
                    // Let the component supply its keyboard outline without tinting the field.
                    .bg(gpui::transparent_black())
                    .border_color(cx.global::<ActiveThemeState>().palette.fg_muted.opacity(0.4))
                    .on_change(move |value, _, cx| {
                        let _ = weak.update(cx, |s, cx| {
                            if !s.editors.introduction.saving
                                && let Some(draft) = &mut s.editors.introduction.draft
                                && draft.mode == Mode::Text
                            {
                                draft.value = value; draft.error.clear(); cx.notify();
                            }
                        });
                    });
                form = form.child(component(col().child("手动介绍").child(audit("text-input", input)),
                    marker, "label", &["editor-label"]));
                let weak = cx.weak_entity();
                let toggle = cx.weak_entity();
                let language = BohrSelect::new("artist-intro-language", draft.language.clone(), vec![
                    SelectOption::new("zh-Hans", "简体中文"), SelectOption::new("zh-Hant", "繁體中文"),
                    SelectOption::new("en", "English"),
                ]).accessible_label("介绍语言").inline_metrics(46., 14.).min_w(px(102.))
                    .css_semantic(component_node(marker, "select", &[])).css_full_style()
                    .disabled(editor.saving).open(self.editors.language_open)
                    .on_toggle(move |open, _, cx| { let _ = toggle.update(cx, |s, cx| {
                        s.editors.language_open = open; cx.notify();
                    }); })
                    .on_select(move |value, _, cx| { let _ = weak.update(cx, |s, cx| {
                        if !s.editors.introduction.saving && let Some(draft) = &mut s.editors.introduction.draft {
                            draft.language = value.to_string(); s.editors.language_open = false; cx.notify();
                        }
                    }); });
                form = form.child(component(row().justify_between().flex_wrap()
                    .child(component(row().child("介绍语言").child(language), marker, "label", &[]))
                    .child(component_text(marker, "span", &[], format!("{} / 20,000", grouped_count(draft.value.encode_utf16().count())))),
                    marker, "div", &["editor-language"]));
                if !draft.value.is_empty() && !draft.valid_text() {
                    form = form.child(component_status(marker, "intro-invalid", "请输入有效介绍；要隐藏介绍，请取消后选择“清空介绍”。", true, &[]));
                }
            } else {
                form = form.child(component_text(marker, "p", &[], if draft.mode == Mode::HideText {
                    "清空后不再显示自动或历史介绍。以后可用“恢复自动”重新显示已有资料。"
                } else { "移除手动介绍或清空标记，重新显示已有自动或历史资料。此操作不会发起联网查询。" }));
            }
            form = form.child(self.editor_review(Kind::Introduction, draft, cx));
            let latest = self.doc.as_ref().and_then(Doc::receipt);
            let can_save = !self.saving && !self.busy && !editor.saving
                && !draft.needs_review(latest.as_ref()) && draft.change().is_some();
            let title = if editor.saving { "正在保存…" } else { match draft.mode {
                Mode::HideText => "确认清空", Mode::ResetText => "确认恢复自动", _ => "保存介绍",
            }};
            form = form.child(component(row()
                .child(component_button(marker, "confirm", title, &["editor-primary"], can_save, None,
                    cx.listener(|s, _, _, cx| s.save(Kind::Introduction, cx))))
                .child(component_button(marker, "cancel", "取消", &[], !editor.saving, None,
                    cx.listener(|s, _, _, cx| s.cancel(Kind::Introduction, cx)))), marker, "div", &["editor-actions"]));
            out = out.child(css::node(form, component_node(marker, "form", &["editor-form"])
                .attribute("aria-busy", if editor.saving { "true" } else { "false" })));
        } else {
            let mut actions = row().flex_wrap();
            if !doc["editor"].is_null() {
                for (id, title, mode, visible) in [
                    ("text", "编辑介绍", Mode::Text, true), ("clear-text", "清空介绍", Mode::HideText, true),
                    ("reset-text", "恢复自动", Mode::ResetText, !doc["editor"]["override"].is_null()),
                ] {
                    if visible {
                        actions = actions.child(component_button(marker, id, title, &[], !self.busy && !self.saving, None,
                            cx.listener(move |s, _, _, cx| s.begin(mode, cx))));
                    }
                }
            }
            if !editor.notice.is_empty() { actions = actions.child(component_status(marker, "intro-notice", &editor.notice, false, &[])); }
            out = out.child(component(actions, marker, "div", &["editor-actions"]));
        }
        let editor = css::node(out, component_node(marker, "div", &["introduction-editor"]).attribute(css::MANAGER, ""))
            .observe_bounds(|b, _, cx| twilight_ui::audit::record("artist-introduction-editor".into(), vec![b], cx));
        let editor = if let Some(previous) = previous {
            editor.resolve_style(move |e, s, w, cx| super::manager::collapse_top_margin(e, s, previous, w, cx))
        } else { editor };
        editor.into_any_element()
    }
    pub(super) fn editor_review(&self, kind: Kind, draft: &Draft, cx: &mut Context<Self>) -> AnyElement {
        let marker = if kind == Kind::Introduction { css::INTRODUCTION } else { css::PERSONAL };
        let editor = self.editors.get(kind);
        let latest = self.doc.as_ref().and_then(Doc::receipt);
        let mut review = col();
        if !draft.attached(latest.as_ref()) {
            review = review.child(component_status(marker, if kind == Kind::Introduction { "intro-unloaded" } else { "personal-unloaded" },
                if kind == Kind::Introduction { "当前条目尚未加载或已不在此分组；草稿尚未提交。" }
                else { "当前条目尚未加载，草稿未提交。" }, false, &[]));
        } else if draft.needs_review(latest.as_ref()) {
            review = review.child(component(col().id(if kind == Kind::Introduction { "artist-intro-review" } else { "artist-personal-review" })
                .role(Role::Status)
                .child(component_text(marker, "p", &[], if kind == Kind::Introduction {
                    "资料已重新读取。请核对上方最新内容；草稿不会自动覆盖它。"
                } else { "请核对最新资料；草稿不会自动覆盖它。" }))
                .child(component_button(marker, if kind == Kind::Introduction { "review" } else { "personal-review" },
                    if kind == Kind::Introduction { "已核对最新资料，保留草稿" } else { "已核对，保留草稿" },
                    &[], !editor.saving && !editor.reading, None, cx.listener(move |s, _, _, cx| s.accept(kind, cx)))),
                marker, "div", if kind == Kind::Introduction { &["editor-review"] } else { &[] }));
        }
        if !draft.error.is_empty() {
            review = review.child(component_status(marker, if kind == Kind::Introduction { "intro-error" } else { "personal-error" }, &draft.error, true, &[]));
        }
        review.into_any_element()
    }
    pub(super) fn personal_view(&self, doc: &Value, cx: &mut Context<Self>, _: &mut Window) -> AnyElement {
        let marker = css::PERSONAL;
        let editor = &self.editors.personal;
        let mode = editor.draft.as_ref().map(|d| d.mode);
        let current = !self.busy && !self.saving && !doc["editor"].is_null();
        let mut out = col().id("artist-personal-editor").role(Role::Group).aria_label("个人资料图片与资料源");
        if mode.is_none() || mode == Some(Mode::Source) {
            let provider = editor.draft.as_ref().and_then(|d| d.provider.as_deref())
                .or_else(|| if mode.is_none() { doc["editor"]["sourcePreference"]["provider"].as_str() } else { None });
            let mut providers: Vec<String> = doc["editor"]["sourceOptions"].as_array().into_iter().flatten()
                .filter_map(|v| v.as_str().map(str::to_owned)).collect();
            if let Some(saved) = doc["editor"]["sourcePreference"]["provider"].as_str()
                && !providers.iter().any(|v| v == saved) { providers.push(saved.into()); }
            let options = std::iter::once(SelectOption::new("", "自动选择"))
                .chain(providers.iter().map(|v| SelectOption::new(v.clone(), label(v).to_owned()))).collect();
            let weak = cx.weak_entity();
            let toggle = cx.weak_entity();
            let select = BohrSelect::new("artist-intro-source", provider.unwrap_or_default().to_owned(), options)
                .accessible_label("介绍资料源").inline_metrics(38., 14.).min_w(px(120.))
                .css_semantic(component_node(marker, "select", &[])).css_full_style()
                .disabled(!current || editor.saving).open(self.editors.source_open)
                .on_toggle(move |open, _, cx| { let _ = toggle.update(cx, |s, cx| { s.editors.source_open = open; cx.notify(); }); })
                .on_select(move |value, _, cx| { let _ = weak.update(cx, |s, cx| {
                    if s.editors.personal.draft.is_none() { s.begin(Mode::Source, cx); }
                    if !s.editors.personal.saving && let Some(draft) = &mut s.editors.personal.draft
                        && draft.mode == Mode::Source
                    {
                        draft.provider = (!value.is_empty()).then(|| value.to_string()); draft.error.clear();
                        s.editors.source_open = false; cx.notify();
                    }
                }); });
            out = out.child(component(row().flex_wrap().child("介绍资料源").child(audit("source", select)), marker, "label", &["source-choice"]));
            if doc["editor"]["sourcePreference"]["provider"].is_string() && doc["editor"]["sourcePreference"]["available"] == false {
                out = out.child(component_status(marker, "source-unavailable", "首选资料源当前没有可用介绍，已使用其他可用资料。首选仍保留。", false, &[]));
            }
            if mode == Some(Mode::Source) { out = out.child(component_text(marker, "p", &[], "只选择此条目的已有资料，不发起联网查询。手动介绍始终优先。")); }
        }
        if mode.is_none() || mode == Some(Mode::Picture) {
            let file_node = component_node(marker, "input", &[]).attribute("type", "file");
            let mut file_node = file_node;
            file_node.state.disabled = !current || editor.saving || editor.reading;
            let input = css::button(row().id("artist-pick-image").role(Role::Button)
                .aria_label("选择资料图片，静态 PNG、JPEG、WebP，最大 2 MiB")
                .gap(px(4.)).child(div().border_1().border_color(gpui::rgb(0x767676)).rounded(px(2.))
                    .bg(gpui::rgb(0xefefef)).text_color(gpui::rgb(0x101010)).px(px(6.)).child("选择文件"))
                .child("未选择任何文件").when(!file_node.state.disabled, |d| d.cursor_pointer()
                    .on_click(cx.listener(|s, _, _, cx| s.pick(cx)))), file_node);
            let picker = component(col().child(if doc["editor"]["manualPicture"] == true { "替换资料图片" } else { "添加资料图片" })
                .child(input), marker, "label", &["file-choice"]);
            let mut actions = row().flex_wrap().child(picker)
                .child(component_text(marker, "span", &[], "静态 PNG、JPEG、WebP，最大 2 MiB"));
            if mode.is_none() {
                actions = actions.child(component_button(marker, "clear-image", "隐藏资料图片", &[], current, None,
                    cx.listener(|s, _, _, cx| s.begin(Mode::HidePicture, cx))));
                if !doc["editor"]["artworkMode"].is_null() {
                    actions = actions.child(component_button(marker, "reset-image", "恢复自动图片", &[], current, None,
                        cx.listener(|s, _, _, cx| s.begin(Mode::ResetPicture, cx))));
                }
            }
            out = out.child(component(actions, marker, "div", &["artwork-actions"]));
        }
        if let Some(draft) = &editor.draft {
            if let Some(preview) = &draft.preview {
                out = out.child(component(img(preview.clone()).w(px(144.)).max_h(px(180.)).object_fit(ObjectFit::Contain),
                    marker, "img", &["artwork-preview"]));
            }
            if editor.reading { out = out.child(component_status(marker, "image-reading", "正在读取图片…", false, &[])); }
            if matches!(draft.mode, Mode::HidePicture | Mode::ResetPicture) {
                out = out.child(component_text(marker, "p", &[], if draft.mode == Mode::HidePicture {
                    "隐藏自动和手工资料图片。以后可恢复自动图片。"
                } else { "移除手工图片或隐藏标记，重新显示已有自动图片，不发起联网查询。" }));
            }
            out = out.child(self.editor_review(Kind::Personal, draft, cx));
            let latest = self.doc.as_ref().and_then(Doc::receipt);
            let can_save = current && !editor.saving && !editor.reading && !draft.needs_review(latest.as_ref()) && draft.change().is_some();
            let title = if editor.saving { "正在保存…" } else { match draft.mode {
                Mode::Source => "保存资料源首选", Mode::HidePicture => "确认隐藏", Mode::ResetPicture => "确认恢复自动图片", _ => "保存图片",
            }};
            out = out.child(component(row()
                .child(component_button(marker, "personal-confirm", title, &[], can_save, None,
                    cx.listener(|s, _, _, cx| s.save(Kind::Personal, cx))))
                .child(component_button(marker, "personal-cancel", "取消", &[], !editor.saving, None,
                    cx.listener(|s, _, _, cx| s.cancel(Kind::Personal, cx)))), marker, "div", &["draft-actions"]));
        }
        if !editor.notice.is_empty() { out = out.child(component_status(marker, "personal-notice", &editor.notice, false, &[])); }
        css::node(out, component_node(marker, "div", &["personal-metadata-editor"]).attribute(css::MANAGER, "")
            .attribute("aria-busy", if self.busy || editor.saving || editor.reading { "true" } else { "false" })).into_any_element()
    }
}
