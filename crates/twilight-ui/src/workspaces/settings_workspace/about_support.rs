use super::update_button::AboutButtonStyle;
use super::*;
use gpui::{prelude::*, *};

pub(super) fn card(
    state: Entity<UpdatesUiState>,
    ink: Hsla,
    dark: bool,
    locale: crate::UiLocale,
    w: &mut Window,
    cx: &App,
) -> Div {
    let narrow = w.viewport_size().width <= px(760.);
    let border_width = px(w.scale_factor().floor() / w.scale_factor());
    let list = state.clone();
    let background = crate::ActiveThemeState::for_window(w, cx)
        .and_then(|t| t.runtime.css_variables.get("--te-card-bg"))
        .and_then(|s| crate::parse_css_color(s))
        .unwrap_or(if dark { rgb(0x181818) } else { rgb(0xffffff) }.into());
    // Resolve the translucent fill over the parent so the GPUI shadow cannot
    // tint the card interior; CSS outer shadows exclude that interior.
    let dark_fill = background.blend(rgb(0xf59e0b).opacity(0.12).into());
    let light_end = background.blend(rgb(0xfff7ed).opacity(0.5).into());
    div().on_children_prepainted(|b,_,cx|audit::record("about-support-card".into(),b,cx))
        .relative().w_full().p(px(16.)).rounded(px(12.)).overflow_hidden()
        .border(border_width).border_color(if dark {rgba(0xf59e0b47)} else {rgba(0xfbbf2499)})
        .when(dark,|d|d.bg(dark_fill))
        .when(!dark,|d|d.bg(linear_gradient(90.,linear_color_stop(rgb(0xfffbeb),0.),linear_color_stop(light_end,1.))))
        .shadow(vec![BoxShadow{color:rgb(0xf59e0b).opacity(0.08).into(),offset:point(px(0.),px(1.)),blur_radius:px(5.),spread_radius:px(0.),inset:false}])
        .flex().items_center().justify_between().gap(px(16.)).when(narrow,|d|d.flex_col().items_stretch())
        .child(div().absolute().right(px(-8.)).bottom(px(-8.)).size(px(60.)).child(
            svg().data(HEART).size(px(60.)).text_color(rgb(0xf59e0b).opacity(0.1))
                .with_transformation(Transformation::rotate(radians(12f32.to_radians())))))
        .child(div().relative().flex().flex_col().gap(px(8.)).min_w_0()
            .child(div().flex().items_center().gap(px(6.)).text_size(px(14.)).line_height(px(21.)).font_weight(FontWeight::SEMIBOLD).text_color(ink)
                .child(prime_icon("heart",px(14.),ink)).child(crate::l(locale,"支持项目发展","Support Development")))
            .child(div().max_w(px(540.)).text_size(px(11.)).line_height(px(17.6)).text_color(if dark {rgba(0xfde68ac7)} else {rgba(0x92400ecc)})
                .child(crate::l(locale,"赞助用于软件维护、功能开发与发布服务。","Sponsorship helps fund maintenance, features, and release infrastructure."))))
        .child(div().relative().flex_none().flex().flex_wrap().justify_end().gap(px(8.))
            .child(UpdateButton::new("settings-updates-sponsor-btn".into(),crate::l(locale,"赞助作者","Sponsor Author"))
                .about(AboutButtonStyle::Sponsor,"heart-fill").on_click(move|w,cx|{state.update(cx,|s,cx|s.open(UpdatesModalKind::Sponsor,w,cx));w.refresh();}))
            .child(UpdateButton::new("settings-updates-sponsor-list-btn".into(),crate::l(locale,"赞助名单","Sponsors"))
                .about(AboutButtonStyle::Sponsors,"users").on_click(move|w,cx|{list.update(cx,|s,cx|s.open(UpdatesModalKind::SponsorList,w,cx));w.refresh();})))
}

pub(super) fn links(
    view: &SettingsPageView,
    state: Entity<UpdatesUiState>,
    border: Hsla,
    w: &Window,
    cx: &App,
) -> Div {
    let locale = crate::ActiveLocaleState::current(cx);
    let mut row = div()
        .on_children_prepainted(|b, _, cx| audit::record("about-project-links".into(), b, cx))
        .relative()
        .w_full()
        .pt(px(32.))
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(16.))
        .when(w.viewport_size().width <= px(760.), |d| {
            d.flex_col().items_stretch()
        })
        .child(div().absolute().left(px(16.)).right(px(16.)).top_0().h(px(1.)).bg(border));
    for (index, id, label, icon, command) in [
        (
            0,
            "settings-updates-export-diag-btn",
            crate::l(locale, "导出音频诊断", "Export Audio Diagnostics"),
            "file-export",
            Some(UpdatesSettingsCommand::ExportAudioDiagnostics),
        ),
        (
            1,
            "about-github",
            "GitHub",
            "github",
            Some(UpdatesSettingsCommand::OpenUrl(GITHUB_URL.into())),
        ),
        (
            2,
            "about-changelog",
            crate::l(locale, "更新日志", "Changelog"),
            "file-o",
            Some(UpdatesSettingsCommand::OpenUrl(RELEASES_URL.into())),
        ),
        (
            3,
            "about-credits",
            crate::l(locale, "开源致谢", "Open Source Credits"),
            "heart-fill",
            Some(UpdatesSettingsCommand::OpenUrl(HOMEPAGE_URL.into())),
        ),
        (
            4,
            "settings-updates-qq-btn",
            crate::l(locale, "Q群", "QQ Group"),
            "comments",
            None,
        ),
    ] {
        let action = view.actions.on_updates.clone();
        let state = state.clone();
        row = row.child(
            UpdateButton::new(id.into(), label)
                .about(AboutButtonStyle::Link(index), icon)
                .on_click(move |w, cx| {
                    if let Some(command) = &command {
                        if let Some(action) = &action {
                            action(command.clone(), w, cx)
                        }
                    } else {
                        state.update(cx, |s, cx| s.open(UpdatesModalKind::QqGroup, w, cx));
                        w.refresh();
                    }
                }),
        );
    }
    row
}

const HEART:&[u8]=br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024"><path transform="translate(0 960) scale(1 -1)" fill="white" d="M940.27 817.015v0c-52.342 52.898-124.95 85.655-205.208 85.655-0.25 0-0.502 0-0.752-0.001h0.039c-0.212 0-0.462 0.001-0.714 0.001-80.258 0-152.867-32.757-205.183-85.63l-0.025-0.025-16.427-17.013-16.427 16.427c-52.551 52.546-125.148 85.046-205.334 85.046s-152.783-32.5-205.336-85.047v0c-51.85-52.868-83.852-125.364-83.852-205.334s32.002-152.468 83.898-205.382l-0.045 0.047 397.176-398.35c7.96-7.95 18.953-12.869 31.093-12.869s23.133 4.917 31.094 12.869v0l397.176 398.35c51.673 52.835 83.555 125.21 83.555 205.032 0 80.411-32.354 153.263-84.754 206.251l0.026-0.026z"/></svg>"#;
