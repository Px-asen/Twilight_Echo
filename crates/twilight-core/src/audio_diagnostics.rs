//! One redacted snapshot supplies both human and machine-readable exports.
use crate::{AppCore, CoreResult};
use serde_json::{Value, json};
use std::io::Write;
use std::{
    path::{Path, PathBuf},
    sync::LazyLock,
};

/// Keep pre-restart faults after the native ring is destroyed. Bounded like the source recorder.
pub(crate) fn record_recovery(path: &Path, event: &str, details: Value) {
    let work = || -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if std::fs::metadata(path).is_ok_and(|m| m.len() > 4 * 1024 * 1024) {
            let previous = path.with_extension("previous.jsonl");
            if previous.exists() {
                std::fs::remove_file(&previous)?;
            }
            std::fs::rename(path, previous)?;
        }
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(path)?;
        writeln!(
            file,
            "{}",
            redact(
                json!({"timestamp":now(),"level":if details["phase"]=="failed" {"error"}else{"info"},"event":event,"details":details}),
                ""
            )
        )
    };
    if let Err(e) = work() {
        tracing::warn!(error=%e,"could not retain audio recovery diagnostics");
    }
}
fn read_events(path: &Path) -> Vec<Value> {
    let mut events = Vec::new();
    for path in [path.with_extension("previous.jsonl"), path.to_owned()] {
        if let Ok(text) = std::fs::read_to_string(path) {
            events.extend(
                text.lines()
                    .filter_map(|line| serde_json::from_str::<Value>(line).ok()),
            );
        }
    }
    if events.len() > 4000 {
        events.drain(..events.len() - 4000);
    }
    events
}

fn source_summary(s: &str) -> (&'static str, String, String) {
    use sha2::{Digest, Sha256};
    let local = s.starts_with(['/', '\\'])
        || s.as_bytes().get(1) == Some(&b':')
            && s.as_bytes()
                .get(2)
                .is_some_and(|c| matches!(c, b'/' | b'\\'));
    let url = (!local).then(|| url::Url::parse(s).ok()).flatten();
    let (kind, path, identity) = if let Some(url) = url {
        let kind = if matches!(url.scheme(), "http" | "https") {
            "remote-url"
        } else {
            "custom-url"
        };
        let host = &url[url::Position::BeforeHost..url::Position::AfterPort];
        (
            kind,
            url.path().to_owned(),
            format!("{}://{}{}", url.scheme(), host, url.path()),
        )
    } else {
        (
            if local { "local-file" } else { "unknown" },
            s.split(['?', '#']).next().unwrap_or("").into(),
            s.to_owned(),
        )
    };
    let extension = Path::new(&path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{}", e.to_lowercase()))
        .unwrap_or_default()
        .chars()
        .take(16)
        .collect();
    let fingerprint = format!("{:x}", Sha256::digest(identity.as_bytes()));
    (kind, extension, fingerprint[..16].into())
}
fn sensitive_text_with_options(text: &str, preserve_local_paths: bool) -> String {
    static AUTH: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)\b(?:Bearer|Basic)\s+[A-Za-z0-9+/=._-]+").unwrap()
    });
    static COOKIE: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r#"(?i)(\bcookie\b["']?\s*[:=]\s*)[^\r\n]+"#).unwrap());
    static SECRET: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r#"(?i)((?:password|passwd|secret|authorization|(?:access|refresh|auth)?[_-]?token|api[_-]?key|signature)["']?\s*[=:]\s*)(?:"[^"]*"|'[^']*'|[^\s,;&]+)"#).unwrap()
    });
    static DATA: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)data:[\w.+/-]+(?:;[\w=.+-]+)*;base64,[a-z0-9+/=\r\n]+").unwrap()
    });
    static POSIX: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r#"(^|[\s("'])/(?:[^\s"'<>)]*/)*[^\s"'<>),]+"#).unwrap()
    });
    static EMAIL: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)\b[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}\b").unwrap()
    });
    static REMOTE_URLS: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r#"(?i)\b(?:https?|ftp|sftp|smb|nfs|wss?)://[^\s"'<>]+"#).unwrap()
    });
    static LOCAL_WIN_PATHS: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r#"(?i)(?:[a-z]:[\\/][^\r\n"'<>)]*|\\\\[^\r\n"'<>)]*)"#).unwrap()
    });
    let text = text.chars().take(8192).collect::<String>();
    let text = AUTH.replace_all(&text, "[authentication redacted]");
    let text = COOKIE.replace_all(&text, "${1}[redacted]");
    let text = SECRET.replace_all(&text, "${1}[redacted]");
    let text = DATA.replace_all(&text, "<binary-data>");
    let text = REMOTE_URLS
        .replace_all(&text, |c: &regex::Captures<'_>| {
            let (kind, ext, id) = source_summary(c[0].trim());
            format!(
                "<{kind}:{}:{id}>",
                if ext.is_empty() { "unknown" } else { &ext }
            )
        })
        .into_owned();
    let text = if preserve_local_paths {
        text
    } else {
        let text = LOCAL_WIN_PATHS
            .replace_all(&text, |c: &regex::Captures<'_>| {
                let (kind, ext, id) = source_summary(c[0].trim());
                format!(
                    "<{kind}:{}:{id}>",
                    if ext.is_empty() { "unknown" } else { &ext }
                )
            })
            .into_owned();
        POSIX
            .replace_all(&text, |c: &regex::Captures<'_>| {
                format!("{}<path:{}>", &c[1], source_summary(&c[0][c[1].len()..]).2)
            })
            .into_owned()
    };
    EMAIL
        .replace_all(&text, |c: &regex::Captures<'_>| {
            format!("<email:{}>", source_summary(&c[0]).2)
        })
        .into_owned()
}
pub fn redact(value: Value, key: &str) -> Value {
    redact_with_options(value, key, false)
}
pub fn redact_with_options(value: Value, key: &str, preserve_local_paths: bool) -> Value {
    redact_inner(value, key, 0, preserve_local_paths)
}
fn is_local_path_string(s: &str) -> bool {
    let bytes = s.as_bytes();
    s.starts_with(['/', '\\'])
        || (bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && matches!(bytes[2], b'/' | b'\\'))
}
fn is_hex_address(s: &str) -> bool {
    s.strip_prefix("0x")
        .or_else(|| s.strip_prefix("0X"))
        .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_hexdigit()))
}
fn redact_inner(value: Value, key: &str, depth: usize, preserve_local_paths: bool) -> Value {
    static SECRET_KEY: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)password|passwd|secret|cookie|authorization|credential|api[_-]?key|(?:access|refresh|auth|bearer)[_-]?token|^token$|signature|private[_-]?key").unwrap()
    });
    if SECRET_KEY.is_match(key) {
        return json!("<redacted>");
    }
    if depth >= 16 {
        return json!("[depth limit]");
    }
    match value {
        Value::String(s) => {
            let k = key.to_ascii_lowercase();
            let preserve_this_address = preserve_local_paths
                && (is_local_path_string(&s)
                    || (matches!(k.as_str(), "baseaddress" | "exceptionaddress")
                        && is_hex_address(&s)));
            if [
                "source",
                "filepath",
                "modulepath",
                "searchpath",
                "convolverirpath",
                "url",
                "urls",
                "uri",
                "uris",
                "link",
                "path",
                "paths",
                "host",
                "hostname",
                "address",
                "endpoint",
                "server",
            ]
            .iter()
            .any(|p| k.ends_with(p))
                && !preserve_this_address
            {
                if k == "source" && s == "engine" {
                    return Value::String(s);
                }
                let summary = source_summary(&s);
                json!({"kind":summary.0,"extension":summary.1,"fingerprint":summary.2})
            } else {
                if s.len() <= 8192
                    && matches!(s.trim_start().chars().next(), Some('{' | '['))
                    && let Ok(v) = serde_json::from_str::<Value>(&s)
                {
                    return json!(redact_inner(v, "", depth + 1, preserve_local_paths).to_string());
                }
                json!(sensitive_text_with_options(&s, preserve_local_paths))
            }
        }
        Value::Array(v) => Value::Array(
            v.into_iter()
                .take(16384)
                .map(|v| redact_inner(v, key, depth + 1, preserve_local_paths))
                .collect(),
        ),
        Value::Object(v) => Value::Object(
            v.into_iter()
                .take(64)
                .map(|(k, v)| {
                    let v = redact_inner(v, &k, depth + 1, preserve_local_paths);
                    let safe = if k.len() <= 128
                        && k.chars()
                            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
                    {
                        k
                    } else {
                        format!("field-{}", source_summary(&k).2)
                    };
                    (safe, v)
                })
                .collect(),
        ),
        v => v,
    }
}
fn snapshot(app: &AppCore) -> CoreResult<Value> {
    let s = app.settings().snapshot();
    let p = app.playback();
    let n = p.native();
    let mut errors = Vec::new();
    let playback = n.and_then(|n| match n.engine.playback_info() {
        Ok(v) => Some(v),
        Err(e) => {
            errors.push(e.to_string());
            None
        }
    });
    let graph = n.and_then(|n| match n.engine.dsp_graph_status() {
        Ok(v) => Some(v),
        Err(e) => {
            errors.push(e.to_string());
            None
        }
    });
    let rack = n.map(|n| n.dsp.rack_state());
    let mut events = read_events(&app.paths().data_dir.join("audio-recovery.jsonl"));
    if let Some(n) = n {
        match n.engine.diagnostic_log(0, 4000) {
            Ok(log) => {
                for event in log.entries {
                    let mut details = event.details.as_object().cloned().unwrap_or_default();
                    details.insert("message".into(), json!(event.message));
                    details.insert("source".into(), json!("engine"));
                    events.push(json!({"sequence":event.sequence,"timestamp":event.timestamp,"level":event.level,"event":event.category,"details":details}));
                }
            }
            Err(e) => errors.push(e.to_string()),
        }
    }
    let state = p.audio_recovery_state();
    events.push(json!({"timestamp":now(),"level":if state.error.is_some(){"error"}else{"info"},"event":"audio.recovery","details":state}));
    if events.len() > 4000 {
        events.drain(..events.len() - 4000);
    }
    let mut playback = serde_json::to_value(playback)?;
    if let Some(o) = playback
        .get_mut("outputInfo")
        .and_then(Value::as_object_mut)
    {
        o.remove("nativeDsp");
    }
    let report = redact(
        json!({"schemaVersion":1,"generatedAt":now(),"sessionId":format!("gpui-{}",std::process::id()),"locale":app.resolved_locale().tag(),
        "privacy":{"audioPayloadCaptured":false,"fullLocalPathsCaptured":false,"urlQueryCaptured":false,"note":"Paths and URLs are reduced to source type and extension; secrets are removed."},
        "environment":{"appName":"Twilight Echo GPUI","appVersion":env!("CARGO_PKG_VERSION"),"platform":std::env::consts::OS,"architecture":std::env::consts::ARCH,"locale":app.resolved_locale().tag(),"nativeEngine":tae::engine_version()},
        "snapshot":{"playback":playback,"outputState":n.and_then(|n|n.engine.enumerate_devices().ok()),"outputConfig":s.audio_output_config,"effectiveOutputConfig":n.map(|n|n.router.committed_config()),"configuredProcessing":s.audio_processing,"effectiveProcessing":rack.as_ref().map(|r|tae::dsp::effective_processing_for_payload(&r.processing)),"engineProcessing":n.and_then(|n|n.engine.dsp_config().ok()),"dspSceneState":rack.as_ref().map(|r|json!({"sceneId":r.scene_id,"processing":r.processing,"graph":r.graph})),"dspGraphStatus":graph,"recovery":state,"collectionErrors":errors},"events":events}),
        "",
    );
    Ok(report)
}
fn now() -> String {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .to_string()
}
/// The machine-readable report, including the reasons displayed in the Markdown export.
pub fn collect(app: &AppCore) -> CoreResult<Value> {
    Ok(twilight_plugins::audio_diagnostic_report::render(&snapshot(app)?)?.report)
}

/// Render an already captured report, without reading a second engine snapshot.
pub fn markdown(app: &AppCore, report: &Value) -> String {
    let mut localized = report.clone();
    localized["locale"] = json!(app.resolved_locale().tag());
    twilight_plugins::audio_diagnostic_report::render(&localized)
        .map(|rendered| rendered.markdown)
        .unwrap_or_else(|e| format!("{}: {e}", app.t("diagnostics.export.failed")))
}
fn export_paths(chosen: &Path) -> (PathBuf, PathBuf) {
    let ext = chosen.extension().and_then(|s| s.to_str()).unwrap_or("");
    if ext.eq_ignore_ascii_case("json") {
        return (chosen.with_extension("md"), chosen.to_owned());
    }
    if ext.eq_ignore_ascii_case("md") {
        return (chosen.to_owned(), chosen.with_extension("json"));
    }
    let mut json_path = chosen.as_os_str().to_owned();
    json_path.push(".json");
    (chosen.to_owned(), json_path.into())
}
pub fn export(app: &AppCore, chosen: &Path) -> CoreResult<PathBuf> {
    let rendered = twilight_plugins::audio_diagnostic_report::render(&snapshot(app)?)?;
    let (markdown_path, json_path) = export_paths(chosen);
    std::fs::write(&markdown_path, rendered.markdown)?;
    std::fs::write(
        &json_path,
        format!("{}\n", serde_json::to_string_pretty(&rendered.report)?),
    )?;
    Ok(markdown_path)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preserves_the_chosen_path_and_the_electron_companion_naming() {
        for (input, markdown, json) in [
            ("report", "report", "report.json"),
            ("report.log", "report.log", "report.log.json"),
            ("report.MD", "report.MD", "report.json"),
            ("report.JSON", "report.md", "report.JSON"),
        ] {
            assert_eq!(
                export_paths(Path::new(input)),
                (PathBuf::from(markdown), PathBuf::from(json))
            );
        }
    }

    #[test]
    fn redact_with_options_preserves_local_paths_while_stripping_secrets_and_remote_urls() {
        let input = json!({
            "filePath": "D:\\Music\\Lossless\\Track.flac",
            "baseAddress": "0x7ff612340000",
            "endpoint": "https://user:pass@private.example/api?token=secret123",
            "apiKey": "my-secret-key",
            "message": "Loading C:\\Users\\Alice\\audio.dll with Bearer abcdef123 and alice@example.com"
        });
        let redacted_normal = redact(input.clone(), "");
        assert_ne!(redacted_normal["filePath"], "D:\\Music\\Lossless\\Track.flac");
        assert_eq!(redacted_normal["apiKey"], "<redacted>");

        let redacted_debug = redact_with_options(input, "", true);
        assert_eq!(redacted_debug["filePath"], "D:\\Music\\Lossless\\Track.flac");
        assert_eq!(redacted_debug["baseAddress"], "0x7ff612340000");
        assert_eq!(redacted_debug["apiKey"], "<redacted>");
        let msg = redacted_debug["message"].as_str().unwrap();
        assert!(msg.contains("C:\\Users\\Alice\\audio.dll"), "msg={msg}");
        assert!(!msg.contains("abcdef123"), "msg={msg}");
        assert!(!msg.contains("alice@example.com"), "msg={msg}");
        assert_ne!(
            redacted_debug["endpoint"].as_str().unwrap_or(""),
            "https://user:pass@private.example/api?token=secret123"
        );
    }
}
