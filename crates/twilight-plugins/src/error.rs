//! Shared error types and credential redaction helpers for the plugin host.

use thiserror::Error;

/// Unified error type returned by plugin lifecycle, security, NCM gateway, and JS runtime APIs.
#[derive(Debug, Error)]
pub enum PluginError {
    #[error("{0}")]
    InvalidInput(String),

    #[error("permission denied: plugin does not declare `{0}`")]
    PermissionDenied(String),

    #[error("security policy violation: {0}")]
    Security(String),

    #[error("plugin not found: {0}")]
    NotFound(String),

    #[error("plugin circuit open: {0}")]
    CircuitOpen(String),

    #[error("request aborted: {0}")]
    Aborted(String),

    #[error("request timed out: {0}")]
    Timeout(String),

    #[error("HTTP / network error: {0}")]
    Network(String),

    #[error("JS runtime error: {0}")]
    Runtime(String),

    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("ZIP archive error: {0}")]
    Zip(#[from] zip::result::ZipError),

    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, PluginError>;

const SENSITIVE_KEYS: &[&str] = &[
    "cookie",
    "authorization",
    "x-nos-token",
    "music_u",
    "password",
    "passphrase",
    "secret",
    "token",
    "apikey",
    "api_key",
];

/// Masks URL credentials, cookies, bearer tokens, and `key=val` assignments before logging or error projection.
pub fn redact_sensitive_text(input: &str) -> String {
    let mut work = redact_url_userinfo(input);
    work = redact_bearer_tokens(&work);
    redact_sensitive_assignments(&work)
}

fn redact_url_userinfo(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(scheme_end) = rest.find("://") {
        let after_scheme = &rest[scheme_end + 3..];
        let auth_end = after_scheme
            .find(['/', ' ', '\t', '\r', '\n', '?', '#'])
            .unwrap_or(after_scheme.len());
        let authority = &after_scheme[..auth_end];
        if let Some(at_pos) = authority.find('@') {
            out.push_str(&rest[..scheme_end + 3]);
            if authority[..at_pos].contains(':') {
                out.push_str("[REDACTED]@");
            } else {
                out.push_str(&authority[..at_pos + 1]);
            }
            rest = &after_scheme[at_pos + 1..];
        } else {
            out.push_str(&rest[..scheme_end + 3]);
            rest = after_scheme;
        }
    }
    out.push_str(rest);
    out
}

fn redact_bearer_tokens(input: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let mut out = String::with_capacity(input.len());
    let mut idx = 0;
    while let Some(rel) = lower[idx..].find("bearer ") {
        let pos = idx + rel;
        let boundary_ok = pos == 0 || !input.as_bytes()[pos - 1].is_ascii_alphanumeric();
        out.push_str(&input[idx..pos]);
        if !boundary_ok {
            out.push_str(&input[pos..pos + 7]);
            idx = pos + 7;
            continue;
        }
        out.push_str("Bearer [REDACTED]");
        let mut end = pos + 7;
        while end < input.len() && input.as_bytes()[end] == b' ' {
            end += 1;
        }
        while end < input.len() {
            let b = input.as_bytes()[end];
            if b.is_ascii_alphanumeric()
                || matches!(b, b'.' | b'_' | b'~' | b'+' | b'/' | b'=' | b'-')
            {
                end += 1;
            } else {
                break;
            }
        }
        idx = end;
    }
    out.push_str(&input[idx..]);
    out
}

fn redact_sensitive_assignments(input: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let mut out = String::with_capacity(input.len());
    let mut idx = 0;

    while idx < input.len() {
        let mut next_hit: Option<(usize, &str)> = None;
        for &k in SENSITIVE_KEYS {
            if let Some(rel) = lower[idx..].find(k) {
                let abs = idx + rel;
                let boundary_ok = abs == 0
                    || !(input.as_bytes()[abs - 1].is_ascii_alphanumeric()
                        || input.as_bytes()[abs - 1] == b'_');
                if boundary_ok && next_hit.is_none_or(|(best, _)| abs < best) {
                    next_hit = Some((abs, k));
                }
            }
        }
        let Some((hit, kw)) = next_hit else {
            out.push_str(&input[idx..]);
            break;
        };
        out.push_str(&input[idx..hit]);
        let after_kw = hit + kw.len();
        let mut sep = after_kw;
        while sep < input.len() && input.as_bytes()[sep].is_ascii_whitespace() {
            sep += 1;
        }
        if sep < input.len() && matches!(input.as_bytes()[sep], b'=' | b':') {
            out.push_str(&input[hit..after_kw]);
            out.push(input.as_bytes()[sep] as char);
            let mut val_start = sep + 1;
            while val_start < input.len() && input.as_bytes()[val_start] == b' ' {
                out.push(' ');
                val_start += 1;
            }
            out.push_str("[REDACTED]");
            let mut val_end = val_start;
            while val_end < input.len()
                && !matches!(
                    input.as_bytes()[val_end],
                    b' ' | b'\t' | b'\r' | b'\n' | b';' | b',' | b'&'
                )
            {
                val_end += 1;
            }
            idx = val_end;
        } else {
            out.push_str(&input[hit..after_kw]);
            idx = after_kw;
        }
    }
    out
}
