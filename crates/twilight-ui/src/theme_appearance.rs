//! Effective appearance carried by a portable Workshop theme.
use crate::ActiveThemeState;
use twilight_theme::{
    AppBackgroundSettings, AppearanceDraft, AppearanceLayersSettings, CardAppearanceSettings,
    LiquidGlassSettings, StructuredPluginTheme, SurfaceMaterial,
};

impl ActiveThemeState {
    pub fn workshop_appearance(&self) -> Option<&AppearanceDraft> {
        match &self.workshop_runtime.as_ref()?.compiled.structured {
            StructuredPluginTheme::V3 { appearance, .. } => appearance.as_ref(),
            _ => None,
        }
    }

    pub fn effective_appearance_layers(&self) -> &AppearanceLayersSettings {
        if let Some(StructuredPluginTheme::V3 {
            appearance_layers: Some(layers),
            ..
        }) = self
            .workshop_runtime
            .as_ref()
            .map(|runtime| &runtime.compiled.structured)
        {
            return layers;
        }
        self.workshop_appearance()
            .and_then(|appearance| appearance.appearance_layers.as_ref())
            .unwrap_or(&self.appearance_layers)
    }

    pub fn effective_app_background(&self) -> &AppBackgroundSettings {
        self.workshop_appearance()
            .map_or(&self.app_background, |appearance| {
                &appearance.app_background
            })
    }

    pub fn effective_card_appearance(&self) -> &CardAppearanceSettings {
        self.workshop_appearance()
            .map_or(&self.card_appearance, |appearance| {
                &appearance.card_appearance
            })
    }

    pub fn effective_liquid_glass(&self) -> &LiquidGlassSettings {
        self.workshop_appearance()
            .map_or(&self.liquid_glass, |appearance| &appearance.liquid_glass)
    }

    pub fn effective_surface_material(&self) -> SurfaceMaterial {
        self.workshop_appearance()
            .map_or(self.surface_material, |appearance| {
                appearance.surface_material
            })
    }
}
