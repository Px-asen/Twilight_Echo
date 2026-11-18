//! Theme tokens, presets, and `.tep` theme archive contracts for Twilight Echo.

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeMode {
    Light,
    #[default]
    Dark,
    System,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ThemeTokenOverrides {
    pub mode: ThemeMode,
    pub tokens: IndexMap<String, String>,
}

impl ThemeTokenOverrides {
    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }
}
