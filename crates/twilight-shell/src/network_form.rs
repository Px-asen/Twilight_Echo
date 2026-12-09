use super::*;
use twilight_ui::presence_motion::{Effect, Presence, Timing};
use twilight_ui::{BohrSelect, SelectOption};

fn stepped_port(value: &str, up: bool) -> String {
    let value = value.parse::<f64>().unwrap_or(0.);
    (if up {
        value.floor() + 1.
    } else {
        value.ceil() - 1.
    })
    .clamp(1., 65535.)
    .to_string()
}

fn port_input(
    model: &NetworkProfileForm,
    actions: &NetworkSourcesActions,
    pal: &HubPalette,
    locale: UiLocale,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let bus = actions.clone();
    let raw = model.port_input.clone();
    let focus = make_focus_handle("net-in-port", window, cx);
    let focused = focus.is_focused(window);
    let hover = pal.hover_bg;
    let mut arrows = div()
        .absolute()
        .right(px(6.))
        .top(px(7.))
        .w(px(14.))
        .h(px(24.))
        .flex()
        .flex_col()
        .opacity(if focused { 1. } else { 0. })
        .group_hover("net-port-field", |d| d.opacity(1.));
    for up in [true, false] {
        let value = stepped_port(&model.port_input, up);
        let bus = actions.clone();
        let focus = focus.clone();
        arrows = arrows.child(
            div()
                .id(if up { "net-port-up" } else { "net-port-down" })
                .w_full()
                .h(px(12.))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(8.))
                .text_color(pal.fg_muted)
                .bg(pal.subtle_bg)
                .hover(move |s| s.bg(hover))
                .cursor_pointer()
                .on_click(move |_, w, cx| {
                    focus.focus(w, cx);
                    bus.emit(&NetworkSourcesAction::UpdateFormField {
                        field: "port",
                        value: value.clone(),
                    });
                    w.refresh();
                })
                .child(if up { "▴" } else { "▾" }),
        );
    }
    div()
        .id("net-port-field")
        .group("net-port-field")
        .relative()
        .w_full()
        .capture_key_down(move |e, w, cx| {
            if matches!(e.keystroke.key.as_str(), "up" | "down") {
                bus.emit(&NetworkSourcesAction::UpdateFormField {
                    field: "port",
                    value: stepped_port(&raw, e.keystroke.key == "up"),
                });
                w.refresh();
                w.prevent_default();
                cx.stop_propagation();
            }
        })
        .child(
            input(
                "net-in-port",
                &model.port_input,
                l(locale, "默认 80/443", "Default 80/443"),
                "port",
                false,
                actions,
                pal,
                window,
                cx,
            )
            .pr(px(22.)),
        )
        .child(arrows)
        .into_any_element()
}

fn field(label: &'static str, input: impl IntoElement, pal: &HubPalette) -> AnyElement {
    div()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(6.))
        .text_size(px(12.))
        .font_weight(FontWeight::BOLD)
        .text_color(pal.fg_muted)
        .child(label)
        .child(input)
        .into_any_element()
}

fn input(
    id: &'static str,
    value: &str,
    placeholder: &'static str,
    name: &'static str,
    masked: bool,
    actions: &NetworkSourcesActions,
    pal: &HubPalette,
    window: &mut Window,
    cx: &mut App,
) -> BohrInput {
    let bus = actions.clone();
    let submit = actions.clone();
    BohrInput::new(id, value.to_owned())
        .placeholder(placeholder)
        .track_focus(make_focus_handle(id, window, cx))
        .masked(masked)
        .font_size(12.)
        .h(px(38.))
        .px(px(10.))
        .rounded(px(9.))
        .text_color(pal.fg_muted)
        .font_weight(FontWeight::BOLD)
        .w_full()
        .min_w_0()
        .on_change(move |value, w, _| {
            let value = if name == "port" {
                value
                    .chars()
                    .filter(|c| c.is_ascii_digit() || matches!(*c, '.' | '+' | '-' | 'e' | 'E'))
                    .collect()
            } else {
                value
            };
            bus.emit(&NetworkSourcesAction::UpdateFormField { field: name, value });
            w.refresh();
        })
        .on_submit(move |_, _, _| submit.emit(&NetworkSourcesAction::SaveProfile))
}

pub(super) fn render(
    model: &NetworkSourcesPageModel,
    actions: &NetworkSourcesActions,
    locale: UiLocale,
    window: &mut Window,
    cx: &mut App,
    pal: &HubPalette,
) -> Option<AnyElement> {
    let open = window.use_keyed_state("net-form-dropdown", cx, |_, _| None::<&'static str>);
    if !model.form.show_create_form && open.read(cx).is_some() {
        open.update(cx, |v, _| *v = None);
    }
    let body = if model.form.show_create_form {
        let form = &model.form;
        let cols = window.use_keyed_state("net-form-grid-columns", cx, |_, _| 3u16);
        let ncols = *cols.read(cx);
        let proto = NetworkProtocolKind::all();
        let auth = NetworkAuthKind::all();
        let protocol_index = proto.iter().position(|v| *v == form.protocol).unwrap();
        let auth_index = auth.iter().position(|v| *v == form.auth_kind).unwrap();
        let proto_toggle = open.clone();
        let proto_select = actions.clone();
        let protocol = BohrSelect::new(
            "net-protocol",
            protocol_index.to_string(),
            proto
                .iter()
                .enumerate()
                .map(|(i, v)| SelectOption::new(i.to_string(), v.choice_label_for(locale)))
                .collect(),
        )
        .accessible_label(l(locale, "协议", "Protocol"))
        .compact_surface(pal.card_bg, pal.fg_muted, pal.card_border)
            .menu_background(pal.card_bg)
        .inline_metrics(38., 12.)
        .open(*open.read(cx) == Some("protocol"))
        .on_toggle(move |value, w, cx| {
            proto_toggle.update(cx, |s, _| *s = value.then_some("protocol"));
            w.refresh();
        })
        .on_select(move |value, w, _| {
            if let Some(p) = value.parse::<usize>().ok().and_then(|i| proto.get(i)) {
                proto_select.emit(&NetworkSourcesAction::SelectProtocol(*p));
            }
            w.refresh();
        });
        let auth_toggle = open.clone();
        let auth_select = actions.clone();
        let authentication = BohrSelect::new(
            "net-auth",
            auth_index.to_string(),
            auth.iter()
                .enumerate()
                .map(|(i, v)| {
                    SelectOption::new(
                        i.to_string(),
                        if *v == NetworkAuthKind::Anonymous {
                            l(locale, "匿名", "Anonymous")
                        } else {
                            v.label_for(locale)
                        },
                    )
                })
                .collect(),
        )
        .accessible_label(l(locale, "认证方式", "Authentication"))
        .compact_surface(pal.card_bg, pal.fg_muted, pal.card_border)
            .menu_background(pal.card_bg)
        .inline_metrics(38., 12.)
        .open(*open.read(cx) == Some("auth"))
        .on_toggle(move |value, w, cx| {
            auth_toggle.update(cx, |s, _| *s = value.then_some("auth"));
            w.refresh();
        })
        .on_select(move |value, w, _| {
            if let Some(a) = value.parse::<usize>().ok().and_then(|i| auth.get(i)) {
                auth_select.emit(&NetworkSourcesAction::SelectAuthKind(*a));
            }
            w.refresh();
        });
        let mut fields = div()
            .grid()
            .grid_cols(ncols)
            .gap(px(12.))
            .w_full()
            .child(field(
                l(locale, "名称", "Name"),
                input(
                    "net-in-name",
                    &form.name,
                    l(locale, "我的 NAS", "My NAS"),
                    "name",
                    false,
                    actions,
                    pal,
                    window,
                    cx,
                )
                .max_length(64),
                pal,
            ))
            .child(field(l(locale, "协议", "Protocol"), protocol, pal))
            .child(field(
                l(locale, "地址", "Address"),
                input(
                    "net-in-host",
                    &form.host,
                    "nas.local 或 192.168.1.10",
                    "host",
                    false,
                    actions,
                    pal,
                    window,
                    cx,
                )
                .max_length(253),
                pal,
            ))
            .child(field(
                l(locale, "端口（可选）", "Port (optional)"),
                port_input(form, actions, pal, locale, window, cx),
                pal,
            ))
            .child(field(
                l(locale, "根路径", "Root Path"),
                input(
                    "net-in-root",
                    &form.root_path,
                    "/music",
                    "rootPath",
                    false,
                    actions,
                    pal,
                    window,
                    cx,
                ),
                pal,
            ))
            .child(field(
                l(locale, "认证方式", "Authentication"),
                authentication,
                pal,
            ));
        if form.auth_kind == NetworkAuthKind::Password {
            fields = fields
                .child(field(
                    l(locale, "用户名", "Username"),
                    input(
                        "net-in-user",
                        &form.username,
                        "",
                        "username",
                        false,
                        actions,
                        pal,
                        window,
                        cx,
                    ),
                    pal,
                ))
                .child(field(
                    l(locale, "密码", "Password"),
                    input(
                        "net-in-pass",
                        &form.password,
                        "",
                        "password",
                        true,
                        actions,
                        pal,
                        window,
                        cx,
                    ),
                    pal,
                ));
        }
        if form.auth_kind == NetworkAuthKind::PrivateKey {
            fields = fields
                .child(field(
                    l(locale, "私钥路径", "Private Key Path"),
                    input(
                        "net-in-key",
                        &form.key_path,
                        "C:\\Users\\me\\.ssh\\id_ed25519",
                        "keyPath",
                        false,
                        actions,
                        pal,
                        window,
                        cx,
                    ),
                    pal,
                ))
                .child(field(
                    l(
                        locale,
                        "私钥口令（可选，仅支持 ssh-agent / 无口令密钥）",
                        "Key passphrase (optional; ssh-agent / unencrypted keys only)",
                    ),
                    input(
                        "net-in-passphrase",
                        &form.passphrase,
                        "",
                        "passphrase",
                        true,
                        actions,
                        pal,
                        window,
                        cx,
                    ),
                    pal,
                ));
        }
        let save = actions.clone();
        let padding = (window.viewport_size().width.as_f32() * 0.02).clamp(16., 22.);
        Some(div().id("net-create-form").w_full().flex().flex_col().gap(px(16.)).p(px(padding))
            .rounded(px(16.)).border_1().border_color(pal.card_border.blend(pal.primary.opacity(0.22)))
            .bg(pal.card_bg.blend(pal.primary.opacity(0.05)))
            .child(div().flex().flex_col().gap(px(3.))
                .child(div().text_size(px(10.)).font_weight(FontWeight::EXTRA_BOLD).text_color(pal.primary).child(l(locale, "添加网络源", "Add Network Source")))
                .child(div().text_size(px(13.)).line_height(px(20.15)).text_color(pal.fg_muted).child(l(locale, "填写连接信息后保存并测试；凭据仅用于该来源连接。", "Enter connection details, then save and test; credentials are only used for this source."))))
            .child(div().w_full().on_children_prepainted(move |b, w, cx| {
                if let Some(b) = b.first() {
                    let n = ((b.size.width.as_f32() + 12.) / 217.).floor().max(1.) as u16;
                    if *cols.read(cx) != n { cols.update(cx, |v, _| *v = n); w.refresh(); }
                }
            }).child(fields))
            .child(div().flex().justify_end().child(BohrButton::new("net-save", l(locale, "保存并测试", "Save and Test"))
                .variant(BohrButtonVariant::Soft).size(BohrButtonSize::Pill)
                .icon(ThemeIconSlot::LibrarySelected).disabled(model.loading)
                .on_click(move |_, _, _| save.emit(&NetworkSourcesAction::SaveProfile))))
            .into_any_element())
    } else {
        None
    };
    let p = Presence::keyed("network-create-form", window, cx);
    let timing = Timing::new(
        crate::control_transition::policy(window, cx),
        Effect::NetworkForm,
        window,
        cx,
    );
    p.render(
        "network-create-form",
        body,
        Effect::NetworkForm,
        timing,
        None,
        None,
        window,
        cx,
    )
}
