//! Host-only session export for the authenticated TLS remote bridge.
use super::*;
use crate::types::INTERNAL_NCM_PLUGIN_ID;

fn cookie_space(c: char) -> bool {
    c.is_whitespace() || c == '\u{feff}'
}

fn usable_cookie(cookie: &str) -> bool {
    cookie.encode_utf16().count() <= 16_000
        && !cookie
            .chars()
            .any(|c| matches!(c, '\u{0}'..='\u{1f}' | '\u{7f}'..='\u{9f}'))
        && cookie.split(';').enumerate().any(|(index, part)| {
            let part = if index == 0 {
                part
            } else {
                part.trim_start_matches(cookie_space)
            };
            part.strip_prefix("MUSIC_U=")
                .and_then(|value| value.chars().next())
                .is_some_and(|c| !cookie_space(c))
        })
}

impl PluginManager {
    /// Returns only the official enabled NCM account's cookie, through the protected
    /// settings owner. Callers must authorize the transport before invoking this.
    pub async fn read_ncm_session(&self) -> Result<Option<String>> {
        if self.inner.shutting_down.load(Ordering::Acquire) {
            return Ok(None);
        }
        let Some((provider, _)) = self.browse_identity("ncm").await? else {
            return Ok(None);
        };
        if provider.plugin_id != INTERNAL_NCM_PLUGIN_ID {
            return Ok(None);
        }
        let Some(generation) = self.account_generation(INTERNAL_NCM_PLUGIN_ID, "ncm").await else {
            return Ok(None);
        };
        let login = self
            .invoke_provider(INTERNAL_NCM_PLUGIN_ID, "ncm", "checkLogin", &[], None)
            .await?;
        if login["loggedIn"] != true
            || self.inner.shutting_down.load(Ordering::Acquire)
            || self.account_generation(INTERNAL_NCM_PLUGIN_ID, "ncm").await != Some(generation)
        {
            return Ok(None);
        }
        let Some((owner, context)) = self.browse_identity("ncm").await? else {
            return Ok(None);
        };
        if owner.plugin_id != INTERNAL_NCM_PLUGIN_ID {
            return Ok(None);
        }
        let settings = self.inner.settings_repo.clone();
        let value =
            tokio::task::spawn_blocking(move || settings.get(INTERNAL_NCM_PLUGIN_ID, "cookie"))
                .await
                .map_err(|_| PluginError::Other("读取电脑登录态失败".into()))??;
        if self.inner.shutting_down.load(Ordering::Acquire)
            || self
                .browse_identity("ncm")
                .await?
                .is_none_or(|(current, stamp)| {
                    current.plugin_id != INTERNAL_NCM_PLUGIN_ID || stamp != context
                })
        {
            return Ok(None);
        }
        Ok(value.and_then(|value| {
            value
                .as_str()
                .filter(|cookie| usable_cookie(cookie))
                .map(str::to_owned)
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::usable_cookie;

    #[test]
    fn exported_cookie_keeps_raw_values_and_rejects_invalid_headers() {
        for valid in [
            "MUSIC_U=synthetic+/=; __csrf=offline",
            "foo=1; MUSIC_U=synthetic",
            "foo=1;\u{2003}MUSIC_U=synthetic",
            "foo=1;\u{feff}MUSIC_U=synthetic",
        ] {
            assert!(usable_cookie(valid));
        }
        for invalid in [
            "",
            "MUSIC_U=",
            "MUSIC_U= ",
            "MUSIC_U=\u{feff}",
            "other=MUSIC_U=spoof",
            " MUSIC_U=spoof",
            "MUSIC_U=synthetic\r\nInjected: value",
            "MUSIC_U=synthetic\u{85}",
        ] {
            assert!(!usable_cookie(invalid));
        }
        assert!(!usable_cookie(&format!("MUSIC_U={}", "x".repeat(16_000))));
    }
}
