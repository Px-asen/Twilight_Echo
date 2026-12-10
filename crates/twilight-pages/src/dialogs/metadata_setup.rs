//! Shared MusicMetadataSetupDialog (`MusicMetadataSetupDialog.vue`) renderer used by both
//! `metadata_consent` overlay and `DialogKind::MusicMetadataSetup`.

use super::*;
use twilight_ui::{ActiveLocaleState, ActiveThemeState, l};

pub(crate) fn render_card(
    host: &DialogsHostView,
    w: &mut Window,
    cx: &mut Context<DialogsHostView>,
    for_modal_kind: bool,
) -> AnyElement {
    let locale = ActiveLocaleState::current(cx);
    let m = &host.model.metadata_consent;
    let p = cx.global::<ActiveThemeState>().palette.clone();
    let (yes, no) = w
        .use_keyed_state("music-consent-focus", cx, |w, cx| {
            let y = cx.focus_handle();
            let n = cx.focus_handle();
            y.focus(w, cx);
            (y, n)
        })
        .read(cx)
        .clone();
    let viewport = w.viewport_size();
    let small = viewport.width <= px(420.);
    let make_action = move |enabled: bool| {
        if for_modal_kind {
            DialogsAction::M1MusicMetadataSetupChoose(enabled)
        } else {
            DialogsAction::MetadataConsent(enabled)
        }
    };
    let button = |enabled: bool| {
        let (key, label, f) = if enabled {
            (
                "consent-enable",
                if m.saving {
                    l(locale, "正在保存…", "Saving…")
                } else {
                    l(locale, "开启自动补全", "Enable Auto-Enrichment")
                },
                yes.clone(),
            )
        } else {
            ("consent-decline", l(locale, "暂不开启", "Not Now"), no.clone())
        };
        let bus = host.actions.clone();
        let keys = bus.clone();
        let target = f.clone();
        let saving = m.saving;
        let btn = div()
            .id(key)
            .accessibility_id(key)
            .role(gpui::Role::Button)
            .aria_label(label)
            .track_focus(&f)
            .tab_stop(true)
            .min_h(px(42.))
            .rounded(px(12.))
            .px(px(18.))
            .py(px(10.))
            .border_1()
            .border_color(if enabled { p.primary } else { p.card_border })
            .bg(if enabled { p.primary } else { p.subtle_bg })
            .text_color(if enabled {
                rgb(0xffffff).into()
            } else {
                p.neutral_900
            })
            .when(enabled, |b| b.font_weight(FontWeight::SEMIBOLD))
            .flex()
            .items_center()
            .justify_center()
            .when(f.is_focused(w), |b| {
                b.shadow(vec![
                    gpui::BoxShadow {
                        inset: false,
                        color: p.primary,
                        offset: gpui::point(px(0.), px(0.)),
                        blur_radius: px(0.),
                        spread_radius: px(4.),
                    },
                    gpui::BoxShadow {
                        inset: false,
                        color: p.card_bg,
                        offset: gpui::point(px(0.), px(0.)),
                        blur_radius: px(0.),
                        spread_radius: px(2.),
                    },
                ])
            })
            .when(!saving, |b| {
                b.cursor_pointer().on_click(move |_, w, cx| {
                    target.focus(w, cx);
                    bus.dispatch(&make_action(enabled));
                    cx.stop_propagation()
                })
            })
            .when(saving, |b| b.opacity(0.6))
            .on_key_down(move |e, w, cx| {
                if !saving && matches!(e.keystroke.key.as_str(), "enter" | "space") {
                    keys.dispatch(&make_action(enabled));
                    w.prevent_default();
                    cx.stop_propagation();
                }
            })
            .child(label);
        div()
            .flex()
            .when(small, |b| b.flex_1())
            .on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(key.into(), b, cx))
            .child(btn)
    };
    let ybutton = button(true);
    let nbutton = button(false);
    let bus = host.actions.clone();
    let saving = m.saving;
    let card = div()
        .id("metadata-consent-card")
        .role(gpui::Role::Dialog)
        .aria_label(l(locale, "让音乐资料更完整", "Enrich Your Music Metadata"))
        .w(px(520.).min((viewport.width - px(40.)).max(px(180.))))
        .max_h((viewport.height - px(48.)).max(px(100.)))
        .overflow_y_scroll()
        .p(px(if small { 24. } else { 32. }))
        .flex()
        .flex_col()
        .rounded(px(24.))
        .border_1()
        .border_color(p.card_border)
        .bg(p.card_bg)
        .text_color(p.neutral_900)
        .text_size(px(15.))
        .line_height(px(24.75))
        .shadow_xl()
        .child(
            div()
                .size(px(52.))
                .flex_shrink_0()
                .rounded(px(16.))
                .bg(p.primary.opacity(0.12))
                .flex()
                .items_center()
                .justify_center()
                .child(twilight_ui::icons::prime_icon("sparkles", px(24.), p.primary)),
        )
        .child(
            div()
                .mt(px(24.))
                .mb(px(8.))
                .text_size(px(13.))
                .line_height(px(21.45))
                .text_color(p.neutral_500)
                .child(l(locale, "音乐库资料", "Library Metadata")),
        )
        .child(
            div()
                .mb(px(16.))
                .text_size(px(25.))
                .line_height(px(32.5))
                .font_weight(FontWeight::SEMIBOLD)
                .child(l(locale, "让音乐资料更完整", "Enrich Your Music Metadata")),
        )
        .child(l(
            locale,
            "自动补全歌手头像与简介、专辑资料等信息。一次开启全部资料源，缺失内容由网易云兜底，并保存在本地。",
            "Automatically fetch artist photos, bios, and album details. Enables all metadata sources with NetEase fallback, saved locally.",
        ))
        .child(
            div()
                .mt(px(16.))
                .text_size(px(14.))
                .line_height(px(23.1))
                .text_color(p.neutral_500)
                .child(l(
                    locale,
                    "查询歌曲、艺人、专辑名称、已有 ID 及核对所需的时长与曲序，不上传音频或本地文件路径。以后可在设置中调整。",
                    "Queries track, artist, album names, existing IDs, duration, and track numbers only; never uploads audio or file paths. Adjustable anytime in Settings.",
                )),
        )
        .when(!m.error.is_empty(), |b| {
            b.child(
                div()
                    .id("metadata-consent-error")
                    .mt(px(12.))
                    .role(gpui::Role::Alert)
                    .text_color(p.danger)
                    .child(m.error.clone()),
            )
        })
        .child(
            div()
                .mt(px(28.))
                .flex()
                .flex_wrap()
                .justify_end()
                .gap(px(12.))
                .child(nbutton)
                .child(ybutton),
        );
    div()
        .absolute()
        .inset_0()
        .size_full()
        .occlude()
        .bg(rgba(0x080c147a))
        .flex()
        .items_center()
        .justify_center()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_key_down(move |e, w, cx| {
            match e.keystroke.key.as_str() {
                "tab" => {
                    if yes.is_focused(w) {
                        no.focus(w, cx)
                    } else {
                        yes.focus(w, cx)
                    }
                }
                "escape" if !saving => {
                    if for_modal_kind {
                        bus.dispatch(&DialogsAction::DismissModal);
                    } else {
                        bus.dispatch(&DialogsAction::MetadataConsent(false));
                    }
                }
                _ => {}
            }
            w.prevent_default();
            cx.stop_propagation()
        })
        .child(card)
        .into_any_element()
}
