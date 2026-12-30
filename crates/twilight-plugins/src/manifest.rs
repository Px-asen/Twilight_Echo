//! Strict `plugin.json` validation and cross-platform POSIX path canonicalization.

use crate::error::{PluginError, Result};
use crate::experience::normalize_experiences;
use crate::types::{
    PluginEnginesConstraint, TWILIGHT_PLUGIN_API_VERSION, TwilightAndroidPluginRuntime,
    TwilightPluginManifest, TwilightPluginPermission, TwilightPluginType,
};
use crate::version::{is_supported_semver_range, is_valid_semver};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

fn is_valid_plugin_id(id: &str) -> bool {
    let parts: Vec<&str> = id.split(['.', '-']).collect();
    parts.len() >= 2
        && parts.iter().all(|seg| {
            !seg.is_empty()
                && seg
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
}

fn has_win_drive_prefix(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':'
}

/// Normalizes a manifest-relative path (`main`, `icon`, `binary.*`) to canonical POSIX `/` form,
/// rejecting traversal, leading slashes, Windows drives/UNC roots, and NUL characters.
pub fn normalize_manifest_relative_path(raw: Option<&Value>, key: &str) -> Result<Option<String>> {
    let Some(val) = raw else {
        return Ok(None);
    };
    if val.is_null() {
        return Ok(None);
    }
    let Some(s) = val.as_str() else {
        return Err(PluginError::InvalidInput(format!(
            "plugin.json 字段 {key} 必须是相对路径字符串"
        )));
    };
    let source = s.trim();
    if source.is_empty() {
        return Err(PluginError::InvalidInput(format!(
            "plugin.json 字段 {key} 必须是相对路径字符串"
        )));
    }
    if source.contains('\0') {
        return Err(PluginError::InvalidInput(format!(
            "plugin.json 字段 {key} 包含非法空字符"
        )));
    }
    let slash_path = source.replace('\\', "/");
    if slash_path.starts_with('/') || slash_path.starts_with("//") || has_win_drive_prefix(source) {
        return Err(PluginError::Security(format!(
            "plugin.json 字段 {key} 不能指向插件目录外"
        )));
    }
    let mut parts: Vec<&str> = Vec::new();
    for seg in slash_path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    return Err(PluginError::Security(format!(
                        "plugin.json 字段 {key} 不能指向插件目录外"
                    )));
                }
            }
            s => parts.push(s),
        }
    }
    if parts.is_empty() || slash_path.ends_with('/') {
        return Err(PluginError::InvalidInput(format!(
            "plugin.json 字段 {key} 必须指向插件内文件"
        )));
    }
    Ok(Some(parts.join("/")))
}

/// Applies canonical POSIX normalization to `main`, `icon`, and `binary.*` fields on raw JSON objects
/// so signature verification matches Linux and Windows producers byte-for-byte.
pub fn canonicalize_plugin_manifest_paths(raw: &Map<String, Value>) -> Result<Map<String, Value>> {
    let mut out = raw.clone();
    if let Some(main) = normalize_manifest_relative_path(raw.get("main"), "main")? {
        out.insert("main".into(), Value::String(main));
    } else {
        out.remove("main");
    }
    if let Some(icon) = normalize_manifest_relative_path(raw.get("icon"), "icon")? {
        out.insert("icon".into(), Value::String(icon));
    } else {
        out.remove("icon");
    }
    match raw.get("binary") {
        None | Some(Value::Null) => {
            out.remove("binary");
        }
        Some(Value::Object(bin_obj)) => {
            let mut bin_map = Map::new();
            for (plat, v) in bin_obj {
                if let Some(norm) =
                    normalize_manifest_relative_path(Some(v), &format!("binary.{plat}"))?
                {
                    bin_map.insert(plat.clone(), Value::String(norm));
                }
            }
            if bin_map.is_empty() {
                out.remove("binary");
            } else {
                out.insert("binary".into(), Value::Object(bin_map));
            }
        }
        Some(_) => {
            return Err(PluginError::InvalidInput(
                "plugin.json 字段 binary 必须是对象".into(),
            ));
        }
    }
    Ok(out)
}

fn require_string(obj: &Map<String, Value>, key: &str) -> Result<String> {
    let Some(val) = obj.get(key).and_then(Value::as_str) else {
        return Err(PluginError::InvalidInput(format!(
            "plugin.json 缺少必填字符串字段：{key}"
        )));
    };
    let trimmed = val.trim();
    if trimmed.is_empty() {
        return Err(PluginError::InvalidInput(format!(
            "plugin.json 缺少必填字符串字段：{key}"
        )));
    }
    Ok(trimmed.to_string())
}

fn validate_theme_schema_version(obj: &Map<String, Value>, api_version: u32) -> Result<()> {
    let Some(themes) = obj
        .get("contributes")
        .and_then(Value::as_object)
        .and_then(|c| c.get("themes"))
        .and_then(Value::as_array)
    else {
        return Ok(());
    };
    for contrib in themes {
        let Some(structured) = contrib
            .as_object()
            .and_then(|c| c.get("structured"))
            .and_then(Value::as_object)
        else {
            continue;
        };
        let schema_ver = structured
            .get("schemaVersion")
            .and_then(Value::as_u64)
            .ok_or_else(|| {
                PluginError::InvalidInput(
                    "theme contribution structured schemaVersion must be 1, 2, or 3".into(),
                )
            })?;
        if !matches!(schema_ver, 1..=3) {
            return Err(PluginError::InvalidInput(
                "theme contribution structured schemaVersion must be 1, 2, or 3".into(),
            ));
        }
        if schema_ver == 2 && api_version < 2 {
            return Err(PluginError::InvalidInput(
                "structured schemaVersion 2 需要 plugin.json apiVersion 2".into(),
            ));
        }
        if schema_ver == 3 && api_version < 3 {
            return Err(PluginError::InvalidInput(
                "structured schemaVersion 3 需要 plugin.json apiVersion 3".into(),
            ));
        }
        if let Some(layout) = structured.get("layout") {
            if !layout.is_null() {
                if schema_ver != 3 {
                    return Err(PluginError::InvalidInput(
                        "theme contribution layout requires structured schemaVersion 3".into(),
                    ));
                }
                if !layout.is_object() {
                    return Err(PluginError::InvalidInput(
                        "theme contribution layout must be an object".into(),
                    ));
                }
            }
        }
    }
    Ok(())
}

fn validate_decoder_contributions(
    obj: &Map<String, Value>,
    plugin_type: &[TwilightPluginType],
) -> Result<()> {
    let Some(decoders) = obj
        .get("contributes")
        .and_then(Value::as_object)
        .and_then(|c| c.get("decoders"))
    else {
        if plugin_type.contains(&TwilightPluginType::Decoder) {
            return Err(PluginError::InvalidInput(
                "decoder plugins must declare contributes.decoders".into(),
            ));
        }
        return Ok(());
    };
    if !plugin_type.contains(&TwilightPluginType::Decoder) {
        return Err(PluginError::InvalidInput(
            "contributes.decoders requires plugin type `decoder`".into(),
        ));
    }
    if obj
        .get("main")
        .and_then(Value::as_str)
        .is_none_or(|s| s.trim().is_empty())
    {
        return Err(PluginError::InvalidInput(
            "decoder requires a main entry".into(),
        ));
    }
    if !obj
        .get("permissions")
        .and_then(Value::as_array)
        .is_some_and(|items| items.iter().any(|v| v.as_str() == Some("filesystem:read")))
    {
        return Err(PluginError::InvalidInput(
            "decoder plugins require `filesystem:read` permission".into(),
        ));
    }
    let Some(items) = decoders.as_array() else {
        return Err(PluginError::InvalidInput(
            "contributes.decoders must be an array".into(),
        ));
    };
    if items.is_empty() || items.len() > 32 {
        return Err(PluginError::InvalidInput(
            "contributes.decoders must contain 1..=32 entries".into(),
        ));
    }
    let mut ids = BTreeSet::new();
    for item in items {
        let Some(decoder) = item.as_object() else {
            return Err(PluginError::InvalidInput(
                "decoder contribution must be an object".into(),
            ));
        };
        let id = decoder
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty() && *s == s.trim() && s.len() <= 64)
            .ok_or_else(|| {
                PluginError::InvalidInput("decoder contribution id is invalid".into())
            })?;
        if !ids.insert(id.to_string()) {
            return Err(PluginError::InvalidInput(format!(
                "duplicate decoder contribution id `{id}`"
            )));
        }
        if let Some(name) = decoder.get("name")
            && (!name.is_string() || name.as_str().is_none_or(|s| s.trim().is_empty()))
        {
            return Err(PluginError::InvalidInput(
                "decoder contribution name must be a non-empty string".into(),
            ));
        }
        let Some(extensions) = decoder.get("extensions").and_then(Value::as_array) else {
            return Err(PluginError::InvalidInput(
                "decoder contribution extensions must be a non-empty array".into(),
            ));
        };
        if extensions.is_empty() || extensions.len() > 32 {
            return Err(PluginError::InvalidInput(
                "decoder contribution extensions must contain 1..=32 entries".into(),
            ));
        }
        for extension in extensions {
            let valid = extension.as_str().is_some_and(|s| {
                s.len() <= 16
                    && s.starts_with('.')
                    && s.len() > 1
                    && s.bytes()
                        .skip(1)
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            });
            if !valid {
                return Err(PluginError::InvalidInput(
                    "decoder contribution extension must look like `.ncm`".into(),
                ));
            }
        }
        if let Some(priority) = decoder.get("priority")
            && priority
                .as_i64()
                .is_none_or(|n| !(-10_000..=10_000).contains(&n))
        {
            return Err(PluginError::InvalidInput(
                "decoder contribution priority must be an integer".into(),
            ));
        }
        if let Some(magic) = decoder.get("magic")
            && (!magic.is_array()
                || magic.as_array().is_some_and(|items| {
                    items.len() > 16
                        || items
                            .iter()
                            .any(|v| v.as_str().is_none_or(|s| s.is_empty() || s.len() > 64))
                }))
        {
            return Err(PluginError::InvalidInput(
                "decoder contribution magic must be an array of strings".into(),
            ));
        }
    }
    Ok(())
}

/// Validates and parses a raw `plugin.json` value against Twilight Echo v1..v4 manifest rules.
pub fn validate_plugin_manifest(raw: &Value) -> Result<TwilightPluginManifest> {
    let obj = raw
        .as_object()
        .ok_or_else(|| PluginError::InvalidInput("plugin.json 必须是 JSON 对象".into()))?;

    let id = require_string(obj, "id")?;
    if !is_valid_plugin_id(&id) {
        return Err(PluginError::InvalidInput(
            "plugin.json 字段 id 必须是反域名风格，例如 com.example.plugin".into(),
        ));
    }
    let version = require_string(obj, "version")?;
    if !is_valid_semver(&version) {
        return Err(PluginError::InvalidInput(
            "plugin.json 字段 version 必须遵循 semver，例如 1.0.0".into(),
        ));
    }
    let engines_str = obj
        .get("engines")
        .and_then(Value::as_object)
        .and_then(|e| e.get("twilightEcho"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            PluginError::InvalidInput("plugin.json 缺少 engines.twilightEcho 兼容范围".into())
        })?
        .to_string();

    let api_ver_u64 = obj
        .get("apiVersion")
        .and_then(Value::as_u64)
        .ok_or_else(|| {
            PluginError::InvalidInput("plugin.json 字段 apiVersion 必须是正整数".into())
        })?;
    if api_ver_u64 < 1 {
        return Err(PluginError::InvalidInput(
            "plugin.json 字段 apiVersion 必须是正整数".into(),
        ));
    }
    if api_ver_u64 > u64::from(TWILIGHT_PLUGIN_API_VERSION) {
        return Err(PluginError::InvalidInput(format!(
            "插件 API 版本 {api_ver_u64} 高于宿主支持版本 {TWILIGHT_PLUGIN_API_VERSION}"
        )));
    }
    let api_version = api_ver_u64 as u32;
    validate_theme_schema_version(obj, api_version)?;

    let raw_types = obj
        .get("type")
        .and_then(Value::as_array)
        .filter(|a| !a.is_empty())
        .ok_or_else(|| PluginError::InvalidInput("plugin.json 字段 type 必须是非空数组".into()))?;
    let mut type_set = BTreeSet::new();
    let mut plugin_type = Vec::new();
    for item in raw_types {
        let s = item.as_str().ok_or_else(|| {
            PluginError::InvalidInput(format!("plugin.json 含有未知插件类型：{item}"))
        })?;
        let t = match s {
            "provider" => TwilightPluginType::Provider,
            "tool" => TwilightPluginType::Tool,
            "ui" => TwilightPluginType::Ui,
            "theme" => TwilightPluginType::Theme,
            "dsp" => TwilightPluginType::Dsp,
            "decoder" => TwilightPluginType::Decoder,
            other => {
                return Err(PluginError::InvalidInput(format!(
                    "plugin.json 含有未知插件类型：{other}"
                )));
            }
        };
        if type_set.insert(t) {
            plugin_type.push(t);
        }
    }
    validate_decoder_contributions(obj, &plugin_type)?;

    let canonical = canonicalize_plugin_manifest_paths(obj)?;
    let main = canonical
        .get("main")
        .and_then(Value::as_str)
        .map(ToString::to_string);
    let icon = canonical
        .get("icon")
        .and_then(Value::as_str)
        .map(ToString::to_string);
    let binary = canonical.get("binary").and_then(Value::as_object).map(|m| {
        m.iter()
            .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
            .collect::<BTreeMap<String, String>>()
    });

    let dependencies = match obj.get("dependencies") {
        None | Some(Value::Null) => None,
        Some(Value::Object(dep_obj)) => {
            let mut deps = BTreeMap::new();
            for (dep_id, range_val) in dep_obj {
                if !is_valid_plugin_id(dep_id) {
                    return Err(PluginError::InvalidInput(format!(
                        "plugin.json dependencies 含有非法插件 ID：{dep_id}"
                    )));
                }
                let range = range_val
                    .as_str()
                    .map(str::trim)
                    .filter(|r| is_supported_semver_range(r))
                    .ok_or_else(|| {
                        PluginError::InvalidInput(format!(
                            "plugin.json dependencies.{dep_id} 必须是受支持的 semver range"
                        ))
                    })?;
                deps.insert(dep_id.clone(), range.to_string());
            }
            if deps.is_empty() { None } else { Some(deps) }
        }
        Some(_) => {
            return Err(PluginError::InvalidInput(
                "plugin.json 字段 dependencies 必须是对象".into(),
            ));
        }
    };

    if plugin_type.len() == 1
        && plugin_type[0] == TwilightPluginType::Theme
        && (main.is_some() || binary.is_some())
    {
        return Err(PluginError::InvalidInput(
            "纯 theme 插件只能通过 contributes.themes 声明，不能包含 main 或 binary".into(),
        ));
    }

    let raw_perms = obj
        .get("permissions")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            PluginError::InvalidInput("plugin.json 字段 permissions 必须是数组".into())
        })?;
    let mut perm_set = BTreeSet::new();
    let mut permissions = Vec::new();
    for item in raw_perms {
        let s = item.as_str().ok_or_else(|| {
            PluginError::InvalidInput(format!("plugin.json 含有未知权限声明：{item}"))
        })?;
        let p = TwilightPluginPermission::parse(s).ok_or_else(|| {
            PluginError::InvalidInput(format!("plugin.json 含有未知权限声明：{s}"))
        })?;
        if perm_set.insert(p) {
            permissions.push(p);
        }
    }

    let experiences = normalize_experiences(
        api_version,
        &plugin_type,
        &permissions,
        obj.get("contributes"),
    )?;
    let has_theme_contrib = plugin_type.contains(&TwilightPluginType::Theme)
        && obj
            .get("contributes")
            .and_then(Value::as_object)
            .and_then(|c| c.get("themes"))
            .and_then(Value::as_array)
            .is_some_and(|a| !a.is_empty());

    if main.is_none() && binary.is_none() && !has_theme_contrib && experiences.is_empty() {
        return Err(PluginError::InvalidInput(
            "plugin.json 必须声明 main 或 binary，或为 theme 声明 contributes.themes".into(),
        ));
    }
    if plugin_type.contains(&TwilightPluginType::Dsp) {
        if binary.is_none() {
            return Err(PluginError::InvalidInput(
                "type 包含 dsp 时必须声明 binary".into(),
            ));
        }
        if !permissions.contains(&TwilightPluginPermission::DspNative) {
            return Err(PluginError::InvalidInput(
                "type 包含 dsp 时必须声明 dsp:native 权限".into(),
            ));
        }
    }

    let android_runtime = obj
        .get("androidRuntime")
        .filter(|v| !v.is_null())
        .map(|v| serde_json::from_value::<TwilightAndroidPluginRuntime>(v.clone()))
        .transpose()?;
    let runtime_files = obj
        .get("runtimeFiles")
        .filter(|v| !v.is_null())
        .map(|v| serde_json::from_value::<Vec<String>>(v.clone()))
        .transpose()?;

    Ok(TwilightPluginManifest {
        id,
        name: require_string(obj, "name")?,
        version,
        description: require_string(obj, "description")?,
        author: require_string(obj, "author")?,
        license: require_string(obj, "license")?,
        plugin_type,
        main,
        binary,
        dependencies,
        engines: PluginEnginesConstraint {
            twilight_echo: engines_str,
        },
        api_version,
        permissions,
        contributes: obj.get("contributes").cloned(),
        homepage: obj
            .get("homepage")
            .and_then(Value::as_str)
            .map(|s| s.trim().to_string()),
        repository: obj
            .get("repository")
            .and_then(Value::as_str)
            .map(|s| s.trim().to_string()),
        icon,
        signature: obj.get("signature").cloned(),
        android_runtime,
        runtime_files,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn decoder_manifest(with_contribution: bool) -> Value {
        let mut value = json!({
            "id": "com.example.decoder",
            "name": "Example Decoder",
            "version": "1.0.0",
            "description": "test",
            "author": "test",
            "license": "MIT",
            "type": ["decoder"],
            "main": "dist/index.js",
            "engines": {"twilightEcho": ">=1.0.0"},
            "apiVersion": 4,
            "permissions": ["filesystem:read"]
        });
        if with_contribution {
            value["contributes"] = json!({
                "decoders": [{
                    "id": "ncm",
                    "name": "NCM",
                    "extensions": [".ncm"],
                    "priority": 10,
                    "magic": ["4e434d"]
                }]
            });
        }
        value
    }

    #[test]
    fn decoder_rejects_invalid_routes_and_spoofed_worker_registrations() {
        use crate::runtime::host_api::{PluginRuntimeRegistrations, declared_decoder};
        use crate::runtime::worker_host::sanitize_registrations_for_manifest;
        let mut raw = decoder_manifest(true);
        let mut manifest = validate_plugin_manifest(&raw).unwrap();
        let route = declared_decoder(&manifest, "ncm").unwrap();
        let mut regs = PluginRuntimeRegistrations::default();
        regs.decoders.insert(route.id.clone(), route.clone());
        assert!(
            sanitize_registrations_for_manifest(&manifest, regs.clone())
                .1
                .is_empty()
        );
        for mut fake in [route.clone(), route.clone(), route.clone()]
            .into_iter()
            .enumerate()
        {
            match fake.0 {
                0 => fake.1.plugin_id = "another.plugin".into(),
                1 => fake.1.extensions.push(".txt".into()),
                _ => fake.1.supported_methods.clear(),
            }
            let mut bad = regs.clone();
            bad.decoders.insert(route.id.clone(), fake.1);
            assert!(
                sanitize_registrations_for_manifest(&manifest, bad)
                    .0
                    .decoders
                    .is_empty()
            );
        }
        manifest.permissions.clear();
        assert!(
            sanitize_registrations_for_manifest(&manifest, regs)
                .0
                .decoders
                .is_empty()
        );
        raw["contributes"]["decoders"][0]["extensions"] = json!([".."]);
        assert!(validate_plugin_manifest(&raw).is_err());
        raw["permissions"] = json!([]);
        assert!(
            validate_plugin_manifest(&raw)
                .unwrap_err()
                .to_string()
                .contains("filesystem:read")
        );
    }

    #[test]
    fn decoder_manifest_requires_contribution() {
        let error = validate_plugin_manifest(&decoder_manifest(false)).unwrap_err();
        assert!(error.to_string().contains("contributes.decoders"));
    }

    #[test]
    fn decoder_manifest_accepts_filesystem_permission_and_extension() {
        let manifest = validate_plugin_manifest(&decoder_manifest(true)).unwrap();
        assert_eq!(manifest.plugin_type, vec![TwilightPluginType::Decoder]);
        assert!(
            manifest
                .permissions
                .contains(&TwilightPluginPermission::FilesystemRead)
        );
    }
}
