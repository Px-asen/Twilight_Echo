use super::*;
use MetadataIntent as A;
use gpui::SharedString;
use twilight_core::twilight_db::album_browse::metadata::Credit;
use twilight_core::twilight_db::personal_artwork::ArtworkEdit;
use twilight_ui::{ActiveLocaleState, BohrInput, UiLocale, l};
fn row() -> Div {
    div().flex().flex_wrap().items_center().gap(px(8.))
}
fn column() -> Div {
    div().w_full().min_w_0().flex().flex_col().gap(px(12.))
}
fn provider(p: &str, locale: UiLocale) -> String {
    match p {
        "platform.ncm" | "ncm" => l(locale, "网易云音乐", "NetEase Cloud Music"),
        "wikipedia" => "Wikipedia",
        "musicbrainz" => "MusicBrainz",
        "qq" | "platform.qq" => l(locale, "QQ 音乐", "QQ Music"),
        "vocadb" => "VocaDB",
        "discogs" => "Discogs",
        "theaudiodb" => "TheAudioDB",
        "apple" => "Apple Music",
        "fanarttv" => "fanart.tv",
        _ => p.trim_start_matches("platform."),
    }
    .into()
}
fn credit_provider(id: &str, locale: UiLocale) -> String {
    match id {
        "musicbrainz" => l(
            locale,
            "MusicBrainz / Wikipedia / 公共图片",
            "MusicBrainz / Wikipedia / Public Artwork",
        )
        .into(),
        "musicbrainz-wiki" | "musicbrainz-details" => "MusicBrainz / Wikipedia".into(),
        "public-artwork" => "Commons / Cover Art Archive".into(),
        "wikipedia" => "wikipedia".into(),
        p => provider(p, locale),
    }
}
type OpenLink = Rc<dyn Fn(String, &mut App)>;
pub(crate) fn credit_line(
    prefix: &str,
    c: &Credit,
    order: Option<&Rc<RefCell<Vec<FocusHandle>>>>,
    open: OpenLink,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let locale = ActiveLocaleState::current(cx);
    let p = cx.global::<ActiveThemeState>().palette.clone();
    // Bind link clicks to the data generation that presented this attribution.
    let mut r = row()
        .gap(px(4.))
        .text_size(px(12.))
        .text_color(p.neutral_500);

    for (n, (label, url)) in [
        (credit_provider(&c.provider, locale), c.url.as_str()),
        (
            if c.attribution == credit_provider(&c.provider, locale) {
                String::new()
            } else {
                c.attribution.clone()
            },
            "",
        ),
        (c.license.clone(), c.license_url.as_str()),
        (
            if c.revision.is_empty() {
                String::new()
            } else {
                match locale {
                    UiLocale::ZhCn => format!("版本 {}", c.revision),
                    UiLocale::EnUs => format!("Rev. {}", c.revision),
                }
            },
            "",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        if label.is_empty() {
            continue;
        }
        if n > 0 {
            r = r.child("·");
        }
        if twilight_core::twilight_network::adapters::validate_http_url(url, true).is_ok() {
            let id = format!("{prefix}-link-{n}");
            let fh = w
                .use_keyed_state(format!("{id}-focus"), cx, |_, cx| cx.focus_handle())
                .read(cx)
                .clone();
            if let Some(o) = order {
                o.borrow_mut().push(fh.clone());
            }
            let activate = open.clone();
            let k = activate.clone();
            let url = url.to_owned();
            let u = url.clone();
            r = r.child(
                div()
                    .id(id)
                    .role(gpui::Role::Link)
                    .track_focus(&fh)
                    .tab_stop(true)
                    .cursor_pointer()
                    .underline()
                    .hover(move |s| s.text_color(p.primary))
                    .focus_visible(|s| s.underline())
                    .on_click(move |_, _, cx| activate(url.clone(), cx))
                    .on_key_down(move |e, _, cx| {
                        if e.keystroke.key == "enter" {
                            k(u.clone(), cx);
                            cx.stop_propagation();
                        }
                    })
                    .child(label),
            );
        } else {
            r = r.child(label)
        }
    }
    r.into_any_element()
}
fn lang(s: &str, locale: UiLocale) -> &str {
    match s {
        "en" => "English",
        "zh-Hant" => l(locale, "繁體中文", "Traditional Chinese"),
        _ => l(locale, "简体中文", "Simplified Chinese"),
    }
}
impl Panel<'_> {
    #[allow(clippy::too_many_arguments)]
    fn meta_btn(
        &self,
        m: &ReleaseModel,
        key: &str,
        label: &str,
        intent: A,
        enabled: bool,
        w: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let e = if m.tab == Tab::Curation {
            &m.source_editor
        } else {
            &m.editor
        };
        let restore = e.return_focus
            && matches!(
                (key, e.return_to_artwork),
                ("intro-edit" | "meta-providers", false) | ("art-pick", true)
            );
        let confirm = (key == "intro-submit"
            && matches!(e.edit, Some(Edit::Reset | Edit::Clear { .. })))
            || key == "art-submit"
                && matches!(
                    e.edit,
                    Some(Edit::Artwork(ArtworkEdit::Clear | ArtworkEdit::Reset))
                );
        if enabled && (restore || confirm) {
            let id = self.id(key);
            let key = format!("{id}-focus-visit-{}", e.focus_serial);
            let fh = w
                .use_keyed_state(format!("{id}-focus"), cx, |_, cx| cx.focus_handle())
                .read(cx)
                .clone();
            w.use_keyed_state(key, cx, |w, cx| {
                fh.focus(w, cx);
                true
            });
        }
        let locale = ActiveLocaleState::current(cx);
        let intent = AlbumRatingIntent::Release(m.generation, ReleaseIntent::Metadata(intent));
        if key.starts_with("art-") {
            let p = &cx.global::<ActiveThemeState>().palette;
            let picker = key == "art-pick";
            let label_for_reader = if picker {
                if m.artwork_mode.as_deref() == Some("value") {
                    l(
                        locale,
                        "替换资料图片，选择文件",
                        "Replace artwork image, choose file",
                    )
                } else {
                    l(
                        locale,
                        "添加资料图片，选择文件",
                        "Add artwork image, choose file",
                    )
                }
            } else {
                label
            };
            let button = div()
                .id(self.id(key))
                .aria_label(label_for_reader.to_owned())
                .role(gpui::Role::Button)
                .rounded(px(if picker { 3. } else { 6. }))
                .border_1()
                .border_color(gpui::transparent_black())
                .bg(if picker {
                    p.neutral_500.opacity(0.45)
                } else {
                    p.hover_bg
                })
                .px(px(if picker { 6. } else { 10. }))
                .py(px(if picker { 2. } else { 6. }))
                .text_size(px(14.))
                .hover(|s| s.opacity(0.85))
                .child(label.to_owned());
            return self.action_button(key, button, intent, enabled, w, cx);
        }
        self.button(key, label, intent, enabled, w, cx)
    }
    pub(super) fn attribution(
        &self,
        m: &ReleaseModel,
        prefix: &str,
        c: &Credit,
        w: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let send = self.send.clone();
        let g = m.generation;
        credit_line(
            &self.id(prefix),
            c,
            self.focus_order.as_ref(),
            Rc::new(move |u, _| {
                send(AlbumRatingIntent::Release(
                    g,
                    ReleaseIntent::Metadata(A::Link(u)),
                ))
            }),
            w,
            cx,
        )
    }
    pub(super) fn prose(&self, m: &ReleaseModel, w: &mut Window, cx: &mut App) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let colors = cx.global::<ActiveThemeState>().palette.clone();
        let e = &m.editor;
        let d = m.metadata.as_ref();
        let ready = d.is_some() && !m.busy && !m.blocked && !e.saving;
        let btn = |k: &str, l: &str, i: A, en: bool, w: &mut Window, cx: &mut App| {
            self.meta_btn(m, k, l, i, en, w, cx)
        };
        let caption = |s: String| {
            div()
                .text_size(px(12.))
                .text_color(colors.neutral_500)
                .child(s)
        };
        let mut body = column();
        if let Some(d) = d {
            if m.subjects.total > 1
                && let Some(selected) = m.subjects.select(Some(&d.entity))
            {
                body = body.child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(selected.title.clone()),
                );
            }
            if let Some(p) = &d.introduction {
                if d.project_prose {
                    body = body.child(
                        row()
                            .child(caption(
                                l(locale, "专辑作品简介", "Album work introduction").into(),
                            ))
                            .child(self.button(
                                "intro-project",
                                l(locale, "查看作品资料", "View work details"),
                                AlbumRatingIntent::Release(m.generation, ReleaseIntent::Layer(true)),
                                ready,
                                w,
                                cx,
                            )),
                    );
                }
                let long = p.value.encode_utf16().count() > 280;
                body = body.child(
                    div()
                        .text_size(px(14.))
                        .line_height(px(23.))
                        .when(long && !e.expanded, |s| s.line_clamp(5))
                        .child(p.value.clone()),
                );
                if long {
                    body = body.child(btn(
                        "intro-expand",
                        if e.expanded {
                            l(locale, "收起", "Collapse")
                        } else {
                            l(locale, "展开全文", "Read more")
                        },
                        A::Expand(!e.expanded),
                        true,
                        w,
                        cx,
                    ));
                }
                let mut origin = row().gap(px(4.));
                origin = if let Some(c) = &p.attribution {
                    origin.child(self.attribution(m, "intro", c, w, cx))
                } else {
                    origin.child(caption(
                        if p.origin == "manual" {
                            l(locale, "手动填写", "Manual entry")
                        } else {
                            l(locale, "历史导入资料", "Imported legacy metadata")
                        }
                        .into(),
                    ))
                };
                body = body.child(origin.child(caption(format!("· {}", p.language))));
            } else {
                body = body.child(caption(d.hint.clone()))
            }
        }
        if let Some(edit) = &e.edit {
            let mut form = column()
                .pt(px(16.))
                .border_t_1()
                .border_color(colors.card_border);
            match edit {
                Edit::Value { value, language } => {
                    let key = self.id("intro-text");
                    let focus = w
                        .use_keyed_state(format!("{key}-focus"), cx, |w, cx| {
                            let f = cx.focus_handle();
                            f.focus(w, cx);
                            f
                        })
                        .read(cx)
                        .clone();
                    if let Some(o) = &self.focus_order {
                        o.borrow_mut().push(focus.clone());
                    }
                    let send = self.send.clone();
                    let generation = m.generation;
                    form = form
                        .child(l(locale, "手动介绍", "Manual introduction"))
                        .child(
                            BohrInput::new(SharedString::from(key), value.clone())
                                .multiline(7)
                                .track_focus(focus)
                                .font_size(14.)
                                .max_length(20000)
                                .placeholder(l(
                                    locale,
                                    "填写自己的介绍；保存后优先显示，不会被后台补全覆盖。",
                                    "Write your own introduction; once saved, it takes priority and will not be overwritten by background enrichment.",
                                ))
                                .w_full()
                                .disabled(e.saving)
                                .on_change(move |v, _, _| {
                                    send(AlbumRatingIntent::Release(
                                        generation,
                                        ReleaseIntent::Metadata(A::Text(v)),
                                    ))
                                }),
                        );
                    let mut opts = row()
                        .child(caption(l(locale, "介绍语言", "Language").into()))
                        .child(btn(
                            "intro-language",
                            lang(language, locale),
                            A::Languages(!e.languages),
                            !e.saving,
                            w,
                            cx,
                        ));
                    if e.languages {
                        for (n, k) in ["zh-Hans", "zh-Hant", "en"].iter().enumerate() {
                            opts = opts.child(btn(
                                &format!("intro-lang-{n}"),
                                lang(k, locale),
                                A::Language((*k).to_owned()),
                                !e.saving,
                                w,
                                cx,
                            ));
                        }
                    }
                    let n = value.encode_utf16().count();
                    let digits = if n >= 1000 {
                        format!("{},{:03}", n / 1000, n % 1000)
                    } else {
                        n.to_string()
                    };
                    form = form.child(
                        row()
                            .justify_between()
                            .child(opts)
                            .child(caption(format!("{digits} / 20,000"))),
                    );
                    if !value.is_empty() && !e.valid() {
                        form = form.child(caption(
                            l(
                                locale,
                                "请输入有效介绍；要隐藏介绍，请取消后选择“清空介绍”。",
                                "Enter a valid introduction; to hide it, cancel and choose \"Clear introduction\".",
                            )
                            .into(),
                        ))
                    }
                }
                Edit::Clear { .. } => {
                    form = form.child(l(
                        locale,
                        "清空后不再显示自动或历史介绍。以后可用“恢复自动”重新显示已有资料。",
                        "After clearing, automatic or legacy introductions will no longer be shown. You can restore them later with \"Restore auto\".",
                    ))
                }
                Edit::Reset => form = form.child(l(
                    locale,
                    "移除手动介绍或清空标记，重新显示已有自动或历史资料。此操作不会发起联网查询。",
                    "Remove the manual introduction or clear flag and show existing automatic or legacy metadata again. No online lookup will be performed.",
                )),
                Edit::Provider(_) | Edit::Artwork(_) => {}
            }
            let label = match edit {
                Edit::Clear { .. } => l(locale, "确认清空", "Confirm clear"),
                Edit::Reset => l(locale, "确认恢复自动", "Confirm restore auto"),
                _ => l(locale, "保存介绍", "Save introduction"),
            };
            body = body.child(self.meta_form(m, form, e, label, "intro", ready, w, cx));
        } else if let Some(d) = d {
            let mut actions = row()
                .child(btn(
                    "intro-edit",
                    l(locale, "编辑介绍", "Edit introduction"),
                    A::Begin(Edit::Value {
                        value: String::new(),
                        language: d.language.clone(),
                    }),
                    ready,
                    w,
                    cx,
                ))
                .child(btn(
                    "intro-clear",
                    l(locale, "清空介绍", "Clear introduction"),
                    A::Begin(Edit::Clear {
                        language: d.language.clone(),
                    }),
                    ready,
                    w,
                    cx,
                ));
            if d.manual.is_some() {
                actions = actions.child(btn(
                    "intro-reset",
                    l(locale, "恢复自动", "Restore auto"),
                    A::Begin(Edit::Reset),
                    ready,
                    w,
                    cx,
                ));
            }
            if !e.notice.is_empty() {
                actions = actions.child(caption(e.notice.clone()))
            }
            body = body.child(actions);
        }
        body.into_any_element()
    }
    #[allow(clippy::too_many_arguments)]
    fn meta_form(
        &self,
        m: &ReleaseModel,
        mut form: Div,
        e: &MetadataEditor,
        label: &str,
        prefix: &str,
        ready: bool,
        w: &mut Window,
        cx: &mut App,
    ) -> Div {
        let locale = ActiveLocaleState::current(cx);
        let btn = |k: &str, l: &str, i: A, on: bool, w: &mut Window, cx: &mut App| {
            self.meta_btn(m, &format!("{prefix}-{k}"), l, i, on, w, cx)
        };
        if e.review {
            form = form
                .child(l(
                    locale,
                    "资料已重新读取。请核对上方最新内容；草稿不会自动覆盖它。",
                    "Metadata reloaded. Please review the latest content above; your draft will not overwrite it automatically.",
                ))
                .child(btn(
                    "accept",
                    l(locale, "已核对最新资料，保留草稿", "Reviewed latest, keep draft"),
                    A::Review,
                    ready,
                    w,
                    cx,
                ));
        }
        if !e.error.is_empty() {
            form = form.child(e.error.clone());
        }
        if m.blocked {
            form = form.child(btn(
                "reread",
                l(locale, "重新读取资料", "Reload metadata"),
                A::Refresh,
                !m.busy,
                w,
                cx,
            ));
        }
        form.child(
            row()
                .child(btn(
                    "submit",
                    if e.saving {
                        l(locale, "正在保存…", "Saving…")
                    } else {
                        label
                    },
                    A::Submit,
                    ready && e.valid() && !e.review,
                    w,
                    cx,
                ))
                .child(btn(
                    "cancel",
                    l(locale, "取消", "Cancel"),
                    A::Cancel,
                    !e.saving,
                    w,
                    cx,
                )),
        )
    }
    pub(super) fn provider_editor(
        &self,
        m: &ReleaseModel,
        d: &Detail,
        w: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let e = &m.source_editor;
        let ready = !m.busy && !m.blocked && !e.saving && !e.reading;
        let artwork = matches!(e.edit, Some(Edit::Artwork(_)));
        let mut block = column().gap(px(12.));
        if !artwork {
            let choice = if let Some(Edit::Provider(p)) = &e.edit {
                p.as_deref()
            } else {
                d.preferred.as_deref()
            };
            let auto_label = l(locale, "自动选择", "Auto select");
            let mut menu = row()
                .child(l(locale, "介绍资料源", "Introduction source"))
                .child(self.meta_btn(
                    m,
                    "meta-providers",
                    &choice.map_or_else(|| auto_label.into(), |p| provider(p, locale)),
                    A::Providers(!e.providers),
                    ready,
                    w,
                    cx,
                ));
            if e.providers {
                let mut options = d.providers.clone();
                if let Some(p) = &d.preferred
                    && !options.contains(p)
                {
                    options.push(p.clone())
                }
                menu = menu.child(self.meta_btn(
                    m,
                    "meta-auto",
                    auto_label,
                    A::Begin(Edit::Provider(None)),
                    ready,
                    w,
                    cx,
                ));
                for (n, p) in options.into_iter().enumerate() {
                    menu = menu.child(self.meta_btn(
                        m,
                        &format!("meta-provider-{n}"),
                        &provider(&p, locale),
                        A::Begin(Edit::Provider(Some(p))),
                        ready,
                        w,
                        cx,
                    ));
                }
            }
            block = block.child(menu);
            if !d.preferred_available {
                block = block.child(l(
                    locale,
                    "首选资料源当前没有可用介绍，已使用其他可用资料。首选仍保留。",
                    "Preferred source has no introduction right now; another available source is shown. Your preference is kept.",
                ))
            }
            if e.edit.is_some() {
                block = self.meta_form(
                    m,
                    block.child(l(
                        locale,
                        "只选择此条目的已有资料，不发起联网查询。手动介绍始终优先。",
                        "Select only from existing metadata for this item without online lookup. Manual introductions always take priority.",
                    )),
                    e,
                    l(locale, "保存资料源首选", "Save preferred source"),
                    "meta",
                    ready,
                    w,
                    cx,
                );
            }
        }
        if !matches!(e.edit, Some(Edit::Provider(_))) {
            let btn = |key: &str, label: &str, action: A, w: &mut Window, cx: &mut App| {
                self.meta_btn(m, key, label, action, ready, w, cx)
            };
            if matches!(e.edit, None | Some(Edit::Artwork(ArtworkEdit::Value(_)))) {
                let muted = cx.global::<ActiveThemeState>().palette.neutral_500;
                let picker = column()
                    .w(px(270.))
                    .max_w_full()
                    .bg(cx.global::<ActiveThemeState>().palette.hover_bg)
                    .rounded(px(6.))
                    .px(px(10.))
                    .py(px(6.))
                    .text_size(px(14.))
                    .gap(px(4.))
                    .child(if m.artwork_mode.as_deref() == Some("value") {
                        l(locale, "替换资料图片", "Replace artwork")
                    } else {
                        l(locale, "添加资料图片", "Add artwork")
                    })
                    .child(
                        row()
                            .gap(px(4.))
                            .child(btn(
                                "art-pick",
                                l(locale, "选择文件", "Choose file"),
                                A::PickArtwork,
                                w,
                                cx,
                            ))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(muted)
                                    .child(l(locale, "未选择任何文件", "No file chosen")),
                            ),
                    );
                let mut actions = row().gap(px(10.)).child(picker).child(
                    div()
                        .text_color(muted)
                        .child(l(
                            locale,
                            "静态 PNG、JPEG、WebP，最大 2 MiB",
                            "Static PNG, JPEG, WebP, max 2 MiB",
                        )),
                );
                if e.edit.is_none() {
                    actions = actions.child(btn(
                        "art-clear",
                        l(locale, "隐藏资料图片", "Hide artwork"),
                        A::Begin(Edit::Artwork(ArtworkEdit::Clear)),
                        w,
                        cx,
                    ));
                    if m.artwork_mode.is_some() {
                        actions = actions.child(btn(
                            "art-reset",
                            l(locale, "恢复自动图片", "Restore auto artwork"),
                            A::Begin(Edit::Artwork(ArtworkEdit::Reset)),
                            w,
                            cx,
                        ));
                    }
                }
                block = block.child(actions);
            }
            if e.reading {
                block = block.child(l(locale, "正在读取图片…", "Loading image…"));
            }
            if let Some(Edit::Artwork(a)) = &e.edit {
                let label = match a {
                    ArtworkEdit::Value(bitmap) => {
                        if let Some(pic) = bitmap {
                            let id = self.id("art-preview");
                            let image = w
                                .use_keyed_state(
                                    format!(
                                        "{id}-{}-{}-{}",
                                        m.generation, e.focus_serial, e.entity
                                    ),
                                    cx,
                                    |_, _| {
                                        std::sync::Arc::new(gpui::Image::from_bytes(
                                            gpui::ImageFormat::Png,
                                            pic.thumbnail().to_vec(),
                                        ))
                                    },
                                )
                                .read(cx)
                                .clone();
                            let height =
                                (144. * pic.height() as f32 / pic.width() as f32).min(180.);
                            let observed = id.clone();
                            block = block.child(
                                div()
                                    .flex()
                                    .on_children_prepainted(move |bounds, _, cx| {
                                        twilight_ui::audit::record(observed.clone(), bounds, cx)
                                    })
                                    .child(
                                        gpui::img(image)
                                            .id(id)
                                            .aria_label(l(
                                                locale,
                                                "待保存的资料图片",
                                                "Artwork preview to save",
                                            ))
                                            .w(px(144.))
                                            .h(px(height))
                                            .object_fit(gpui::ObjectFit::Contain)
                                            .rounded(px(8.)),
                                    ),
                            );
                        }
                        l(locale, "保存图片", "Save image")
                    }
                    ArtworkEdit::Clear => {
                        block = block.child(l(
                            locale,
                            "隐藏自动和手工资料图片。以后可恢复自动图片。",
                            "Hide both automatic and manual artwork. You can restore automatic artwork later.",
                        ));
                        l(locale, "确认隐藏", "Confirm hide")
                    }
                    ArtworkEdit::Reset => {
                        block = block.child(l(
                            locale,
                            "移除手工图片或隐藏标记，重新显示已有自动图片，不发起联网查询。",
                            "Remove manual image or hide flag and show existing automatic artwork again without online lookup.",
                        ));
                        l(locale, "确认恢复自动图片", "Confirm restore auto artwork")
                    }
                };
                block = self.meta_form(m, block, e, label, "art", ready, w, cx);
            }
        }
        if !e.notice.is_empty() {
            block = block.child(e.notice.clone());
        }
        block.into_any_element()
    }
}
