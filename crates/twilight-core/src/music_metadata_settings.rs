//! Persisted music-identification preferences from the original Core contract.

use crate::{CoreError, CoreResult};
use serde::{Deserialize, Serialize};

fn default_sources() -> Vec<String> {
    [
        "musicbrainz",
        "vocadb",
        "theaudiodb",
        "discogs",
        "platform.ncm",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MusicIdentificationSettings {
    #[serde(default)]
    pub new_imports: bool,
    #[serde(default)]
    pub history: bool,
    #[serde(default = "default_sources")]
    pub sources: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ncm_local_fallback: Option<bool>,
    /// Audio fingerprints of local files without ISRCs go to AcoustID; on unless turned off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acoustid: Option<bool>,
    /// Pictures from fanart.tv for artists with none from other sources; on unless turned off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fanart: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup: Option<String>,
}

/// The user's own AcoustID key, which AcoustID asks of every lookup from 2027 on. The user gets
/// it by approving a link on acoustid.org; it is stored apart from the settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AcoustidAccount {
    /// Empty while nothing is linked; else `pending` until the user acts on the link, then
    /// `approved`, or `declined`, `expired`, `revoked` or `unknown`.
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub link_url: String,
    #[serde(default)]
    pub link_code: String,
    /// When an unapproved link stops working (epoch ms).
    #[serde(default)]
    pub link_expires: i64,
}
impl AcoustidAccount {
    pub fn linked(&self) -> bool {
        self.state == "approved" && !self.key.is_empty()
    }
    pub fn pending(&self) -> bool {
        self.state == "pending" && !self.key.is_empty()
    }
}

impl Default for MusicIdentificationSettings {
    fn default() -> Self {
        Self {
            new_imports: false,
            history: false,
            sources: default_sources(),
            language: None,
            ncm_local_fallback: Some(true),
            acoustid: None,
            fanart: None,
            setup: Some("pending".into()),
        }
    }
}

impl MusicIdentificationSettings {
    pub fn normalize(&mut self) {
        let mut seen = std::collections::HashSet::new();
        self.sources
            .retain(|id| valid_provider(id) && seen.insert(id.clone()));
        self.sources.truncate(16);
        if !matches!(
            self.language.as_deref(),
            None | Some("zh-Hans" | "zh-Hant" | "en")
        ) {
            self.language = None;
        }
        if !matches!(
            self.setup.as_deref(),
            None | Some("pending" | "accepted" | "declined")
        ) {
            self.setup = None;
        }
    }

    pub fn enable_all(&mut self) {
        self.new_imports = true;
        self.history = true;
        self.ncm_local_fallback = Some(true);
        self.setup = Some("accepted".into());
        self.sources = default_sources();
    }

    pub fn set_scope(&mut self, history: bool, enabled: bool) {
        if history {
            self.history = enabled;
        } else {
            self.new_imports = enabled;
        }
        if enabled {
            self.setup = Some("accepted".into());
        }
    }

    pub fn set_ncm_fallback(&mut self, enabled: bool) -> CoreResult<()> {
        self.set_ncm_fallback_for(enabled, crate::i18n::AppLocale::ZhCn)
    }

    pub fn set_ncm_fallback_for(
        &mut self,
        enabled: bool,
        locale: crate::i18n::AppLocale,
    ) -> CoreResult<()> {
        if enabled && !self.sources.iter().any(|id| id == "platform.ncm") {
            if self.sources.len() >= 16 {
                return Err(CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "最多选择 16 个资料源，请先取消一个",
                    "Select at most 16 metadata sources; uncheck one first",
                )));
            }
            self.sources.push("platform.ncm".into());
        }
        self.ncm_local_fallback = Some(enabled);
        Ok(())
    }
}

fn valid_provider(id: &str) -> bool {
    matches!(id, "musicbrainz" | "vocadb" | "theaudiodb" | "discogs")
        || id.strip_prefix("platform.").is_some_and(|tail| {
            !tail.is_empty()
                && tail.len() <= 119
                && tail.as_bytes()[0].is_ascii_alphanumeric()
                && tail
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"._-".contains(&c))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preserves_explicit_opt_out_and_absent_legacy_setup() {
        let mut saved: MusicIdentificationSettings = serde_json::from_str(
            r#"{"newImports":false,"history":true,"sources":[],"ncmLocalFallback":false}"#,
        )
        .unwrap();
        saved.normalize();
        assert!(saved.sources.is_empty());
        assert_eq!(saved.setup, None);
        assert_eq!(saved.ncm_local_fallback, Some(false));
        assert!(!saved.new_imports);
        assert!(saved.history);
        saved.enable_all();
        assert_eq!(saved.sources.len(), 5);
        assert_eq!(saved.setup.as_deref(), Some("accepted"));
    }
    #[test]
    fn ncm_limit_failure_does_not_change_the_preference() {
        let mut saved = MusicIdentificationSettings {
            sources: (0..16).map(|i| format!("platform.p{i}")).collect(),
            ncm_local_fallback: Some(false),
            ..Default::default()
        };
        assert!(saved.set_ncm_fallback(true).is_err());
        assert_eq!(saved.ncm_local_fallback, Some(false));
    }
}
