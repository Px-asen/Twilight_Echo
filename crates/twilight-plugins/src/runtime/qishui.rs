//! Qishui Music & QQ Music third-party authentication bridge (`qishuiAuthBridge`).

use crate::error::{PluginError, Result};
use crate::types::{QISHUI_PLUGIN_ID, QQMUSIC_PLUGIN_ID};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;
use tokio::sync::RwLock;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalProviderAuthSession {
    pub plugin_id: String,
    pub logged_in: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cookie: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, Value>,
}

/// Manages Qishui Music & QQ Music native authentication window / cookie bridging
/// for marketplace provider plugins inside the Rust host without WebView2.
#[derive(Clone, Default)]
pub struct QishuiAuthBridge {
    sessions: Arc<RwLock<BTreeMap<String, ExternalProviderAuthSession>>>,
}

impl QishuiAuthBridge {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_supported_provider(plugin_id: &str) -> bool {
        matches!(plugin_id, QISHUI_PLUGIN_ID | QQMUSIC_PLUGIN_ID)
    }

    /// Validates whether a captured cookie string carries valid session credentials.
    pub fn validate_cookie(plugin_id: &str, cookie: &str) -> Result<()> {
        let trimmed = cookie.trim();
        if trimmed.is_empty() {
            return Err(PluginError::InvalidInput(
                "cookie string must not be empty".into(),
            ));
        }
        match plugin_id {
            QISHUI_PLUGIN_ID => {
                let has_token = trimmed.contains("sessionid")
                    || trimmed.contains("sid_tt")
                    || trimmed.contains("passport_csrf_token");
                if !has_token {
                    return Err(PluginError::InvalidInput(
                        "Qishui cookie missing sessionid/sid_tt/passport_csrf_token".into(),
                    ));
                }
            }
            QQMUSIC_PLUGIN_ID => {
                let has_token = trimmed.contains("qqmusic_key")
                    || trimmed.contains("qm_keyst")
                    || trimmed.contains("uin=");
                if !has_token {
                    return Err(PluginError::InvalidInput(
                        "QQMusic cookie missing qqmusic_key/qm_keyst/uin".into(),
                    ));
                }
            }
            other => {
                return Err(PluginError::InvalidInput(format!(
                    "unsupported external auth bridge plugin `{other}`"
                )));
            }
        }
        Ok(())
    }

    pub async fn complete_cookie_login(
        &self,
        plugin_id: &str,
        cookie: &str,
        account_name: Option<String>,
    ) -> Result<ExternalProviderAuthSession> {
        Self::validate_cookie(plugin_id, cookie)?;
        let session = ExternalProviderAuthSession {
            plugin_id: plugin_id.to_string(),
            logged_in: true,
            account_name,
            cookie: Some(cookie.trim().to_string()),
            extra: BTreeMap::new(),
        };
        self.sessions
            .write()
            .await
            .insert(plugin_id.to_string(), session.clone());
        Ok(session)
    }

    pub async fn get_status(&self, plugin_id: &str) -> Value {
        let map = self.sessions.read().await;
        if let Some(s) = map.get(plugin_id) {
            json!({
                "loggedIn": s.logged_in,
                "accountName": s.account_name,
                "cookie": s.cookie,
            })
        } else {
            json!({
                "loggedIn": false,
            })
        }
    }

    pub async fn logout(&self, plugin_id: &str) {
        self.sessions.write().await.remove(plugin_id);
    }
}
