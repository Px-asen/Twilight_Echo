use crate::dialogs::{DialogsAction, DialogsActions};
use gpui::{prelude::*, *};
use serde::{Deserialize, Serialize};
use twilight_ui::{ActiveLocaleState, ActiveThemeState, UiLocale, l};
#[path = "queue_workspace_surface.rs"]
mod surface;
pub(crate) use surface::render_with_motion;

// Keep the original entry point for consumers which do not own a window.
pub fn render(model: &QueueWorkspaceModel, actions: &DialogsActions, _: &mut App) -> AnyElement {
    #[derive(IntoElement)]
    struct Mounted(QueueWorkspaceModel, DialogsActions);
    impl RenderOnce for Mounted {
        fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
            render_with_motion(
                None,
                if cx.reduce_motion() { 120 } else { 280 },
                &self.0,
                &self.1,
                w,
                cx,
            )
        }
    }
    Mounted(model.clone(), actions.clone()).into_any_element()
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct QueueWorkspaceModel {
    pub queue_id: String,
    pub revision: u64,
    pub total: usize,
    pub can_undo: bool,
    pub undo_label: Option<String>,
    pub busy: bool,
    pub error: Option<String>,
    pub history_tab: bool,
    pub snapshot: Option<twilight_core::twilight_db::queue_workspace::Snapshot>,
    pub name: String,
    pub selected: Option<String>,
    pub deleting: bool,
    pub pending: bool,
    pub restoring: bool,
    pub message: String,
    pub operation_error: Option<String>,
    pub restore_result: Option<twilight_core::playback::WorkspaceRestoreResult>,
}

/// Shared by the save button, the editor's Enter action and the command handler.
pub fn can_save_new_session(queue_length: usize, busy: bool, name: &str) -> bool {
    queue_length > 0 && !busy && !name.trim().is_empty()
}

#[cfg(test)]
mod tests {
    use super::can_save_new_session;

    #[test]
    fn new_session_requires_a_queue_an_idle_operation_and_nonblank_name() {
        assert!(!can_save_new_session(12, false, ""));
        assert!(!can_save_new_session(12, false, " \t\u{3000}"));
        assert!(!can_save_new_session(0, false, "晨光清单"));
        assert!(!can_save_new_session(12, true, "晨光清单"));
        assert!(can_save_new_session(12, false, "晨光清单"));
        assert!(can_save_new_session(12, false, "  晨光清单  "));
    }
}

fn mode_label(mode: &str, locale: UiLocale) -> &str {
    match mode {
        "sequential" => l(locale, "顺序", "Sequential"),
        "listLoop" => l(locale, "列表循环", "List Loop"),
        "repeat" => l(locale, "单曲循环", "Repeat One"),
        "shuffle" => l(locale, "随机", "Shuffle"),
        "heart" => l(locale, "心动", "Heart"),
        other => other,
    }
}
