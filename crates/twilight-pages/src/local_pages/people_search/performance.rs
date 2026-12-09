//! Native inputs drive the original presenter; ordered recording identities are preserved.
use super::*;
use css::Component::Panel as Css;
use twilight_ui::BohrInput;
impl Panel {
    pub(super) fn vbutton(
        &self,
        id: impl Into<String>,
        text: &str,
        op: &'static str,
        args: Value,
        on: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.button(
            id.into(),
            text.into(),
            Action::View(op, args),
            on,
            false,
            cx,
        )
    }
    fn field(
        &self,
        id: &'static str,
        title: &str,
        value: &str,
        op: &'static str,
        on: bool,
        cx: &mut Context<Self>,
    ) -> twilight_ui::native_style_scope::NativeStyleScope<Div> {
        let weak = cx.entity().downgrade();
        let enter = weak.clone();
        Css.surface(
            div().child(title.to_owned()).child(
                        BohrInput::new(id, value.to_owned())
                            // Keep the input itself in the label's flex flow.
                            // A zero-basis wrapper collapses the form search to
                            // its padding and hides the query being edited.
                            .w(px(188.))
                            .min_w_0()
                            .max_w_full()
                            .when(op == "title", |input| input.flex_1())
                            .max_length(512)
                            .disabled(!on)
                            .css_semantic(Css.semantic("input", &[]).attribute("maxlength", "512"))
                            .css_full_style()
                            .on_change(move |v, _, cx| {
                                let _ = weak.update(cx, |p, cx| p.detail_act(op, json!([v]), cx));
                            })
                            .on_submit(move |_, _, cx| {
                                if op == "pickerSearch" {
                                    let _ = enter.update(cx, |p, cx| {
                                        p.detail_act("choose", json!([0, true]), cx)
                                    });
                                }
                            }),
            ),
            "label",
            &[],
        )
    }
    pub(super) fn performance_sections(
        &mut self,
        mut detail: Div,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let st = &self.detail_frame["state"];
        let ed = &st["editor"];
        let ready = self.detail_frame["ready"] == true;
        let saving = st["saving"] == true;
        let anchor = ScrollAnchor::for_handle(self.host_scroll.clone());
        if std::mem::take(&mut self.reveal_editor) {
            let a = anchor.clone();
            w.on_next_frame(move |w, cx| a.scroll_to(w, cx));
        }
        let locale = ActiveLocaleState::current(cx);
        if !ed.is_null() {
            let title = if ed["id"].is_string() {
                l(locale, "编辑人工演绎", "Edit Manual Performance")
            } else {
                l(locale, "新建人工演绎", "New Manual Performance")
            };
            let mut edit=div().id("people-perf-editor").anchor_scroll(Some(anchor.clone())).w_full().flex_none().flex().flex_col()
                .role(Role::Group).aria_label(l(locale,"人工演绎编辑","Manual Performance Editor"))
                .child(Css.surface(div().child(Css.text("h4",&[],title)).child(self.vbutton("people-perf-cancel",l(locale,"取消编辑","Cancel"),"cancelEditor",json!([]),!saving,cx)),"header",&[]))
                .child(self.field("people-perf-title",l(locale,"演绎名称","Performance Title"),txt(ed,"title"),"title",!saving,cx))
                .child(Css.text("p",&["hint"],l(locale,"逐条加入明确录音并排列乐章；同一作品的不同演绎分别保存。","Add recordings one by one and order movements; different performances of the same work are saved separately.")));
            let recordings = ed["recordings"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default();
            let n = recordings.len();
            let mut ordered = div().w_full().flex().flex_col();
            for (i, r) in recordings.iter().enumerate() {
                let name = Css.surface(
                    div()
                        .flex()
                        .flex_wrap()
                        .child(format!("{}. {}", i + 1, txt(r, "title")))
                        .when(!txt(r, "artist").is_empty(), |e| {
                            e.child(Css.text("small", &[], format!(" · {}", txt(r, "artist"))))
                        }),
                    "span",
                    &[],
                );
                let actions = Css.surface(
                    div()
                        .child(self.vbutton(
                            format!("people-perf-up-{i}"),
                            l(locale, "上移", "Move Up"),
                            "moveRecording",
                            json!([i, -1]),
                            ready && i > 0,
                            cx,
                        ))
                        .child(self.vbutton(
                            format!("people-perf-down-{i}"),
                            l(locale, "下移", "Move Down"),
                            "moveRecording",
                            json!([i, 1]),
                            ready && i + 1 < n,
                            cx,
                        ))
                        .child(self.vbutton(
                            format!("people-perf-remove-{i}"),
                            l(locale, "移除", "Remove"),
                            "removeRecording",
                            json!([i]),
                            ready,
                            cx,
                        )),
                    "div",
                    &["actions"],
                );
                ordered = ordered.child(Css.surface(
                    div().w_full().child(name).child(actions),
                    "li",
                    &[],
                ));
            }
            edit = edit.child(
                Css.surface(ordered, "ol", &[])
                    .css_attribute("aria-label", "已选录音顺序"),
            );
            edit = edit.child(
                Css.surface(
                    div()
                        .w_full()
                        .child(self.field(
                            "people-perf-search",
                            l(locale, "查找录音", "Find Recordings"),
                            txt(st, "pickerSearch"),
                            "pickerSearch",
                            ready,
                            cx,
                        ))
                        .child(
                            Css.surface(
                                div()
                                    .child(l(locale, "录音范围", "Recording Scope"))
                                    .child(self.select("people-picker-scope", cx)),
                                "label",
                                &[],
                            ),
                        )
                        .child(self.vbutton(
                            "people-perf-find",
                            l(locale, "查找录音", "Find Recordings"),
                            "choose",
                            json!([0, true]),
                            ready && st["pickerLoading"] != true,
                            cx,
                        )),
                    "form",
                    &["filters"],
                ),
            );
            if st["pickerLoading"] == true {
                edit = edit.child(
                    Css.text("p", &[], l(locale, "正在读取录音…", "Loading recordings…"))
                        .css_attribute("role", "status"),
                );
            }
            let picker = &st["picker"];
            let items = picker["items"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default();
            if !picker.is_null() && count(&picker["total"]) == 0 {
                edit = edit.child(Css.text(
                    "p",
                    &[],
                    l(locale, "没有匹配的明确录音。", "No matching recordings."),
                ));
            }
            let mut choices = div().w_full().flex().flex_col();
            for (i, r) in items.iter().enumerate() {
                let artist = if txt(r, "artist").is_empty() {
                    l(locale, "未知艺人", "Unknown Artist")
                } else {
                    txt(r, "artist")
                };
                let source = if r["inLibrary"] == true {
                    l(locale, "库内", "In Library")
                } else {
                    l(locale, "目录缓存", "Catalog Cache")
                };
                let name = Css.surface(
                    div()
                        .flex()
                        .flex_wrap()
                        .min_w_0()
                        .child(format!("{} · {artist}", txt(r, "title")))
                        .child(Css.text("small", &[], format!(" · {source} · {}", txt(r, "id")))),
                    "span",
                    &[],
                );
                choices = choices.child(Css.surface(
                    div().w_full().child(name).child(self.vbutton(
                        format!("people-perf-add-{i}"),
                        l(locale, "加入此录音", "Add Recording"),
                        "addRecording",
                        json!([r]),
                        ready && n < 200,
                        cx,
                    )),
                    "li",
                    &[],
                ));
            }
            edit = edit.child(Css.surface(choices, "ul", &["picker-list"]));
            let total = count(&picker["total"]);
            let offset = count(&picker["offset"]);
            let end = offset + items.len();
            if total > 12 {
                edit = edit.child(
                    Css.surface(
                        div()
                            .child(self.vbutton(
                                "people-perf-prev",
                                l(locale, "上一页录音", "Prev Recordings"),
                                "choose",
                                json!([offset.saturating_sub(12)]),
                                ready && offset > 0 && st["pickerLoading"] != true,
                                cx,
                            ))
                            .child(Css.text("span", &[], format!("{}–{end} / {total}", offset + 1)))
                            .child(self.vbutton(
                                "people-perf-next",
                                l(locale, "下一页录音", "Next Recordings"),
                                "choose",
                                json!([end]),
                                ready && end < total && st["pickerLoading"] != true,
                                cx,
                            )),
                        "nav",
                        &[],
                    ),
                );
            }
            edit = edit.child(div().flex().child(self.vbutton(
                "people-perf-save",
                l(locale, "保存人工演绎", "Save Performance"),
                "save",
                json!([]),
                self.detail_frame["canSave"] == true,
                cx,
            )));
            detail = detail.child(Css.surface(edit, "section", &["performance-editor"]));
        }
        if !st["deleteId"].is_null() {
            detail=detail.child(Css.surface(div().id("people-perf-confirmation").anchor_scroll(Some(anchor)).w_full().flex().flex_col()
            .child(Css.text("p",&[],l(locale,"删除此人工演绎的关系？原录音与作品仍保留。","Delete this manual performance's relations? Original recordings and work remain.")))
            .child(Css.surface(div()
                .child(self.vbutton("people-perf-confirm-delete",l(locale,"确认删除演绎","Confirm Delete"),"confirmDelete",json!([]),ready&&st["uncertain"]!=true,cx))
                .child(self.vbutton("people-perf-keep",l(locale,"保留演绎","Keep"),"cancelDelete",json!([]),!saving,cx)),"div",&["actions"])),"section",&["delete-confirmation"]));
        }
        if st["uncertain"] == true {
            detail=detail.child(Css.surface(div().w_full().flex().flex_col()
            .child(Css.text("p",&[],l(locale,"上次提交结果未知。请先重新读取并核对关系，避免重复建立演绎。","Last submission result is unknown. Reload and verify relations to avoid duplicates.")).css_attribute("role","status"))
            .child(div().flex().child(self.vbutton("people-perf-ack",l(locale,"已核对关系，允许手动提交","Verified, Allow Retry"),"acknowledgeUnknown",json!([]),ready,cx))),"div",&["unknown-receipt"]));
        }
        detail
    }
}
