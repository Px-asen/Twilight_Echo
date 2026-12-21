use super::*;

impl DialogsHostView {
    pub(super) fn render_external_playlist_import_fallback(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let mode_state = window.use_keyed_state("ext-import-fallback-mode", cx, |_, _| false);
        let link_mode = *mode_state.read(cx);
        let dlg_focus = persistent_focus("dlg-ext-pl-focus", window, cx);
        let entity = cx.entity().clone();
        let act_txt = self.actions.clone();
        let act_submit = self.actions.clone();

        let tab_btn = |id: &'static str, label: &'static str, selected: bool, next_link: bool| {
            let st = mode_state.clone();
            BohrButton::new(id, label)
                .size(BohrButtonSize::Sm)
                .variant(if selected {
                    BohrButtonVariant::Primary
                } else {
                    BohrButtonVariant::Secondary
                })
                .on_click(move |_, w, cx| {
                    st.update(cx, |v, _| *v = next_link);
                    w.refresh();
                })
        };

        let mut col = div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(8.0))
                    .child(tab_btn(
                        "ext-tab-file",
                        l(locale, "选择文件", "Choose File"),
                        !link_mode,
                        false,
                    ))
                    .child(tab_btn(
                        "ext-tab-link",
                        l(locale, "粘贴链接", "Paste Link"),
                        link_mode,
                        true,
                    )),
            )
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(p.neutral_500)
                    .child(if link_mode {
                        l(
                            locale,
                            "支持 Spotify、Apple Music、TIDAL 或公开歌单链接；读取与音源匹配会在后台继续。",
                            "Supports Spotify, Apple Music, TIDAL, or public playlist links; parsing and source matching continue in the background.",
                        )
                    } else {
                        l(
                            locale,
                            "读取和音源匹配在后台继续；确认保存后加入歌单库。",
                            "Reading and source matching continue in the background; confirm to save to your playlist library.",
                        )
                    }),
            );

        if link_mode {
            let link_focus = persistent_focus("dlg-ext-link-focus", window, cx);
            let ent_link = cx.entity().clone();
            let act_link = self.actions.clone();
            col = col.child(
                BohrInput::new(
                    "dlg-ext-link-input",
                    self.model.external_playlist_input.clone(),
                )
                .placeholder(l(
                    locale,
                    "粘贴歌单分享链接（https://...）",
                    "Paste playlist share link (https://...)",
                ))
                .track_focus(link_focus)
                .on_change(move |text, _w, cx| {
                    let v = text.clone();
                    ent_link.update(cx, |this, cx| {
                        this.model.external_playlist_input = v;
                        cx.notify();
                    });
                    act_link.dispatch(&DialogsAction::SetInputText {
                        dialog: DialogKind::ExternalPlaylistImport,
                        value: text,
                    });
                }),
            );
        } else {
            col = col.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(6.0))
                    .p(px(20.0))
                    .rounded(px(14.0))
                    .border_1()
                    .border_color(p.card_border)
                    .bg(p.subtle_bg)
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.fg)
                            .child(if self.model.external_playlist_input.trim().is_empty() {
                                l(
                                    locale,
                                    "拖放或选择歌单文件",
                                    "Drop or choose a playlist file",
                                )
                                .to_string()
                            } else {
                                self.model.external_playlist_input.clone()
                            }),
                    )
                    .child(div().text_size(px(11.0)).text_color(p.neutral_500).child(
                        "M3U / M3U8 · PLS · XSPF · WPL · ASX · KGL · Apple XML · CSV / TXT",
                    )),
            );
        }

        let import_pending = self.model.playlist_save_pending;
        col.child(
            div()
                .text_size(px(12.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.fg)
                .child(l(locale, "歌单名称", "Playlist Name")),
        )
        .child(
            BohrInput::new("dlg-text-input", self.model.playlist_name_input.clone())
                .placeholder(l(
                    locale,
                    "输入导入后的歌单名称...",
                    "Enter imported playlist name...",
                ))
                .max_length(80)
                .disabled(import_pending)
                .track_focus(dlg_focus)
                .on_change(move |text, _w, cx| {
                    let v = text.clone();
                    entity.update(cx, |this, cx| {
                        this.model.playlist_name_input = v;
                        cx.notify();
                    });
                    act_txt.dispatch(&DialogsAction::SetInputText {
                        dialog: DialogKind::ExternalPlaylistImport,
                        value: text,
                    });
                })
                .on_submit(move |val, _, _| {
                    if !import_pending && !val.trim().is_empty() {
                        act_submit.dispatch(&DialogsAction::ConfirmModal(
                            DialogKind::ExternalPlaylistImport,
                        ));
                    }
                }),
        )
        .into_any_element()
    }
}
