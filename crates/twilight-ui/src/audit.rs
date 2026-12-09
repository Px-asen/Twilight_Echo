//! Read-only native layout observations for isolated application integration runs.
use gpui::{App, BorrowAppContext, Bounds, Global, Pixels};
use std::collections::BTreeMap;

#[derive(Default)]
pub struct NativeUiAudit {
    pub elements: BTreeMap<String, Vec<[f32; 4]>>,
    pub values: BTreeMap<String, String>,
    /// Native text-service entry points for isolated input probes; never retain editors.
    pub text_inputs: BTreeMap<String, gpui::WeakEntity<crate::settings_text_input::SettingsTextInput>>,
}
impl Global for NativeUiAudit {}

pub fn record(id: String, bounds: Vec<Bounds<Pixels>>, cx: &mut App) {
    if cx.try_global::<NativeUiAudit>().is_some() {
        cx.update_global::<NativeUiAudit, _>(|audit, _| {
            audit.elements.insert(
                id,
                bounds
                    .into_iter()
                    .map(|b| {
                        [
                            b.origin.x.as_f32(),
                            b.origin.y.as_f32(),
                            b.size.width.as_f32(),
                            b.size.height.as_f32(),
                        ]
                    })
                    .collect(),
            );
        });
    }
}
