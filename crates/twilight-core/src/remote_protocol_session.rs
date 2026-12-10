//! Session export stays in the official provider owner; it never enters snapshots or SSE.
use super::*;

pub(super) const QUERIES: &[&str] = &["providers.session"];

pub(super) fn validate(payload: &Value) -> Result<()> {
    only(payload, &["providerId"])?;
    text(&payload["providerId"], 128)?;
    Ok(())
}

impl TwilightRuntime {
    pub(super) async fn remote_protocol_session(&self, env: &Envelope) -> Result<Value> {
        if env.payload["providerId"] != "ncm" {
            return Err(Failure("UNSUPPORTED_CAPABILITY"));
        }
        match self
            .plugin_manager
            .read_ncm_session()
            .await
            .map_err(|_| Failure("FAILED"))?
        {
            Some(cookie) => Ok(json!({"providerId":"ncm", "loggedIn":true, "cookie":cookie})),
            None => Ok(json!({"providerId":"ncm", "loggedIn":false})),
        }
    }
}

#[cfg(test)]
#[path = "remote_protocol_session_tests.rs"]
mod tests;
