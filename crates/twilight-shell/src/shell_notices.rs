//! Global floating toast stack (`AppNoticeHost.vue` parity) and M3 `DebugSessionNotice` overlay slot.

#[path="notice_motion.rs"] mod motion;
use gpui::prelude::*;
use gpui::{AnyElement, App, SharedString, Window, div, px};
use std::sync::Arc;
use twilight_ui::overlays::{ToastBanner, ToastKind};

/// Single visible toast entry projected into [`ShellOverlayHost`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoticeHostItem {
    pub id: u64,
    pub kind: ToastKind,
    pub title: Option<SharedString>,
    pub message: SharedString,
    pub action_label: Option<SharedString>,
    pub action_pending: bool,
}

/// View model for [`ShellOverlayHost`] matching `AppNoticeHost.vue`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NoticeHostModel {
    pub visible: Vec<NoticeHostItem>,
    pub hidden: bool,
    pub has_player_bar: bool,
    pub hovered_id: Option<u64>,
    pub focused_id: Option<u64>,
}

/// Interactive callbacks for [`ShellOverlayHost`].
#[derive(Clone)]
pub struct NoticeHostCallbacks {
    pub on_dismiss: Arc<dyn Fn(u64, &mut Window, &mut App) + Send + Sync>,
    pub on_action: Arc<dyn Fn(u64, &mut Window, &mut App) + Send + Sync>,
    pub on_hover_change: Arc<dyn Fn(u64, bool, &mut App) + Send + Sync>,
}

impl Default for NoticeHostCallbacks {
    fn default() -> Self {
        Self {
            on_dismiss: Arc::new(|_, _, _| {}),
            on_action: Arc::new(|_, _, _| {}),
            on_hover_change: Arc::new(|_, _, _| {}),
        }
    }
}

/// Renders the bottom-right `DebugSessionNotice` container (`DebugSessionNotice.vue:57-66` parity).
pub fn render_debug_session_slot(slot: AnyElement, has_player_bar: bool) -> AnyElement {
    let bottom_px = if has_player_bar { 108.0 } else { 20.0 };
    div()
        .id("debug-session-notice-slot")
        .absolute()
        .right(px(20.0))
        .bottom(px(bottom_px))
        .max_w(px(440.0))
        .occlude()
        .child(slot)
        .into_any_element()
}

/// Top-level shell overlay host rendering the floating `AppNoticeHost` stack (top-right, max 4)
/// and optional bottom-right `DebugSessionNotice` extension slot for M3.
#[derive(IntoElement)]
pub struct ShellOverlayHost {
    tier:u32,
    on_focus_change:Option<Arc<dyn Fn(Option<u64>, &mut App) + Send + Sync>>,
    pub model: NoticeHostModel,
    pub callbacks: NoticeHostCallbacks,
    pub debug_session_slot: Option<AnyElement>,
}

impl ShellOverlayHost {
    pub fn new(model: NoticeHostModel, callbacks: NoticeHostCallbacks) -> Self {
        Self {
            model, tier:280, on_focus_change:None,
            callbacks,
            debug_session_slot: None,
        }
    }

    pub fn on_notice_focus(mut self, callback:impl Fn(Option<u64>,&mut App)+Send+Sync+'static)->Self{self.on_focus_change=Some(Arc::new(callback));self}
    pub fn motion_tier(mut self,tier:u32)->Self{self.tier=tier;self}
    pub fn debug_session_slot(mut self, slot: Option<AnyElement>) -> Self {
        self.debug_session_slot = slot;
        self
    }
}

/// Computes maximum height of `#app-notice-host` matching `AppNoticeHost.vue:344`.
pub fn notice_host_max_height_px(viewport_height: f32) -> f32 {
    (viewport_height - crate::metrics::TITLEBAR_HEIGHT_PX - 32.0).max(120.0)
}

impl RenderOnce for ShellOverlayHost {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let mut root = div().id("shell-overlay-host").absolute().inset_0();

        if let Some(slot) = self.debug_session_slot {
            root = root.child(render_debug_session_slot(slot, self.model.has_player_bar));
        }

        let state=window.use_keyed_state("notice-motion-state",cx,|_,_|motion::Shared::default()).read(cx).clone();
        let timing=motion::Timing::read(self.tier,window,cx);
        let changed=state.borrow_mut().sync(&self.model.visible,self.model.hidden,timing,window);
        let mut focused=None;
        if !self.model.hidden && (!self.model.visible.is_empty() || state.borrow().has_exits()) {
            let viewport = window.viewport_size();
            let vw = f32::from(viewport.width);
            let vh = f32::from(viewport.height);
            let stack_w = (vw - 24.0).clamp(200.0, 400.0);
            let max_h = notice_host_max_height_px(vh);
            let mut stack = div()
                .id("app-notice-host")
                .absolute()
                .top(px(52.0))
                .right(px(12.0))
                .w(px(stack_w))
                .max_w(px(400.0))
                .max_h(px(max_h))
                .when_some(state.borrow().height(), |d,h|d.min_h(h.min(px(max_h))))
                .overflow_x_hidden()
                .overflow_y_scroll()
                .p(px(4.0))
                .flex()
                .flex_col()
                .gap(px(10.0));

            // A departing row precedes the later survivors that slide over it.
            stack=stack.child(motion::Stack::surface(state.clone()));
            for item in self.model.visible {
                let id = item.id;
                let scope=window.use_keyed_state(("notice-focus",id),cx,|_,cx|cx.focus_handle().tab_stop(false)).read(cx).clone();
                if !scope.is_focused(window) && scope.contains_focused(window,cx){focused=Some(id);}
                let on_dismiss = self.callbacks.on_dismiss.clone();
                let on_action = self.callbacks.on_action.clone();
                let on_hover = self.callbacks.on_hover_change.clone();

                let mut banner = ToastBanner::new(("app-notice-toast", id), item.message)
                    .kind(item.kind)
                    .max_width(px(stack_w))
                    .action_disabled(item.action_pending)
                    .on_dismiss(move |win, cx| (on_dismiss)(id, win, cx));

                if let Some(title) = item.title {
                    banner = banner.title(title);
                }
                if let Some(label) = item.action_label {
                    banner = banner.action(label, move |win, cx| (on_action)(id, win, cx));
                }

                let child = div()
                        .id(("app-notice-wrap", id)).track_focus(&scope).tab_stop(false)
                        .w_full()
                        .occlude()
                        .on_hover(move |hovered, _win, cx| (on_hover)(id, *hovered, cx))
                        .child(banner).into_any_element();
                stack=stack.child(motion::MovingRow{child,id,stack:state.clone(),reflow:changed,timing});
            }

            root = root.child(stack);
        }

        let mut s=state.borrow_mut();
        if focused!=s.focused {
            s.focused=focused;
            if let Some(cb)=&self.on_focus_change{cb(focused,cx);}
        }
        root
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_overlay_host_model_defaults_and_items() {
        let model = NoticeHostModel {
            visible: vec![NoticeHostItem {
                id: 1,
                kind: ToastKind::Success,
                title: None,
                message: "已导出诊断包".into(),
                action_label: Some("打开文件夹".into()),
                action_pending: false,
            }],
            hidden: false,
            has_player_bar: true,
            hovered_id: None,
            focused_id: None,
        };
        let host = ShellOverlayHost::new(model.clone(), NoticeHostCallbacks::default());
        assert_eq!(host.model.visible.len(), 1);
        assert!(host.model.has_player_bar);
        assert!(!host.model.hidden);
        assert!((notice_host_max_height_px(800.0) - 728.0).abs() < 0.01);
        assert!((notice_host_max_height_px(100.0) - 120.0).abs() < 0.01);
    }
}
