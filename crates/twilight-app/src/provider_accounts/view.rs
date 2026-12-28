use super::*;
use twilight_theme::native_style::keyframes::Pose;
use gpui::{
    AnyElement, BoxShadow, ClipboardItem, Div, FontWeight, Hsla,
    ObjectFit, Render, SharedString, Window, div, img, linear_color_stop, linear_gradient, px,
    rgba,
};
use std::rc::Rc;
use twilight_ui::{ActiveThemeState, BohrInput, BohrPalette, icons::prime_icon};

fn col() -> Div {
    div().flex().flex_col().min_w_0()
}
fn row() -> Div {
    div().flex().items_center().min_w_0()
}
fn center() -> Div {
    col().items_center().justify_center()
}
fn text(s: impl Into<String>, size: f32, color: Hsla, bold: bool) -> Div {
    div()
        .min_w_0()
        .text_size(px(size))
        .text_color(color)
        .when(bold, |e| e.font_weight(FontWeight::BOLD))
        .child(s.into())
}
fn audit(key: &str, child: impl IntoElement) -> Div {
    let key = format!("accounts-{key}");
    div()
        .on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(key.clone(), b, cx))
        .child(child)
}
fn shadow(p: &BohrPalette) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: p.neutral_900.opacity(0.10),
        offset: gpui::point(px(0.), px(18.)),
        blur_radius: px(44.),
        spread_radius: px(0.),
        inset: false,
    }]
}
fn provider_icon(p: &Provider) -> &str {
    p.ui.as_ref()
        .map(|u| {
            u.icon
                .split_whitespace()
                .last()
                .unwrap_or("cloud")
                .trim_start_matches("pi-")
        })
        .filter(|s| !s.is_empty())
        .unwrap_or("cloud")
}
fn glyph(p: &Provider, pal: &BohrPalette, box_size: f32, size: f32) -> Div {
    let color =
        p.ui.as_ref()
            .and_then(|u| u.color.as_deref())
            .and_then(|v| gpui::Rgba::try_from(v).ok())
            .map(Hsla::from)
            .unwrap_or(pal.primary);
    center()
        .size(px(box_size))
        .flex_shrink_0()
        .rounded(px(box_size * 0.31))
        .bg(pal.primary_soft)
        .child(prime_icon(provider_icon(p), px(size), color))
}
fn moving(child:impl IntoElement,pose:Pose)->impl IntoElement {
    let [x,y,_,_,_]=pose.transform.unwrap_or([0.,0.,1.,1.,0.]);
    twilight_ui::css_motion::translated_target(child,gpui::point(px(x),px(y)),pose.opacity.unwrap_or(1.))
}
type Handler = Rc<dyn Fn(&mut Accounts, &mut Context<Accounts>)>;
fn interactive(
    id: &str,
    body: Div,
    enabled: bool,
    cx: &Context<Accounts>,
    handler: impl Fn(&mut Accounts, &mut Context<Accounts>) + 'static,
) -> AnyElement {
    focus_control(id, body, enabled, None, cx, handler)
}
fn focus_control(
    id: &str,
    body: Div,
    enabled: bool,
    focus: Option<gpui::FocusHandle>,
    cx: &Context<Accounts>,
    handler: impl Fn(&mut Accounts, &mut Context<Accounts>) + 'static,
) -> AnyElement {
    let h: Handler = Rc::new(handler);
    let hk = h.clone();
    audit(
        id,
        body.id(SharedString::from(format!("accounts-{id}")))
            .when_some(focus, |e, f| e.track_focus(&f))
            .when(enabled, |e| {
                e.tab_index(0)
                    .cursor_pointer()
                    .hover(|e| e.opacity(0.84))
                    .focus_visible(|e| e.border_2())
                    .on_click(cx.listener(move |s, _, _, cx| {
                        cx.stop_propagation();
                        h(s, cx)
                    }))
                    .on_key_down(cx.listener(move |s, e: &gpui::KeyDownEvent, _, cx| {
                        if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                            cx.stop_propagation();
                            hk(s, cx)
                        }
                    }))
            })
            .when(!enabled, |e| e.opacity(0.6)),
    )
    .into_any_element()
}
// Alpha mask for LoginPage.vue's radial highlight (center: 80% 20%, fade to 55%).
const PROFILE_GLOW: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 414 112" preserveAspectRatio="none"><defs><radialGradient id="g" gradientUnits="userSpaceOnUse" cx="331" cy="22" r="189"><stop stop-color="white"/><stop offset="1" stop-color="white" stop-opacity="0"/></radialGradient></defs><rect width="414" height="112" fill="url(#g)"/></svg>"##;
fn account_tone(cx: &gpui::App, key: &str, fallback: Hsla) -> Hsla {
    ActiveThemeState::try_global(cx).map(|t|t.tokens.color(key)).unwrap_or(fallback)
}
fn button(
    id: &str,
    title: &str,
    icon: &str,
    height: f32,
    bg: Hsla,
    fg: Hsla,
    enabled: bool,
    cx: &Context<Accounts>,
    f: impl Fn(&mut Accounts, &mut Context<Accounts>) + 'static,
) -> AnyElement {
    interactive(
        id,
        row()
            .justify_center()
            .h(px(height))
            .px(px(match id { "enter"=>30., "logout"=>24., _ if height<30.=>10., _=>20. }))
            .gap(px(6.))
            .rounded_full()
            .bg(bg)
            .when(id=="enter", |d|d
                .bg(linear_gradient(135.,linear_color_stop(bg,0.),linear_color_stop(account_tone(cx,"--te-primary-400",bg),1.)))
                .shadow(vec![BoxShadow{color:bg.opacity(0.34),offset:gpui::point(px(0.),px(8.)),blur_radius:px(24.),spread_radius:px(0.),inset:false}]))
            .text_color(fg)
            .text_size(px(if height < 30. { 12. } else { 14. }))
            .font_weight(FontWeight::SEMIBOLD)
            .when(!icon.is_empty(), |e| {
                e.child(prime_icon(
                    icon,
                    px(if height < 30. { 11. } else { 14. }),
                    fg,
                ))
            })
            .child(title.to_string()),
        enabled,
        cx,
        f,
    )
}
fn spinner(p: &BohrPalette, pose: Pose) -> AnyElement {
    let arc=gpui::svg().data(br#"<svg xmlns="http://www.w3.org/2000/svg" width="34" height="34" viewBox="0 0 34 34"><path fill="none" stroke="black" stroke-width="3" stroke-linecap="round" d="M6 7a15 15 0 0 1 23 1"/></svg>"#).size(px(34.)).absolute().inset_0().text_color(p.primary);
    let angle=pose.transform.map_or(0.,|v|v[4]);
    let arc=arc.with_transformation(gpui::Transformation::rotate(gpui::radians(angle.to_radians())));
    div()
        .relative()
        .size(px(34.))
        .child(
            div()
                .absolute()
                .inset_0()
                .rounded_full()
                .border_3()
                .border_color(p.primary_line),
        )
        .child(arc)
        .into_any_element()
}
fn back(p: &BohrPalette, cx: &Context<Accounts>) -> AnyElement {
    button(
        "back",
        "全部平台",
        "chevron-left",
        28.,
        p.subtle_bg,
        p.fg_muted,
        true,
        cx,
        |s, cx| {
            s.back(cx);
        },
    )
}
fn title(s: &str, p: &BohrPalette) -> Div {
    text(s, 23., p.neutral_900, true)
        .font_weight(FontWeight::EXTRA_BOLD)
        .text_center()
}
impl Accounts {
    fn avatar(&self, profile: &backend::Profile, size: f32, p: &BohrPalette, cx: &gpui::App) -> Div {
        let uri = profile.avatar.as_ref().and_then(|u| {
            if u.starts_with("data:image/") {
                Some(u.clone())
            } else if u.starts_with("https://") || u.starts_with("//") || u.starts_with("http://") {
                self.rt
                    .as_ref()?
                    .artwork()
                    .observe(u, twilight_core::ArtworkSize::Grid)
                    .map(|v| v.to_string())
            } else {
                None
            }
        });
        center()
            .size(px(size))
            .flex_shrink_0()
            .rounded_full()
            .overflow_hidden()
            .bg(linear_gradient(135.,linear_color_stop(p.primary,0.),linear_color_stop(account_tone(cx,"--te-primary-300",p.primary),1.)))
            .when(uri.is_none(), |d| {
                d.child(text(
                    profile
                        .name
                        .trim()
                        .chars()
                        .next()
                        .unwrap_or('?')
                        .to_string(),
                    size * 0.40,
                    p.on_accent,
                    true,
                ))
            })
            .when_some(uri, |d, u| {
                d.child(
                    img(twilight_ui::resolve_image_source(&u))
                        .size_full()
                        .rounded_full()
                        .object_fit(ObjectFit::Cover),
                )
            })
    }
    fn picker(&self, p: &BohrPalette,w:&mut Window, cx: &mut Context<Self>) -> Div {
        let mut list = col().gap(px(12.)).w_full();
        let mut samples=Vec::new();
        for (ix,c) in self.cards.iter().enumerate() {
            let state = c.state.as_ref().ok();
            let profile = state.and_then(|s| s.profile.as_ref());
            let on = state.is_some_and(|s| s.logged_in);
            let pill = if on {
                Some(("已连接", p.success))
            } else if backend::settings_only(&c.provider) {
                Some(("需配置", p.primary))
            } else {
                None
            };
            let desc = if on {
                format!(
                    "{} · 点击管理账号",
                    profile
                        .and_then(|v| if v.name.is_empty() {
                            v.uid.as_deref()
                        } else {
                            Some(v.name.as_str())
                        })
                        .unwrap_or("未知用户")
                )
            } else if c.checking {
                "正在检查登录状态…".into()
            } else {
                backend::description(&c.provider)
            };
            let id = c.provider.id.clone();
            let key = format!("provider-{id}");
            let pose=self.motion.row(ix,SharedString::from(format!("account-row-in-{}",c.provider.id)),self.motion_tier,w,cx);
            let row=interactive(
                &key,
                row()
                    .w_full()
                    .px(px(18.))
                    .py(px(15.))
                    .gap(px(15.))
                    .bg(p.card_bg)
                    .rounded(px(18.))
                    .border_1()
                    .border_color(p.card_border)
                    .child(glyph(&c.provider, p, 48., 21.))
                    .child(
                        col()
                            .flex_1()
                            .gap(px(4.))
                            .child(
                                row()
                                    .gap(px(8.))
                                    .child(
                                        text(&c.provider.name, 15., p.neutral_900, true).truncate(),
                                    )
                                    .when_some(pill, |d, (s, c)| {
                                        d.child(
                                            text(s, 11., c, true)
                                                .px(px(8.))
                                                .rounded_full()
                                                .bg(c.opacity(0.12)),
                                        )
                                    }),
                            )
                            .child(text(desc, 12., p.fg_muted, false).truncate()),
                    )
                    .when_some(profile.filter(|v| v.avatar.is_some()), |d, v| {
                        d.child(self.avatar(v, 30., p, cx))
                    })
                    .child(prime_icon("chevron-right", px(14.), p.fg_muted)),
                true,
                cx,
                move |s, cx| s.select(&id, cx),
            );
            if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some(){samples.push(serde_json::json!({"id":c.provider.id,"y":pose.transform.map(|v|v[1]),"alpha":pose.opacity}));}
            list=list.child(moving(row,pose));
        }
        if !samples.is_empty(){cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert("account-picker-poses".into(),serde_json::to_string(&samples).unwrap());}
        col()
            .gap(px(20.))
            .child(
                center()
                    .gap(px(8.))
                    .child(title("选择你的音乐平台", p))
                    .child(
                        text(
                            "登录一个平台，把它的曲库接进 Twilight Echo",
                            13.,
                            p.fg_muted,
                            false,
                        )
                        .text_center(),
                    ),
            )
            .when(self.cards.is_empty(), |e| {
                e.child(text(
                    "暂无可用的登录平台，请在扩展中心启用流媒体插件。",
                    13.,
                    p.fg_muted,
                    false,
                ))
            })
            .child(list)
    }
    fn form(&self, p: &BohrPalette, cx: &Context<Self>) -> Div {
        let mut form = col().w_full().my(px(24.)).gap(px(18.));
        for (i, (id, label, hint)) in [
            (
                "server-url",
                "服务器地址",
                "https://music.example.com/jellyfin",
            ),
            ("server-user", "用户名", ""),
            ("server-password", "密码", ""),
        ]
        .into_iter()
        .enumerate()
        {
            let target = cx.weak_entity();
            let submit = target.clone();
            let key = SharedString::from(format!(
                "accounts-field-{id}-{}",
                self.selected.as_deref().unwrap_or("")
            ));
            let input = BohrInput::new(key, self.fields[i].clone())
                .placeholder(hint)
                .masked(i == 2)
                .disabled(self.busy)
                .h(px(42.))
                .rounded(px(10.))
                .on_change(move |v, _, cx| {
                    let _ = target.update(cx, |s, cx| {
                        s.fields[i] = v;
                        cx.notify();
                    });
                })
                .on_submit(move |_, _, cx| {
                    let _ = submit.update(cx, |s, cx| s.submit(cx));
                });
            form = form.child(
                col()
                    .gap(px(8.))
                    .child(text(label, 14., p.neutral_900, false))
                    .child(audit(id, input)),
            );
        }
        form.when(!self.error.is_empty(), |d| {
            d.child(text(&self.error, 14., p.fg_muted, false))
        })
        .child(interactive(
            "server-submit",
            center()
                .h(px(42.))
                .w_full()
                .rounded(px(10.))
                .bg(p.card_bg)
                .border_1()
                .border_color(p.card_border)
                .child(text(
                    if self.busy {
                        "正在连接…"
                    } else {
                        "连接服务器"
                    },
                    14.,
                    p.neutral_900,
                    false,
                )),
            !self.busy,
            cx,
            |s, cx| s.submit(cx),
        ))
    }
    fn qr_panel(&self, provider: &Provider, p: &BohrPalette, poses: [Pose;3], cx: &Context<Self>) -> Div {
        let browser = provider
            .ui
            .as_ref()
            .is_some_and(|u| u.show_browser_button == Some(true));
        let mut body = center().gap(px(18.)).pt(px(6.));
        if self.stage == Stage::Notice {
            return body.child(text("确认免责声明后继续登录", 13., p.fg_muted, false).my(px(36.)));
        }
        if self.stage == Stage::Official {
            body = body.child(spinner(p,poses[2])).child(
                text(
                    "请在打开的登录窗口扫码或授权，完成后会自动返回",
                    13.,
                    p.fg_muted,
                    false,
                )
                .max_w(px(304.))
                .text_center(),
            );
        } else if browser {
            body = body.child(spinner(p,poses[2])).child(
                text(
                    "已在浏览器中打开授权页面，完成授权后将自动登录",
                    13.,
                    p.fg_muted,
                    false,
                )
                .max_w(px(304.))
                .text_center(),
            );
            if self.stage == Stage::Expired {
                body = body.child(button(
                    "qr-refresh",
                    "授权已过期，重新登录",
                    "refresh",
                    40.,
                    p.subtle_bg,
                    p.fg,
                    true,
                    cx,
                    |s, cx| s.retry(cx),
                ));
            } else if let Some(url) = self.qr.as_ref().and_then(|q| q.auth_url.clone()) {
                body = body.child(button(
                    "browser",
                    "重新打开浏览器",
                    "external-link",
                    40.,
                    p.subtle_bg,
                    p.fg,
                    true,
                    cx,
                    move |_, cx| cx.open_url(&url),
                ));
            }
        } else {
            // The source uses a 1 px outer ring, not an inset border: the
            // scan gradient and four corners are positioned from the full square.
            let mut qr_shadow=shadow(p);
            qr_shadow.push(BoxShadow{inset:false,color:p.card_border,offset:gpui::point(px(0.),px(0.)),blur_radius:px(0.),spread_radius:px(1.)});
            let mut frame = center()
                .relative()
                .size(px(214.))
                .flex_shrink_0()
                .rounded(px(22.))
                .bg(Hsla::white())
                .shadow(qr_shadow)
                .overflow_hidden();
            for (top, left) in [(true, true), (true, false), (false, true), (false, false)] {
                frame = frame.child(
                    div()
                        .absolute()
                        .size(px(22.))
                        .border_color(p.primary)
                        .when(top, |d| d.top(px(10.)).border_t_2())
                        .when(!top, |d| d.bottom(px(10.)).border_b_2())
                        .when(left, |d| d.left(px(10.)).border_l_2())
                        .when(!left, |d| d.right(px(10.)).border_r_2())
                        .when(top && left, |d| d.rounded_tl(px(10.)))
                        .when(top && !left, |d| d.rounded_tr(px(10.)))
                        .when(!top && left, |d| d.rounded_bl(px(10.)))
                        .when(!top && !left, |d| d.rounded_br(px(10.))),
                );
            }
            if self.stage == Stage::Expired {
                frame = frame.child(interactive(
                    "qr-refresh",
                    center()
                        .size(px(214.))
                        .bg(p.card_bg.opacity(0.92))
                        .gap(px(10.))
                        .child(prime_icon("refresh", px(24.), p.fg_muted))
                        .child(text("点击刷新二维码", 13., p.fg_muted, true)),
                    !self.busy,
                    cx,
                    |s, cx| s.retry(cx),
                ));
            } else if let Some(q) = self.qr.as_ref().and_then(|q| q.image.as_ref()) {
                frame = frame.child(img(q.clone()).size(px(178.)).object_fit(ObjectFit::Contain));
                if self.stage == Stage::Ready {
                    let pose=poses[0];
                    frame=frame.child(div().absolute().left(px(14.)).right(px(14.))
                        .top(px(pose.transform.map_or(0.,|t|t[1]))).h(px(44.))
                        .bg(linear_gradient(180.,linear_color_stop(p.primary.opacity(0.),0.),linear_color_stop(p.primary.opacity(0.22),1.)))
                        .border_b_2().border_color(p.primary.opacity(0.70)).opacity(pose.opacity.unwrap_or(1.)));
                }
            } else {
                frame = frame.child(spinner(p,poses[2]));
            }
            let msg = match self.stage {
                Stage::Ready => provider
                    .ui
                    .as_ref()
                    .and_then(|u| u.login_instructions.as_deref())
                    .unwrap_or("打开手机 App 扫码登录"),
                Stage::Scanned => "已扫码，请在手机上确认",
                Stage::Expired => "二维码已过期",
                _ => "正在生成二维码…",
            };
            let fg = if self.stage == Stage::Scanned {
                p.success
            } else {
                p.primary
            };
            body = body.child(audit("qr-frame", frame)).child(
                row()
                    .gap(px(8.))
                    .child(center().size(px(8.)).child(div().size(px(8.*poses[1].transform.map_or(1.,|t|t[2]))).rounded_full().bg(fg).opacity(poses[1].opacity.unwrap_or(1.))))
                    .child(text(
                        msg,
                        13.,
                        if self.stage == Stage::Scanned {
                            fg
                        } else {
                            p.fg
                        },
                        false,
                    )),
            );
        }
        let mut actions = row().justify_center().flex_wrap().gap(px(10.));
        for a in backend::extras(provider) {
            let m = a.method.clone();
            actions = actions.child(button(
                &format!("action-{m}"),
                &a.label,
                a.icon
                    .split_whitespace()
                    .last()
                    .unwrap_or("")
                    .trim_start_matches("pi-"),
                40.,
                p.subtle_bg,
                p.fg,
                self.stage != Stage::Official,
                cx,
                move |s, cx| s.official(&m, cx),
            ));
        }
        body.when(backend::extras(provider).next().is_some(), |d| {
            d.child(actions)
        })
    }
    fn profile(&self, provider: &Provider, p: &BohrPalette,w:&mut Window, cx: &mut Context<Self>) -> Div {
        let v = self
            .card()
            .and_then(|c| c.state.as_ref().ok()?.profile.as_ref())
            .cloned()
            .unwrap_or_default();
        let mut stats = row()
            .justify_center()
            .gap(px(30.))
            .px(px(30.))
            .py(px(14.))
            .rounded(px(16.))
            .bg(p.subtle_bg);
        let stat = |n: String, l: &str| {
            center()
                .gap(px(3.))
                .child(text(n, 17., p.neutral_900, true))
                .child(text(l, 11., p.fg_muted, false))
        };
        for (n, l) in [(&v.follows, "关注"), (&v.followers, "粉丝")] {
            if let Some(n) = n {
                stats = stats.child(stat(n.clone(), l));
            }
        }
        let uid = v.uid.clone();
        stats = stats.child(interactive(
            "copy-uid",
            stat(
                uid.clone().unwrap_or_else(|| "—".into()),
                if self.copied {
                    "已复制 ✓"
                } else {
                    "UID · 复制"
                },
            ),
            uid.is_some(),
            cx,
            move |s, cx| {
                if let Some(uid) = &uid {
                    cx.write_to_clipboard(ClipboardItem::new_string(uid.clone()));
                    s.copied = true;
                    let rev = s.revision;
                    cx.spawn(async move |this, cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(1600))
                            .await;
                        let _ = this.update(cx, |s, cx| {
                            if rev == s.revision {
                                s.copied = false;
                                cx.notify();
                            }
                        });
                    })
                    .detach();
                    cx.notify();
                }
            },
        ));
        let (danger_bg,danger_fg) = if p.is_dark {
            (rgba(0xd94f7d29).into(),rgba(0xf9a8c2ff).into())
        } else {(rgba(0xfef2f2ff).into(),rgba(0xb91c1cff).into())};
        let card = col()
            .items_center()
            .border_1()
            .border_color(p.card_border)
            .bg(p.card_bg)
            .rounded(px(22.))
            .shadow(shadow(p))
            .overflow_hidden()
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(px(112.))
                    .flex_shrink_0()
                    .overflow_hidden()
                    .bg(linear_gradient(
                        140.,
                        linear_color_stop(p.card_bg.blend(p.primary.opacity(0.26)), 0.),
                        linear_color_stop(p.card_bg.blend(p.primary.opacity(0.08)), 1.),
                    ))
                    .child(gpui::svg().data(PROFILE_GLOW).absolute().inset_0().size_full().text_color(account_tone(cx,"--te-primary-300",p.primary).opacity(0.34)))
                    .child(
                        div()
                            .absolute()
                            .right(px(26.))
                            .bottom(px(-14.))
                            .child(prime_icon(
                                provider_icon(provider),
                                px(96.),
                                p.primary.opacity(0.18),
                            )),
                    ),
            )
            .child(
                div()
                    .relative()
                    .mt(px(-46.))
                    .p(px(5.))
                    .rounded_full()
                    .bg(p.card_bg)
                    .child(self.avatar(&v, 92., p, cx)),
            )
            .child(
                center()
                    .mt(px(14.))
                    .gap(px(8.))
                    .child(text(
                        if v.name.is_empty() {
                            "未知用户"
                        } else {
                            &v.name
                        },
                        25.,
                        p.neutral_900,
                        true,
                    ))
                    .child(
                        row()
                            .h(px(24.))
                            .gap(px(6.))
                            .px(px(12.))
                            .bg(p.primary_soft)
                            .rounded_full()
                            .child(prime_icon(provider_icon(provider), px(12.), p.primary))
                            .child(text(&provider.name, 12., p.primary, true)),
                    ),
            )
            .child(
                text(
                    if v.signature.is_empty() {
                        "这位听众很安静，还没有留下签名"
                    } else {
                        &v.signature
                    },
                    13.,
                    p.fg_muted,
                    false,
                )
                .mt(px(12.))
                .px(px(36.))
                .text_center(),
            )
            .child(div().mt(px(20.)).child(stats))
            .child(
                row()
                    .justify_center()
                    .gap(px(12.))
                    .flex_wrap()
                    .mt(px(24.))
                    .mb(px(28.))
                    .child(button(
                        "enter",
                        "进入流媒体",
                        "play",
                        46.,
                        p.primary,
                        p.on_accent,
                        !self.busy,
                        cx,
                        |s, _| s.finish(),
                    ))
                    .child(button(
                        "logout",
                        if self.confirmed {
                            "确认退出？"
                        } else {
                            "退出登录"
                        },
                        "",
                        46.,
                        if self.confirmed {
                            danger_fg
                        } else {
                            danger_bg
                        },
                        if self.confirmed {
                            p.on_danger
                        } else {
                            danger_fg
                        },
                        !self.busy,
                        cx,
                        |s, cx| s.logout(cx),
                    )),
            );
        let pose=self.motion.pose(7,"account-profile-in",self.motion_tier,1.,w,cx);
        if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some(){cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert("account-profile-pose".into(),serde_json::json!([pose.transform.map(|v|v[1]),pose.opacity]).to_string());}
        col().gap(px(14.)).child(center().child(back(p,cx))).child(moving(card,pose))
    }
    fn notice(
        &self,
        provider: &Provider,
        p: &BohrPalette,
        ww: f32,
        hh: f32,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let mut copy = col().gap(px(12.)).text_size(px(14.)).line_height(px(24.5));
        for line in [
            "Twilight Echo 提供插件接入能力，音源服务与内容由对应平台提供。",
            "使用插件须遵守对应平台的服务条款，仅访问你有权使用的内容。登录不会授予额外的会员或版权权限。",
            "第三方接口可能变更或限制访问。请自行判断并承担账号授权及使用插件的相关风险。",
        ] {
            copy = copy.child(div().child(line));
        }
        let ctrl = |id: &str,
                    label: &str,
                    primary: bool,
                    cx: &Context<Self>,
                    f: fn(&mut Accounts, &mut Context<Accounts>)| {
            let id_at_notice = provider.id.clone();
            let rev = self.revision;
            focus_control(
                id,
                center()
                    .min_h(px(42.))
                    .px(px(18.))
                    .rounded(px(12.))
                    .border_1()
                    .border_color(if primary { p.primary } else { p.card_border })
                    .bg(if primary { p.primary } else { p.subtle_bg })
                    .child(text(
                        label,
                        14.,
                        if primary { p.on_accent } else { p.neutral_900 },
                        primary,
                    )),
                true,
                self.notice_focus
                    .as_ref()
                    .map(|h| h[usize::from(primary)].clone()),
                cx,
                move |s, cx| {
                    if s.stage == Stage::Notice
                        && s.selected.as_ref() == Some(&id_at_notice)
                        && s.revision == rev
                    {
                        f(s, cx);
                    }
                },
            )
        };
        center()
            .absolute()
            .inset_0()
            .bg(rgba(0x080c147a))
            .id("accounts-modal-backdrop")
            .capture_key_down(cx.listener(|s, e: &gpui::KeyDownEvent, w, cx| {
                match e.keystroke.key.as_str() {
                    "escape" => {
                        cx.stop_propagation();
                        s.back(cx);
                    }
                    "tab" => {
                        cx.stop_propagation();
                        w.prevent_default();
                        if let Some(handles) = s.notice_focus.as_ref() {
                            handles[usize::from(handles[0].is_focused(w))].focus(w, cx);
                        }
                    }
                    _ => (),
                }
            }))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(audit(
                "notice",
                col()
                    .id("accounts-notice-scroll")
                    .overflow_y_scroll()
                    .w(px((ww - 32.).min(480.)))
                    .max_h(px((hh - 48.).max(120.)))
                    .rounded(px(22.))
                    .border_1()
                    .border_color(p.card_border)
                    .bg(p.card_bg.opacity(1.))
                    .p(px(if ww <= 420. { 24. } else { 28. }))
                    .shadow(shadow(p))
                    .child(text(
                        format!("登录 {}", provider.name),
                        13.,
                        p.neutral_500,
                        false,
                    ))
                    .child(
                        text("免责声明", 24., p.neutral_900, true)
                            .mt(px(6.))
                            .mb(px(20.)),
                    )
                    .child(copy)
                    .child(
                        row()
                            .mt(px(26.))
                            .gap(px(12.))
                            .justify_end()
                            .child(ctrl("notice-cancel", "取消", false, cx, |s, cx| {
                                s.back(cx);
                            }))
                            .child(ctrl(
                                "notice-accept",
                                "同意并继续",
                                true,
                                cx,
                                |s, cx| s.accept(cx),
                            )),
                    ),
            ))
    }
}
impl Render for Accounts {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let ww = w.viewport_size().width.as_f32();
        let hh = w.viewport_size().height.as_f32();
        if self.stage == Stage::Notice && self.notice_focus.is_none() {
            let handles = [cx.focus_handle(), cx.focus_handle()];
            handles[0].focus(w, cx);
            self.notice_focus = Some(handles);
        } else if self.stage != Stage::Notice {
            self.notice_focus = None;
        }
        if self.visibility.is_none() && self.active {
            self.visible = w.is_visible();
            let target = cx.weak_entity();
            self.visibility = Some(w.observe_window_visibility(move |v, _, cx| {
                let _ = target.update(cx, |s, cx| {
                    s.visible = v.is_visible();
                    if !s.visible && s.polling {
                        s.invalidate();
                    } else if s.visible {
                        s.arm_poll(cx);
                    }
                });
            }));
        }
        let prov = self.provider();
        // LoginPage.vue uses the softer danger foreground for copy and icon,
        // rather than the solid destructive-action fill.
        let theme=cx.global::<ActiveThemeState>();
        let dark=theme.tone==twilight_theme::ThemeTone::Dark;
        let soft_error=theme.tokens.color_opt("--te-danger-soft-fg").unwrap_or_else(||rgba(if dark{0xf9a8c2ff}else{0xb91c1cff}).into());
        let soft_error_bg=theme.tokens.color_opt("--te-danger-soft-bg").unwrap_or_else(||rgba(if dark{0xd94f7d29}else{0xfef2f2ff}).into());
        self.motion.resolve(cx);
        if self.stage==Stage::List{self.motion.prepare_rows(self.cards.len(),cx);}
        let tier=self.motion_tier;
        let pose=|i,id,side,w:&mut Window,cx:&mut Context<Self>|self.motion.pose(i,id,tier,side,w,cx);
        let blobs=[pose(0,"account-blob-a",520.,w,cx),pose(1,"account-blob-b",420.,w,cx)].map(|p|p.transform.unwrap_or([0.,0.,1.,1.,0.]));
        let scan=if self.stage==Stage::Ready {pose(2,"account-qr-scan",44.,w,cx)}else{Pose::default()};
        let dot=match self.stage {Stage::Ready=>pose(3,"account-qr-dot",8.,w,cx),Stage::Scanned=>pose(4,"account-qr-dot",8.,w,cx),_=>Pose::default()};
        let spinning_browser=prov.as_ref().and_then(|p|p.ui.as_ref()).is_some_and(|u|u.show_browser_button==Some(true)) && matches!(self.stage,Stage::Generating|Stage::Ready|Stage::Scanned|Stage::Expired);
        let spin=if spinning_browser || matches!(self.stage,Stage::Loading|Stage::Official|Stage::Generating) || self.stage==Stage::Ready && self.qr.as_ref().is_some_and(|q|q.image.is_none()) {pose(5,"account-spinner",34.,w,cx)}else{Pose::default()};
        let colors=[account_tone(cx,"--te-primary-500",p.primary),account_tone(cx,"--te-primary-300",p.primary)];
        if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some() {
            let sample=serde_json::json!({"sky":blobs,"scan":scan.transform,"scanAlpha":scan.opacity,"dot":dot.transform,"dotAlpha":dot.opacity,"spinner":spin.transform,"tier":tier});
            cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert("account-ornaments".into(),sample.to_string());
        }
        let stage = match (self.stage, prov.as_ref()) {
            (Stage::Loading, _) => center()
                .min_h(px(264.))
                .gap(px(14.))
                .child(spinner(&p,spin))
                .child(text("正在连接在线音源…", 13., p.fg_muted, false)),
            (Stage::Success, _) => center()
                .min_h(px(264.))
                .gap(px(14.))
                .child(super::success_ink::badge(&self.motion,tier,&p,w,cx))
                .child(title("登录成功", &p))
                .child(text("正在为你打开流媒体…", 13., p.fg_muted, false)),
            (Stage::Error, _) => center()
                .min_h(px(264.))
                .gap(px(14.))
                .child(
                    center()
                        .size(px(58.))
                        .rounded_full()
                        .bg(soft_error_bg)
                        .child(prime_icon("exclamation-circle", px(26.), soft_error)),
                )
                .child(text(&self.error, 13., soft_error, false).max_w(px(340.)).text_center())
                .child(
                    row()
                        .gap(px(12.))
                        .child(button(
                            "retry",
                            "重试",
                            "",
                            46.,
                            p.primary,
                            p.on_accent,
                            !self.busy,
                            cx,
                            |s, cx| s.retry(cx),
                        ))
                        .when(self.can_back(), |d| {
                            d.child(button(
                                "error-back",
                                "返回平台列表",
                                "",
                                40.,
                                p.subtle_bg,
                                p.fg,
                                true,
                                cx,
                                |s, cx| {
                                    s.back(cx);
                                },
                            ))
                        }),
                ),
            (Stage::Profile, Some(prov)) => self.profile(prov, &p,w, cx),
            (Stage::List, _) | (_, None) => self.picker(&p,w, cx),
            (_, Some(prov)) => col()
                .gap(px(20.))
                .child(
                    center()
                        .gap(px(8.))
                        .when(self.stage != Stage::Notice, |d| d.child(back(&p, cx)))
                        .child(
                            row()
                                .gap(px(10.))
                                .child(glyph(prov, &p, 34., 17.))
                                .child(title(&format!("登录 {}", prov.name), &p)),
                        ),
                )
                .child(if self.stage == Stage::Server {
                    self.form(&p, cx)
                } else {
                    self.qr_panel(prov, &p, [scan,dot,spin],cx)
                }),
        };
        center()
            .relative()
            .size_full()
            .min_h_0()
            .overflow_hidden()
            .font_family(p.font_family.clone())
            .text_color(p.neutral_900)
            .child(super::sky::Sky::render(&mut self.sky,ww,(hh-40.).max(1.),colors,blobs))
            .child(audit(
                "shell",
                col()
                    .id("accounts-shell")
                    .relative()
                    .w(px((ww - 48.).min(496.)))
                    .max_h(px((hh - if hh <= 600. { 72. } else { 110. }).max(130.)))
                    .overflow_y_scroll()
                    .rounded(px(22.))
                    .border_1()
                    .border_color(p.card_border)
                    .bg(p.card_bg)
                    .shadow(shadow(&p))
                    .px(px(if ww < 460. { 24. } else { 40. }))
                    .py(px(38.))
                    .child(stage),
            ))
            .when_some(prov.filter(|_| self.stage == Stage::Notice), |d, prov| {
                d.child(self.notice(&prov, &p, ww, hh, cx))
            })
    }
}
