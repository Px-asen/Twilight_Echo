use super::*;

impl DialogsHostView {
    pub(super) fn render_shortcut_cheat_sheet(&self, cx: &App) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let sections: [(&str, &[(&str, &str)]); 3] = [
            (
                l(locale, "应用内快捷键", "In-App Shortcuts"),
                &[
                    ("Ctrl + K", l(locale, "命令面板", "Command Palette")),
                    ("Space", l(locale, "播放 / 暂停", "Play / Pause")),
                    ("Ctrl + W", l(locale, "关闭窗口", "Close Window")),
                    ("Ctrl + L", l(locale, "打开正在播放页", "Open Now Playing")),
                    (
                        "Ctrl + Left / Right",
                        l(locale, "上一首 / 下一首", "Previous / Next Track"),
                    ),
                ],
            ),
            (
                l(locale, "全局快捷键", "Global Shortcuts"),
                &[
                    (
                        "Ctrl + Alt + Space",
                        l(locale, "播放 / 暂停", "Play / Pause"),
                    ),
                    (
                        "Ctrl + Alt + Left / Right",
                        l(locale, "上一首 / 下一首", "Previous / Next Track"),
                    ),
                    (
                        "Ctrl + Alt + Up / Down",
                        l(locale, "增加 / 降低音量", "Volume Up / Down"),
                    ),
                    ("Ctrl + Alt + D", l(locale, "桌面歌词", "Desktop Lyrics")),
                    (
                        "Ctrl + Alt + L",
                        l(
                            locale,
                            "锁定 / 解锁桌面歌词",
                            "Lock / Unlock Desktop Lyrics",
                        ),
                    ),
                ],
            ),
            (
                l(locale, "窗口与视图", "Window & Views"),
                &[
                    (
                        "Ctrl + Shift + D",
                        l(locale, "切换桌面歌词", "Toggle Desktop Lyrics"),
                    ),
                    (
                        "Ctrl + Shift + M",
                        l(locale, "打开迷你播放器", "Open Mini Player"),
                    ),
                    (
                        "Escape",
                        l(
                            locale,
                            "关闭当前弹窗或面板",
                            "Close Current Dialog or Panel",
                        ),
                    ),
                ],
            ),
        ];
        let mut container = div()
            .id("shortcut-cheat-sheet-scroll")
            .flex()
            .flex_col()
            .gap(px(14.0))
            .max_h(px(380.0))
            .overflow_y_scroll();
        for (heading, items) in sections {
            let mut group = div().flex().flex_col().gap(px(6.0)).child(
                div()
                    .text_size(px(11.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.neutral_500)
                    .child(heading),
            );
            for (key, desc) in items {
                group = group.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .px(px(12.0))
                        .py(px(8.0))
                        .rounded(px(10.0))
                        .bg(p.subtle_bg)
                        .border_1()
                        .border_color(p.card_border)
                        .child(div().text_size(px(13.0)).text_color(p.fg).child(*desc))
                        .child(
                            div()
                                .px(px(8.0))
                                .py(px(3.0))
                                .rounded(px(6.0))
                                .bg(p.primary.opacity(0.12))
                                .text_size(px(11.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.primary)
                                .child(*key),
                        ),
                );
            }
            container = container.child(group);
        }
        container.into_any_element()
    }

    pub(super) fn render_login_disclaimer(&self, cx: &App) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let p = cx.global::<ActiveThemeState>().palette.clone();
        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .text_size(px(14.0))
            .line_height(px(24.5))
            .text_color(p.fg)
            .child(l(
                locale,
                "Twilight Echo 提供插件接入能力，音源服务与内容由对应平台提供。",
                "Twilight Echo provides plugin integration capabilities; audio services and content are provided by their respective platforms.",
            ))
            .child(l(
                locale,
                "使用插件须遵守对应平台的服务条款，仅访问你有权使用的内容。登录不会授予额外的会员或版权权限。",
                "Using plugins must comply with each platform's terms of service, accessing only content you are authorized to use. Logging in grants no extra membership or copyright permissions.",
            ))
            .child(l(
                locale,
                "第三方接口可能变更或限制访问。请自行判断并承担账号授权及使用插件的相关风险。",
                "Third-party APIs may change or restrict access. You are responsible for evaluating and assuming any risks associated with account authorization and plugin usage.",
            ))
            .into_any_element()
    }

    pub(super) fn render_workshop_delete(&self, cx: &App) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let m = &self.model.workshop_delete;
        let mut col = div().flex().flex_col().gap(px(10.0)).child(
            div()
                .text_size(px(13.5))
                .line_height(px(22.0))
                .text_color(p.neutral_700)
                .child(l(
                    locale,
                    "删除编辑项目及其备份。已经应用的主题仍可使用。",
                    "Deletes the workshop project and its backups. Already-applied themes remain usable.",
                )),
        );
        if !m.error.is_empty() {
            col = col.child(self.render_banner(m.error.clone(), true, &p));
        }
        col.into_any_element()
    }

    pub(super) fn render_album_metadata_fallback(&self, cx: &App) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let album_title = if self.model.album_edit_title.trim().is_empty() {
            if self.model.album_rating_title.trim().is_empty() {
                l(locale, "未知专辑", "Unknown Album")
            } else {
                self.model.album_rating_title.trim()
            }
        } else {
            self.model.album_edit_title.trim()
        };
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(div().text_size(px(12.0)).text_color(p.neutral_500).child(l(
                locale,
                "专辑资料",
                "Album Info",
            )))
            .child(
                div()
                    .text_size(px(16.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(p.fg)
                    .child(album_title.to_string()),
            )
            .child(
                div()
                    .p(px(14.0))
                    .rounded(px(12.0))
                    .bg(p.subtle_bg)
                    .border_1()
                    .border_color(p.card_border)
                    .text_size(px(12.5))
                    .text_color(p.neutral_500)
                    .child(if self.model.album_edit_title.trim().is_empty() {
                        l(locale, "暂无专辑资料", "No album info yet")
                    } else {
                        l(locale, "正在读取专辑资料…", "Loading album info…")
                    }),
            )
            .into_any_element()
    }

    pub(super) fn render_onboarding_fallback(&self, cx: &App) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let p = cx.global::<ActiveThemeState>().palette.clone();
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .p(px(14.0))
            .rounded(px(12.0))
            .bg(p.subtle_bg)
            .border_1()
            .border_color(p.card_border)
            .child(
                div()
                    .text_size(px(14.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.fg)
                    .child(l(
                        locale,
                        "正在初始化引导向导…",
                        "Initializing setup wizard…",
                    )),
            )
            .child(div().text_size(px(12.5)).text_color(p.neutral_500).child(l(
                locale,
                "稍候即可开始设置曲库、音源与音频输出。",
                "You can set up your library, music sources, and audio output shortly.",
            )))
            .into_any_element()
    }
}
