use super::host_api::async_trait_shim::HostServices;
use crate::error::{PluginError, Result};
use crate::types::{TwilightPluginManifest, TwilightPluginType};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use serde_json::{Value, json};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const MAX_DECODER_READ_BYTES: usize = 8 * 1024 * 1024;

pub(crate) fn canonical_allowed(path: &Path, roots: &[PathBuf]) -> Result<PathBuf> {
    if !path.is_absolute() {
        return Err(PluginError::Security(
            "decoder file path must be absolute".into(),
        ));
    }
    if !roots
        .iter()
        .any(|root| root.is_absolute() && path.starts_with(root))
    {
        return Err(PluginError::Security("decoder path outside library".into()));
    }
    let canonical = path.canonicalize()?;
    if !canonical.is_file() {
        return Err(PluginError::InvalidInput(
            "decoder path is not a regular file".into(),
        ));
    }
    let allowed = roots
        .iter()
        .filter_map(|root| root.canonicalize().ok())
        .any(|root| canonical.starts_with(&root) && canonical != root);
    if !allowed {
        return Err(PluginError::Security(
            "decoder file is outside configured library folders".into(),
        ));
    }
    Ok(canonical)
}

fn call_filesystem(
    roots: &[PathBuf],
    op: &str,
    path: &str,
    offset: Option<u64>,
    length: Option<usize>,
) -> Result<Value> {
    let path = canonical_allowed(Path::new(path), roots)?;
    match op {
        "stat" => Ok(json!({ "size": std::fs::metadata(path)?.len() })),
        "readRange" => {
            let offset = offset.unwrap_or(0);
            let length = length.unwrap_or(0);
            if length > MAX_DECODER_READ_BYTES {
                return Err(PluginError::InvalidInput(format!(
                    "decoder read exceeds {} bytes",
                    MAX_DECODER_READ_BYTES
                )));
            }
            let mut file = File::open(path)?;
            let size = file.metadata()?.len();
            if offset > size || length as u64 > size.saturating_sub(offset) {
                return Err(PluginError::InvalidInput(
                    "decoder read range is outside the file".into(),
                ));
            }
            file.seek(SeekFrom::Start(offset))?;
            let mut bytes = vec![0; length];
            file.read_exact(&mut bytes)?;
            Ok(Value::String(BASE64.encode(bytes)))
        }
        _ => Err(PluginError::InvalidInput(format!(
            "unsupported decoder filesystem operation `{op}`"
        ))),
    }
}

pub async fn call_filesystem_async(
    services: Arc<dyn HostServices>,
    manifest: Arc<TwilightPluginManifest>,
    op: String,
    path: String,
    offset: Option<u64>,
    length: Option<usize>,
) -> Result<Value> {
    tokio::task::spawn_blocking(move || {
        let ext = Path::new(&path).extension().and_then(|v| v.to_str());
        let declared = manifest
            .contributes
            .as_ref()
            .and_then(|c| c["decoders"].as_array())
            .is_some_and(|items| {
                items.iter().any(|item| {
                    item["extensions"].as_array().is_some_and(|values| {
                        values.iter().any(|v| {
                            v.as_str()
                                .and_then(|s| s.strip_prefix('.'))
                                .zip(ext)
                                .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
                        })
                    })
                })
            });
        if !manifest.plugin_type.contains(&TwilightPluginType::Decoder) || !declared {
            return Err(PluginError::PermissionDenied(
                "undeclared decoder format".into(),
            ));
        }
        call_filesystem(
            &services.decoder_library_roots(),
            &op,
            &path,
            offset,
            length,
        )
    })
    .await
    .map_err(|e| PluginError::Runtime(e.to_string()))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoder_reads_only_inside_authorized_root() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("track.ncm");
        std::fs::write(&file, b"0123456789").unwrap();
        let roots = vec![temp.path().to_path_buf()];
        let value = call_filesystem(
            &roots,
            "readRange",
            &file.to_string_lossy(),
            Some(2),
            Some(4),
        )
        .unwrap();
        assert_eq!(value.as_str().unwrap(), BASE64.encode(b"2345"));

        let outside = tempfile::NamedTempFile::new().unwrap();
        let error = call_filesystem(
            &roots,
            "stat",
            &outside.path().to_string_lossy(),
            None,
            None,
        )
        .unwrap_err();
        assert!(matches!(error, PluginError::Security(_)));
    }

    #[test]
    fn decoder_rejects_out_of_bounds_and_oversized_reads() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("track.ncm");
        std::fs::write(&file, b"0123456789").unwrap();
        let roots = vec![temp.path().to_path_buf()];
        assert!(matches!(
            call_filesystem(
                &roots,
                "readRange",
                &file.to_string_lossy(),
                Some(9),
                Some(2)
            ),
            Err(PluginError::InvalidInput(_))
        ));
        assert!(matches!(
            call_filesystem(
                &roots,
                "readRange",
                &file.to_string_lossy(),
                Some(0),
                Some(MAX_DECODER_READ_BYTES + 1),
            ),
            Err(PluginError::InvalidInput(_))
        ));
    }
}
