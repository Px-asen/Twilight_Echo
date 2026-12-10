//! Consent shown by the original MusicMetadataSetupHost after the first
//! published recording. No network choice is implicit in opening this dialog.
use super::*;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Model {
    pub visible: bool,
    pub saving: bool,
    pub error: String,
}

pub(super) fn render(
    host: &DialogsHostView,
    w: &mut Window,
    cx: &mut Context<DialogsHostView>,
) -> AnyElement {
    crate::dialogs::metadata_setup::render_card(host, w, cx, false)
}
