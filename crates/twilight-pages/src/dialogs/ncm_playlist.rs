use super::*;

impl DialogsHostView {
    pub(super) fn render_ncm_playlist(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let m = &self.model.ncm_playlist;
        match m.mode {
            NcmPlaylistMode::Create => {
                let focus = persistent_focus("ncm-pl-create-focus", window, cx);
                let entity = cx.entity().clone();
                let act_txt = self.actions.clone();
                let act_submit = self.actions.clone();
                let act_cancel = self.actions.clone();
                let disabled = m.create_busy || m.create_completed;
                let create_busy = m.create_busy;

                let mut col = div().flex().flex_col().gap(px(12.0)).child(
                    BohrInput::new("ncm-pl-new-name", m.new_name.clone())
                        .placeholder(l(locale, "请输入歌单名称", "Enter playlist name"))
                        .max_length(50)
                        .disabled(disabled)
                        .track_focus(focus)
                        .on_change(move |val, _, cx| {
                            let next = val.clone();
                            entity.update(cx, |this, cx| {
                                this.model.ncm_playlist.new_name = next;
                                this.model.ncm_playlist.create_error.clear();
                                cx.notify();
                            });
                            act_txt.dispatch(&DialogsAction::NcmPlaylist(
                                NcmPlaylistAction::UpdateName(val),
                            ));
                        })
                        .on_submit(move |val, _, _| {
                            if !create_busy && !val.trim().is_empty() {
                                act_submit.dispatch(&DialogsAction::NcmPlaylist(
                                    NcmPlaylistAction::ConfirmCreate,
                                ));
                            }
                        })
                        .on_cancel(move |_, _| {
                            if !create_busy {
                                act_cancel.dispatch(&DialogsAction::DismissModal);
                            }
                        }),
                );
                if m.create_completed {
                    col = col.child(self.render_banner(
                        l(
                            locale,
                            "歌单已创建，如添加曲目失败可点击「重试添加歌曲」。",
                            "Playlist created. Click \"Retry Adding Tracks\" if adding tracks failed.",
                        )
                        .to_string(),
                        false,
                        &p,
                    ));
                }
                if !m.create_error.is_empty() {
                    col = col.child(self.render_banner(m.create_error.clone(), true, &p));
                }
                col.into_any_element()
            }
            NcmPlaylistMode::Add => {
                let mut col = div().flex().flex_col().gap(px(10.0)).child(
                    div()
                        .text_size(px(12.5))
                        .text_color(p.neutral_500)
                        .child(if locale.is_en() {
                            format!(
                                "{} track(s) selected, choose a target playlist",
                                m.add_count
                            )
                        } else {
                            format!("已选 {} 首，选择目标歌单", m.add_count)
                        }),
                );
                let mut picker = div()
                    .id("ncm-pl-picker-scroll")
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .max_h(px(360.0))
                    .overflow_y_scroll()
                    .child(
                        div()
                            .id("ncm-pl-switch-create")
                            .px(px(12.0))
                            .py(px(9.0))
                            .rounded(px(10.0))
                            .border_1()
                            .border_color(p.primary.opacity(0.45))
                            .bg(p.primary.opacity(0.06))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .when(m.add_busy, |d| d.opacity(0.45))
                            .when(!m.add_busy, |d| {
                                d.cursor_pointer()
                                    .hover(|s| s.bg(p.primary.opacity(0.12)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.model.ncm_playlist.mode = NcmPlaylistMode::Create;
                                        this.model.ncm_playlist.create_error.clear();
                                        cx.notify();
                                        this.actions.dispatch(&DialogsAction::NcmPlaylist(
                                            NcmPlaylistAction::SwitchToCreate,
                                        ));
                                    }))
                            })
                            .child(twilight_ui::icons::prime_icon("plus", px(13.0), p.primary))
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.primary)
                                    .child(l(locale, "新建歌单并添加", "New Playlist & Add")),
                            ),
                    );
                if m.owned_playlists.is_empty() {
                    picker = picker.child(
                        div()
                            .text_size(px(12.0))
                            .text_color(p.neutral_500)
                            .py(px(6.0))
                            .child(l(
                                locale,
                                "暂无自建歌单，可先新建一个",
                                "No owned playlists yet. Create one first.",
                            )),
                    );
                } else {
                    for (idx, pl) in m.owned_playlists.iter().enumerate() {
                        let pl_id = pl.id.clone();
                        let act_sel = self.actions.clone();
                        picker = picker.child(
                            div()
                                .id(SharedString::from(format!("ncm-pl-owned-{idx}")))
                                .px(px(12.0))
                                .py(px(9.0))
                                .rounded(px(10.0))
                                .bg(p.subtle_bg)
                                .border_1()
                                .border_color(p.card_border)
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .when(m.add_busy, |d| d.opacity(0.5))
                                .when(!m.add_busy, |d| {
                                    d.cursor_pointer().hover(|s| s.bg(p.hover_bg)).on_click(
                                        move |_, _, _| {
                                            act_sel.dispatch(&DialogsAction::NcmPlaylist(
                                                NcmPlaylistAction::SelectPlaylist(pl_id.clone()),
                                            ));
                                        },
                                    )
                                })
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(8.0))
                                        .min_w_0()
                                        .flex_1()
                                        .child(twilight_ui::icons::prime_icon(
                                            "list",
                                            px(13.0),
                                            p.neutral_500,
                                        ))
                                        .child(
                                            div()
                                                .text_size(px(13.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(p.fg)
                                                .text_ellipsis()
                                                .child(pl.name.clone()),
                                        ),
                                )
                                .child(div().text_size(px(11.5)).text_color(p.neutral_500).child(
                                    if locale.is_en() {
                                        format!("{} tracks", pl.track_count.unwrap_or(0))
                                    } else {
                                        format!("{} 首", pl.track_count.unwrap_or(0))
                                    },
                                )),
                        );
                    }
                }
                col = col.child(picker);
                if !m.add_error.is_empty() {
                    col = col.child(self.render_banner(m.add_error.clone(), true, &p));
                }
                col.into_any_element()
            }
        }
    }
}
