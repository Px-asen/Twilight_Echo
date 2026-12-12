//! Real shared caption controls dispatch into an isolated recorder window.
use super::*;
use gpui::{prelude::*, *};
use std::path::Path;
use twilight_shell::view_model::{ShellActions, ShellViewModel};
#[path = "titlebar_motion_probe.rs"]
mod motion;
#[path = "titlebar_surfaces_probe.rs"]
mod surfaces;

struct Connections {
    model: ShellViewModel,
    theme: ActiveThemeState,
    actions: ShellActions,
}
impl Render for Connections {
    fn render(&mut self, w: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.model.window.width = w.viewport_size().width.as_f32();
        self.model.window.height = w.viewport_size().height.as_f32();
        let background = self
            .theme
            .resolved_page_background(Some(twilight_theme::AppBackgroundPage::Local));
        let fill = if background.color_override {
            twilight_ui::parse_css_color(if self.theme.tone == twilight_theme::ThemeTone::Dark {
                &background.background.dark
            } else {
                &background.background.light
            })
            .unwrap_or(self.theme.palette.app_bg)
        } else {
            self.theme.palette.app_bg
        };
        let root = div().size_full().bg(fill).child(
            twilight_shell::title_bar::render_title_bar_with_theme(
                &self.model,
                &self.actions,
                Some(&self.theme),
            ),
        );
        let mut root = twilight_ui::native_style_scope::scope(
            root,
            twilight_theme::native_style::Element::new("div", &["app-shell"]),
        );
        if let Some(context) =
            twilight_ui::native_style_scope::StyleContext::from_theme(&self.theme)
        {
            root = root.document(context);
        }
        root
    }
}
type Caption = WindowHandle<Connections>;
async fn settle(h: Caption, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..4 {
        cx.update_window(h.into(), |_, w, cx| {
            hidden(w)?;
            w.simulate_next_frame(cx);
            w.refresh();
            w.draw(cx).clear(cx);
            Ok::<_, anyhow::Error>(())
        })??;
        cx.background_executor()
            .timer(Duration::from_millis(60))
            .await;
    }
    Ok(())
}
fn pointer(h: Caption, id: &str, cx: &mut AsyncApp) -> anyhow::Result<bool> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let key = format!("window:{:?}:{id}", w.window_handle().window_id());
        let b = cx
            .global::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .get(&key)
            .and_then(|r| r.first())
            .ok_or_else(|| anyhow::anyhow!("caption fixture missing {key}"))?;
        let position = point(px(b[0] + b[2] / 2.), px(b[1] + b[3] / 2.));
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                position,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        let release = w.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                position,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(!release.propagate)
    })?
}
fn capture(
    h: Caption,
    out: &Path,
    name: &str,
    cx: &mut AsyncApp,
) -> anyhow::Result<serde_json::Value> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        w.draw(cx).clear(cx);
        w.render_to_image()?.save(out.join(format!("{name}.png")))?;
        Ok::<_, anyhow::Error>(())
    })??;
    let value = h.update(cx, |view, w, cx| {
        let prefix = format!("window:{:?}:", w.window_handle().window_id());
        let audit = cx.global::<twilight_ui::audit::NativeUiAudit>();
        let states = audit
            .values
            .iter()
            .filter_map(|(k, v)| k.strip_prefix(&prefix).map(|k| (k.to_owned(), v.clone())))
            .collect::<std::collections::BTreeMap<_, _>>();
        let bounds = audit
            .elements
            .iter()
            .filter_map(|(k, v)| k.strip_prefix(&prefix).map(|k| (k.to_owned(), v.clone())))
            .collect::<std::collections::BTreeMap<_, _>>();
        json!({"name":name,"model":view.model,"states":states,"bounds":bounds})
    })?;
    fs::write(
        out.join(format!("{name}-receipt.json")),
        serde_json::to_vec_pretty(&value)?,
    )?;
    Ok(value)
}
pub(super) async fn run(
    out: &Path,
    theme: ActiveThemeState,
    cx: &mut AsyncApp,
) -> anyhow::Result<serde_json::Value> {
    let calls = Arc::new(Mutex::new(Vec::<String>::new()));
    let recorded = calls.clone();
    let h = cx.update(|cx| {
        let mut options = main_window_options(cx);
        options.show = false;
        options.focus = false;
        options.window_bounds = Some(WindowBounds::Windowed(Bounds::new(
            point(px(0.), px(0.)),
            size(px(1180.), px(120.)),
        )));
        options.window_min_size = Some(size(px(320.), px(80.)));
        cx.open_window_sync(options, |_, cx| {
            cx.new(|_| Connections {
                model: ShellViewModel {
                    theme_mode: ThemeMode::Light,
                    ..Default::default()
                },
                theme,
                actions: ShellActions::with_handler(move |a| {
                    recorded.lock().unwrap().push(format!("{a:?}"))
                }),
            })
        })
    })?;
    let hwnd = cx.update_window(h.into(), |_, w, _| {
        crate::capture::extract_window_hwnd(w).unwrap().0 as usize
    })?;
    cx.background_executor()
        .spawn(async move {
            super::super::super::settings_navigation_probe::size_hidden(hwnd, 1180, 120)
        })
        .await?;
    settle(h, cx).await?;
    let mut records = Vec::new();
    for id in ["tb-min", "tb-max", "tb-close"] {
        anyhow::ensure!(
            pointer(h, id, cx)?,
            "{id} also reached the native caption handler"
        );
        settle(h, cx).await?;
    }
    anyhow::ensure!(
        *calls.lock().unwrap() == ["WindowMinimize", "WindowMaximizeOrRestore", "WindowClose"],
        "window caption dispatch differs: {:?}",
        calls.lock().unwrap()
    );
    records.push(capture(h, out, "window-control-connections", cx)?);
    h.update(cx, |view, _, cx| {
        view.model.titlebar_preview = true;
        view.model.can_go_back = true;
        cx.notify();
    })?;
    settle(h, cx).await?;
    let before = calls.lock().unwrap().len();
    for id in ["tb-min", "tb-max", "tb-close", "tb-notifications"] {
        pointer(h, id, cx)?;
        settle(h, cx).await?;
    }
    anyhow::ensure!(
        calls.lock().unwrap().len() == before,
        "preview disabled caption dispatched an action"
    );
    records.push(capture(h, out, "preview-disabled-controls", cx)?);
    h.update(cx, |view, _, cx| {
        view.model.titlebar_preview = false;
        view.model.can_go_back = false;
        view.model.window.close_only = true;
        cx.notify();
    })?;
    settle(h, cx).await?;
    pointer(h, "tb-close", cx)?;
    settle(h, cx).await?;
    let after_close = calls.lock().unwrap().clone();
    anyhow::ensure!(
        after_close.last().map(String::as_str) == Some("WindowClose")
            && after_close.len() == before + 1,
        "close-only caption did not dispatch exactly once"
    );
    records.push(capture(h, out, "close-only-controls", cx)?);
    let actions = calls.lock().unwrap().clone();
    let transitions = if std::env::var_os("TWILIGHT_GPUI_TITLEBAR_MOTION").is_some() {
        h.update(cx, |view, w, cx| {
            view.model.window.close_only = false;
            ActiveThemeState::set_window_theme(
                w.window_handle().window_id(),
                view.theme.clone(),
                cx,
            );
            cx.notify();
        })?;
        settle(h, cx).await?;
        Some(motion::run(h, out, cx).await?)
    } else {
        None
    };
    let surfaces = if std::env::var_os("TWILIGHT_GPUI_TITLEBAR_SURFACES").is_some() {
        Some(surfaces::run(h, out, cx).await?)
    } else {
        None
    };
    cx.update_window(h.into(), |_, w, _| w.remove_window())?;
    let result = json!({"records":records,"actions":actions,"transitions":transitions,"surfaces":surfaces,"disabledNoDispatch":true,"actualComponent":true,"actualPointer":true,"osWindowExecution":false,"scope":"Window-control buttons execute the real ShellActions callback; OS min/max/close policy execution belongs to existing window-controller acceptance."});
    fs::write(
        out.join("window-connections.json"),
        serde_json::to_vec_pretty(&result)?,
    )?;
    Ok(result)
}
