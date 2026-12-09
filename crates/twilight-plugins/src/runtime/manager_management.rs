//! Managed edits compare public lifecycle state inside the same lane as desktop edits.
use super::*;

impl PluginManager {
    pub fn management_token(desc: Option<&TwilightPluginDescriptor>) -> String {
        desc.map(|d| {
            json!([
                d.manifest.id,
                d.manifest.version,
                d.enabled,
                d.requested_enabled.unwrap_or(d.enabled),
                d.status,
                d.updated_at
            ])
            .to_string()
        })
        .unwrap_or_else(|| "null".into())
    }

    /// `false` means the caller must refresh its lifecycle token. No mutation occurred.
    pub async fn edit_managed(
        &self,
        id: &str,
        token: &str,
        enabled: Option<bool>,
        remove_data: bool,
    ) -> Result<bool> {
        let _guard = self.inner.management.lock().await;
        let all = self.list_descriptors().await;
        let current = all.iter().find(|d| d.manifest.id == id);
        if Self::management_token(current) != token {
            return Ok(false);
        }
        if current.is_none() {
            return Err(PluginError::NotFound(id.into()));
        }
        if let Some(enabled) = enabled {
            self.set_plugin_enabled_unlocked(id, enabled).await?;
        } else {
            self.uninstall_plugin_unlocked(id, remove_data).await?;
        }
        Ok(true)
    }

    /// Checks both the reviewed package bytes and the installed state immediately before replacing it.
    pub async fn install_managed(
        &self,
        preview: &TwilightPluginInstallPreview,
        token: &str,
        enabled: bool,
    ) -> Result<Option<TwilightPluginManifest>> {
        let _guard = self.inner.management.lock().await;
        let all = self.list_descriptors().await;
        if Self::management_token(all.iter().find(|d| d.manifest.id == preview.plugin_id)) != token
        {
            return Ok(None);
        }
        if preview.source_kind != "tep" || preview.built_in_blocked {
            return Err(PluginError::InvalidInput("扩展包预览无效".into()));
        }
        let bytes = crate::package::read_tep_bytes(Path::new(&preview.source_location))?;
        if preview.sha256.as_deref() != Some(hex_sha256(&bytes).as_str()) {
            return Err(PluginError::Security(
                "扩展包在预览后发生变化，请重新预览".into(),
            ));
        }
        self.install_tep_bytes_unlocked(&bytes, TwilightPluginSource::Tep, enabled)
            .await
            .map(Some)
    }
}
