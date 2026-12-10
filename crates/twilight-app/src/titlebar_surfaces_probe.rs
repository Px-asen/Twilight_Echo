//! Supplemental production caption material, extension icon and notice transitions.
use super::*;
use std::{path::Path, time::Instant};

fn input(
    h: Caption,
    id: Option<&str>,
    offset: [f32; 2],
    phase: &str,
    cx: &mut AsyncApp,
) -> anyhow::Result<Instant> {
    let time = Instant::now();
    cx.update_window(h.into(), |_, w, cx| {
        let p = if let Some(id) = id {
            let key = format!("window:{:?}:{id}", w.window_handle().window_id());
            let b = cx.global::<twilight_ui::audit::NativeUiAudit>().elements[&key][0];
            point(
                px(b[0] + b[2] / 2. + offset[0]),
                px(b[1] + b[3] / 2. + offset[1]),
            )
        } else {
            point(px(150.), px(65.))
        };
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: p,
                ..Default::default()
            }),
            cx,
        );
        if phase == "down" {
            w.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    position: p,
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
        }
        if phase == "up" {
            w.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    position: p,
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
        }
        w.refresh();
        w.draw(cx).clear(cx);
    })?;
    Ok(time)
}
async fn sample(
    h: Caption,
    out: &Path,
    name: &str,
    input: Instant,
    delay: u64,
    cx: &mut AsyncApp,
) -> anyhow::Result<serde_json::Value> {
    cx.background_executor()
        .timer(Duration::from_millis(delay))
        .await;
    motion::frame(h, out, name, input, cx)
}
pub(super) async fn run(
    h: Caption,
    out: &Path,
    cx: &mut AsyncApp,
) -> anyhow::Result<serde_json::Value> {
    h.update(cx, |view, w, cx| {
        view.model.window.close_only = false;
        view.model.titlebar_preview = false;
        view.model.unread_notices = 0;
        view.model.active_tasks = 0;
        view.model.plugin_title_buttons = vec![twilight_shell::view_model::PluginTitleButton {
            plugin_id: "caption-fixture".into(),
            button_id: "sparkle".into(),
            title: "标题栏扩展".into(),
            active: false,
        }];
        view.theme
            .set_surface_material(twilight_theme::SurfaceMaterial::LiquidGlass);
        let mut background = twilight_theme::AppBackgroundSettings::default();
        background.global.light = "#dce7ef".into();
        background.global.dark = "#18232f".into();
        background.global.customized = Some(true);
        view.theme.set_app_background(background);
        ActiveThemeState::set_window_theme(w.window_handle().window_id(), view.theme.clone(), cx);
        cx.notify();
    })?;
    input(h, None, [0., 0.], "move", cx)?;
    settle(h, cx).await?;
    let mut records = vec![motion::frame(h, out, "liquid-rest", Instant::now(), cx)?];
    let pressed = input(h, Some("tb-menu"), [-12., -8.], "down", cx)?;
    records.push(sample(h, out, "liquid-menu-pressed", pressed, 200, cx).await?);
    input(h, None, [0., 0.], "up", cx)?;
    settle(h, cx).await?;
    let pressed = input(h, Some("tb-min"), [0., 0.], "down", cx)?;
    records.push(sample(h, out, "liquid-window-mid", pressed, 25, cx).await?);
    records.push(sample(h, out, "liquid-window-end", pressed, 160, cx).await?);
    let release = input(h, None, [0., 0.], "up", cx)?;
    records.push(sample(h, out, "liquid-window-release-mid", release, 35, cx).await?);
    records.push(sample(h, out, "liquid-window-release-end", release, 260, cx).await?);
    h.update(cx, |view, w, cx| {
        view.theme
            .set_surface_material(twilight_theme::SurfaceMaterial::Standard);
        ActiveThemeState::set_window_theme(w.window_handle().window_id(), view.theme.clone(), cx);
        cx.notify();
    })?;
    settle(h, cx).await?;
    let notice = Instant::now();
    h.update(cx, |view, _, cx| {
        view.model.unread_notices = 1;
        cx.notify();
    })?;
    input(h, None, [0., 0.], "move", cx)?;
    records.push(sample(h, out, "notice-dot-enter-mid", notice, 55, cx).await?);
    records.push(sample(h, out, "notice-dot-enter-end", notice, 260, cx).await?);
    let notice = Instant::now();
    h.update(cx, |view, _, cx| {
        view.model.unread_notices = 0;
        view.model.notifications_open = true;
        cx.notify();
    })?;
    input(h, None, [0., 0.], "move", cx)?;
    records.push(sample(h, out, "notice-dot-leave-mid", notice, 55, cx).await?);
    records.push(sample(h, out, "notice-dot-leave-end", notice, 260, cx).await?);
    let result = json!({"records":records,"realTime":true,"cssDurationsUnchanged":true,"fullSharedComponent":true});
    fs::write(
        out.join("surfaces-receipt.json"),
        serde_json::to_vec_pretty(&result)?,
    )?;
    let state = |name: &str, key: &str| {
        records.iter().find(|v| v["name"] == name).unwrap()["state"][key].clone()
    };
    anyhow::ensure!(
        state("liquid-window-mid", "titlebar-scale-tb-min")["moving"] == true,
        "window press middle was not captured"
    );
    anyhow::ensure!(
        state("liquid-window-end", "titlebar-scale-tb-min")["scale"]
            .as_f64()
            .is_some_and(|v| (v - 0.94).abs() < 0.001),
        "liquid window scale endpoint differs"
    );
    for name in ["notice-dot-enter-mid", "notice-dot-leave-mid"] {
        anyhow::ensure!(
            state(name, "titlebar-notification-dot-motion")["moving"] == true,
            "notice dot middle was not captured: {name}"
        );
    }
    Ok(result)
}
