//! Secure `.tep` Theme Plugin archive & user `theme.json` ZIP archive parser, validator, and writer.

use crate::assets::{
    ThemeAssetType, is_supported_asset_extension, is_valid_asset_id, is_valid_asset_magic_bytes,
    lowercase_extension,
};
use crate::css::{ExtractedThemeCss, extract_theme_css};
use crate::error::{ThemeError, ThemeResult};
use crate::layout::find_invalid_theme_shell_layout_fields;
use crate::modes::find_unsupported_theme_mode_ids;
use crate::presets::{
    STRUCTURED_PLUGIN_THEME_MODE_SCHEMA_VERSION, STRUCTURED_PLUGIN_THEME_SCHEMA_VERSION,
    StructuredPluginTheme, THEME_ARCHIVE_SCHEMA_VERSION, ThemeAssetReference, ThemeProfileV2,
    normalize_structured_plugin_theme_json, normalize_theme_assets_json,
    normalize_theme_profile_json,
};
use crate::tokens::has_unsafe_css_value_constructs;
use crate::workshop::{
    ThemeEditorDescriptor, WorkshopProject, compile_workshop_theme, diagnose_workshop_project,
    export_workshop_editor, normalize_theme_editor_json,
};
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::io::{Cursor, Read, Write};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

// ---------------------------------------------------------------------------
// Security & Size Limits (`packageSecurity.ts`, `themeArchiveValidation.ts`)
// ---------------------------------------------------------------------------

/// Maximum compressed `.tep` plugin archive size (`50 MiB`).
pub const MAX_PLUGIN_PACKAGE_BYTES: usize = 50 * 1024 * 1024;
/// Maximum total extracted payload size inside a `.tep` package (`100 MiB`).
pub const MAX_PLUGIN_EXTRACTED_BYTES: usize = 100 * 1024 * 1024;
/// Maximum file count inside a `.tep` package (`2,000`).
pub const MAX_PLUGIN_PACKAGE_FILES: usize = 2000;
/// Maximum uncompressed size of any single file in a `.tep` package (`50 MiB`).
pub const MAX_PLUGIN_ENTRY_BYTES: usize = 50 * 1024 * 1024;
/// Maximum UTF-8 path length of any entry in a `.tep` package (`4096`).
pub const MAX_PLUGIN_ENTRY_PATH_LENGTH: usize = 4096;

/// Maximum compressed user theme ZIP archive size (`20 MiB`).
pub const MAX_THEME_ARCHIVE_BYTES: usize = 20 * 1024 * 1024;
/// Maximum total extracted payload size inside a user theme ZIP (`40 MiB`).
pub const MAX_THEME_EXTRACTED_BYTES: usize = 40 * 1024 * 1024;
/// Maximum file count inside a user theme ZIP (`128`).
pub const MAX_THEME_ARCHIVE_FILES: usize = 128;
/// Maximum `theme.json` size inside a user theme ZIP (`2 MiB`).
pub const MAX_THEME_JSON_BYTES: usize = 2 * 1024 * 1024;
/// Maximum JSON nesting depth allowed during archive manifest / theme.json parsing.
pub const MAX_ARCHIVE_JSON_DEPTH: usize = 64;

const TWILIGHT_PLUGIN_API_VERSION: u32 = 4;

const PLUGIN_TYPES: &[&str] = &["provider", "tool", "ui", "theme", "dsp"];
const PLUGIN_PERMISSIONS: &[&str] = &[
    "network",
    "filesystem:read",
    "filesystem:write",
    "player:control",
    "player:observe",
    "library:read",
    "library:write",
    "settings",
    "clipboard",
    "ui:inject",
    "app:settings",
    "plugins:manage",
    "dsp:native",
];

// ---------------------------------------------------------------------------
// Public Types
// ---------------------------------------------------------------------------

/// Validated plugin manifest (`plugin.json`) subset needed by host & theme loaders.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginManifestSummary {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub author: String,
    pub license: String,
    pub r#type: Vec<String>,
    pub api_version: u32,
    pub engines_twilight_echo: String,
    pub permissions: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub main: Option<String>,
}

/// Validated `contributes.themes[]` contribution extracted from a `.tep` package.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedTepThemeContribution {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub variables: Option<IndexMap<String, String>>,
    pub stylesheet_path: Option<String>,
    pub stylesheet_css: Option<String>,
    pub extracted_css: Option<ExtractedThemeCss>,
    pub structured: Option<StructuredPluginTheme>,
    pub editor: Option<ThemeEditorDescriptor>,
    pub compatibility_notes: Vec<String>,
}

/// Fully parsed and security-verified `.tep` theme plugin package.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedTepThemePackage {
    pub manifest: PluginManifestSummary,
    pub themes: Vec<ParsedTepThemeContribution>,
    pub attribution: Option<serde_json::Value>,
    pub file_count: usize,
    pub total_extracted_bytes: usize,
    pub package_sha256: String,
}

/// Extracted & validated user theme ZIP (`theme.json` + binary assets).
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedThemeArchive {
    pub schema_version: u32,
    pub profile: ThemeProfileV2,
    /// Asset payloads keyed by archive-relative path stripped of `"assets/"` (matching `ThemeAssetReference::path`).
    pub asset_bytes: IndexMap<String, Vec<u8>>,
    pub archive_sha256: String,
}

// ---------------------------------------------------------------------------
// .tep Package Security Preflight & Parser (`packageSecurity.ts`, `manifest.ts`, `themeContribution.ts`)
// ---------------------------------------------------------------------------

/// Runs binary & entry-table security inspection on `.tep` bytes without unpacking to disk.
pub fn inspect_tep_archive_bytes(bytes: &[u8]) -> ThemeResult<(usize, usize)> {
    if bytes.len() > MAX_PLUGIN_PACKAGE_BYTES {
        return Err(ThemeError::ArchiveSecurity(
            "插件包文件过大 (exceeds 50 MiB)".into(),
        ));
    }
    let mut archive = ZipArchive::new(Cursor::new(bytes))?;
    let mut files = 0usize;
    let mut total_bytes = 0usize;

    for i in 0..archive.len() {
        let file = archive.by_index(i)?;
        validate_tep_entry_metadata(
            file.name(),
            file.is_symlink(),
            file.size(),
            file.unix_mode(),
        )?;
        if !file.is_dir() {
            files = files.saturating_add(1);
            if files > MAX_PLUGIN_PACKAGE_FILES {
                return Err(ThemeError::ArchiveSecurity(
                    "插件包文件数量过多 (exceeds 2000 files)".into(),
                ));
            }
            let entry_size = file.size() as usize;
            if entry_size > MAX_PLUGIN_ENTRY_BYTES {
                return Err(ThemeError::ArchiveSecurity(
                    "插件包单文件解压后过大 (exceeds 50 MiB)".into(),
                ));
            }
            total_bytes = total_bytes.saturating_add(entry_size);
            if total_bytes > MAX_PLUGIN_EXTRACTED_BYTES {
                return Err(ThemeError::ArchiveSecurity(
                    "插件包解压后过大 (exceeds 100 MiB)".into(),
                ));
            }
        }
    }

    Ok((files, total_bytes))
}

fn validate_tep_entry_metadata(
    name: &str,
    is_symlink: bool,
    uncompressed_size: u64,
    unix_mode: Option<u32>,
) -> ThemeResult<()> {
    if name.is_empty() || name.len() > MAX_PLUGIN_ENTRY_PATH_LENGTH {
        return Err(ThemeError::ArchiveSecurity(format!(
            "插件包含有非法路径: {name}"
        )));
    }
    if name.contains('\\') || name.starts_with('/') || name.starts_with('~') {
        return Err(ThemeError::ArchiveSecurity(format!(
            "插件包含有非法路径: {name}"
        )));
    }
    if has_windows_drive_prefix(name) {
        return Err(ThemeError::ArchiveSecurity(format!(
            "插件包含有绝对路径: {name}"
        )));
    }
    if name.split('/').any(|part| part == "..") {
        return Err(ThemeError::ArchiveSecurity(format!(
            "插件包不能包含越界路径: {name}"
        )));
    }
    if uncompressed_size > MAX_PLUGIN_ENTRY_BYTES as u64 {
        return Err(ThemeError::ArchiveSecurity(
            "插件包单文件大小超出限制".into(),
        ));
    }
    if is_symlink || unix_mode.is_some_and(|mode| (mode & 0o170000) == 0o120000) {
        return Err(ThemeError::ArchiveSecurity(format!(
            "插件包不能包含符号链接: {name}"
        )));
    }
    Ok(())
}

/// Parses and validates a `.tep` theme plugin package from bytes:
/// enforces all `packageSecurity.ts` bounds, `plugin.json` manifest rules,
/// `normalizeThemeContribution`, `lightningcss` stylesheet parsing, and `ATTRIBUTION.json`.
pub fn parse_tep_theme_package(bytes: &[u8]) -> ThemeResult<ParsedTepThemePackage> {
    let (file_count, _) = inspect_tep_archive_bytes(bytes)?;
    let package_sha256 = sha256_hex(bytes);

    let mut archive = ZipArchive::new(Cursor::new(bytes))?;
    let mut file_map: IndexMap<String, Vec<u8>> = IndexMap::new();
    let mut actual_total_bytes = 0usize;

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        if entry.is_dir() {
            continue;
        }
        let name = normalize_zip_entry_name(entry.name());
        let mut buf = Vec::new();
        let mut limited = (&mut entry).take((MAX_PLUGIN_ENTRY_BYTES + 1) as u64);
        limited.read_to_end(&mut buf)?;
        if buf.len() > MAX_PLUGIN_ENTRY_BYTES {
            return Err(ThemeError::ArchiveSecurity(
                "插件包单文件真实解压大小超过 50 MiB".into(),
            ));
        }
        actual_total_bytes = actual_total_bytes.saturating_add(buf.len());
        if actual_total_bytes > MAX_PLUGIN_EXTRACTED_BYTES {
            return Err(ThemeError::ArchiveSecurity(
                "插件包真实解压总大小超过 100 MiB".into(),
            ));
        }
        if file_map.insert(name.clone(), buf).is_some() {
            return Err(ThemeError::ArchiveSecurity(format!(
                "插件包包含重复文件: {name}"
            )));
        }
    }

    let manifest_bytes = file_map.get("plugin.json").ok_or_else(|| {
        ThemeError::InvalidPluginContribution("插件包缺少根目录 plugin.json".into())
    })?;
    let manifest_raw: serde_json::Value =
        parse_json_with_depth_limit(manifest_bytes, MAX_ARCHIVE_JSON_DEPTH)?;
    let manifest = validate_plugin_manifest_json(&manifest_raw)?;
    if !manifest.r#type.iter().any(|t| t == "theme") {
        return Err(ThemeError::InvalidPluginContribution(
            "只有 theme 类型插件可以注册主题".into(),
        ));
    }

    let raw_themes = manifest_raw
        .get("contributes")
        .and_then(|c| c.get("themes"))
        .and_then(|t| t.as_array())
        .ok_or_else(|| {
            ThemeError::InvalidPluginContribution("theme 插件缺少 contributes.themes".into())
        })?;
    if raw_themes.is_empty() {
        return Err(ThemeError::InvalidPluginContribution(
            "contributes.themes 不能为空".into(),
        ));
    }

    let mut themes = Vec::with_capacity(raw_themes.len());
    for raw_theme in raw_themes {
        let mut contrib =
            normalize_theme_contribution_json(manifest.api_version, &manifest.r#type, raw_theme)?;
        if let Some(rel_css_path) = &contrib.stylesheet_path {
            let css_bytes = file_map.get(rel_css_path).ok_or_else(|| {
                ThemeError::InvalidPluginContribution(format!(
                    "主题 stylesheet 文件不存在: {rel_css_path}"
                ))
            })?;
            let css_str = std::str::from_utf8(css_bytes).map_err(|_| {
                ThemeError::InvalidCss(format!("stylesheet 不是有效 UTF-8: {rel_css_path}"))
            })?;
            let extracted = extract_theme_css(css_str);
            contrib.stylesheet_css = Some(css_str.to_string());
            contrib.extracted_css = Some(extracted);
        }
        themes.push(contrib);
    }

    let attribution = match file_map.get("ATTRIBUTION.json") {
        Some(attr_bytes) => Some(parse_json_with_depth_limit(
            attr_bytes,
            MAX_ARCHIVE_JSON_DEPTH,
        )?),
        None => None,
    };

    Ok(ParsedTepThemePackage {
        manifest,
        themes,
        attribution,
        file_count,
        total_extracted_bytes: actual_total_bytes,
        package_sha256,
    })
}

/// Packages and exports a validated `WorkshopProject` into a STORED `.tep` ZIP archive
/// matching `packageProject` + `writeStoredZip` in `src/main/ipc/themeWorkshop.ts`.
pub fn write_workshop_tep_archive(project: &WorkshopProject) -> ThemeResult<Vec<u8>> {
    let report = diagnose_workshop_project(project);
    if report.errors > 0 {
        let first_msg = report
            .diagnostics
            .iter()
            .find(|d| d.severity == crate::css::CssDiagnosticSeverity::Error)
            .map(|d| d.message.as_str())
            .unwrap_or("unknown diagnostic error");
        return Err(ThemeError::InvalidWorkshopProject(format!(
            "主题有 {} 个错误：{first_msg}",
            report.errors
        )));
    }
    let compiled = compile_workshop_theme(project)?;
    let complete_appearance = match &compiled.structured {
        StructuredPluginTheme::V3 {
            appearance,
            tone_schedule,
            icon_assets,
            ..
        } => {
            appearance.is_some()
                || tone_schedule.is_some()
                || icon_assets.as_ref().is_some_and(|m| !m.is_empty())
        }
        _ => false,
    };

    let plugin_id = format!("com.twilightecho.theme.user-{}", project.id);
    let author = if !project.author.trim().is_empty() {
        project.author.as_str()
    } else if !project.base.author.trim().is_empty() {
        project.base.author.as_str()
    } else {
        "个人主题"
    };
    let license = if project.base.license.trim().is_empty() {
        "UNLICENSED"
    } else {
        project.base.license.as_str()
    };
    let description = if project.description.trim().is_empty() {
        "自定义主题"
    } else {
        project.description.as_str()
    };

    let editor = export_workshop_editor(project);
    let plugin_json = serde_json::json!({
        "id": plugin_id,
        "name": project.name,
        "description": description,
        "version": project.version,
        "author": author,
        "license": license,
        "type": ["theme"],
        "apiVersion": 3,
        "engines": {
            "twilightEcho": if complete_appearance { ">=1.4.0-0" } else { ">=1.2.0" }
        },
        "permissions": [],
        "contributes": {
            "themes": [
                {
                    "id": "custom",
                    "name": project.name,
                    "stylesheet": "theme.css",
                    "structured": compiled.structured,
                    "variables": compiled.variables,
                    "editor": editor
                }
            ]
        }
    });

    let attr_assets: Option<Vec<serde_json::Value>> = project.assets.as_ref().map(|list| {
        list.iter()
            .map(|a| {
                serde_json::json!({
                    "name": a.name,
                    "license": a.license,
                    "source": a.source,
                })
            })
            .collect()
    });
    let attribution_json = serde_json::json!({
        "sourcePlugin": project.base.plugin_id,
        "sourceVersion": project.base.version,
        "author": project.base.author,
        "license": project.base.license,
        "notices": project.base.notices,
        "assets": attr_assets,
    });

    let mut files: Vec<(&str, Vec<u8>)> = vec![
        (
            "ATTRIBUTION.json",
            serde_json::to_vec_pretty(&attribution_json)?,
        ),
        ("plugin.json", serde_json::to_vec_pretty(&plugin_json)?),
        ("theme.css", compiled.css.into_bytes()),
    ];
    files.sort_by(|a, b| a.0.cmp(b.0));

    write_stored_zip_from_entries(&files)
}

// ---------------------------------------------------------------------------
// User Theme Archive (`theme.json` ZIP) Preflight, Parser & Writer
// ---------------------------------------------------------------------------

/// Inspects Central Directory & EOCD bytes before allocating/decompressing (`themeArchiveValidation.ts`).
pub fn preflight_theme_archive_bytes(archive: &[u8]) -> ThemeResult<()> {
    if archive.len() < 22 || archive.len() > MAX_THEME_ARCHIVE_BYTES {
        return Err(ThemeError::ArchiveSecurity("主题包大小无效".into()));
    }
    let minimum_eocd_offset = archive.len().saturating_sub(65_535 + 22);
    let mut eocd_offset: Option<usize> = None;
    let mut cursor = archive.len() - 22;
    loop {
        if read_u32_le(archive, cursor) == Some(0x0605_4b50) {
            eocd_offset = Some(cursor);
            break;
        }
        if cursor == minimum_eocd_offset {
            break;
        }
        cursor -= 1;
    }
    let eocd =
        eocd_offset.ok_or_else(|| ThemeError::ArchiveSecurity("主题包 ZIP 目录无效".into()))?;

    let disk = read_u16_le(archive, eocd + 4).unwrap_or(u16::MAX);
    let dir_disk = read_u16_le(archive, eocd + 6).unwrap_or(u16::MAX);
    let disk_entries = read_u16_le(archive, eocd + 8).unwrap_or(u16::MAX);
    let total_entries = read_u16_le(archive, eocd + 10).unwrap_or(u16::MAX);
    let dir_size = read_u32_le(archive, eocd + 12).unwrap_or(u32::MAX);
    let dir_offset = read_u32_le(archive, eocd + 16).unwrap_or(u32::MAX);
    let comment_len = read_u16_le(archive, eocd + 20).unwrap_or(u16::MAX) as usize;

    if disk != 0
        || dir_disk != 0
        || disk_entries != total_entries
        || total_entries == 0xffff
        || dir_size == 0xffff_ffff
        || dir_offset == 0xffff_ffff
        || (total_entries as usize) > MAX_THEME_ARCHIVE_FILES
        || eocd + 22 + comment_len != archive.len()
        || (dir_offset as usize).saturating_add(dir_size as usize) > eocd
    {
        return Err(ThemeError::ArchiveSecurity(
            "主题包 ZIP 目录不受支持".into(),
        ));
    }

    let mut offset = dir_offset as usize;
    let dir_end = offset + dir_size as usize;
    let mut total_bytes = 0usize;
    let mut file_count = 0usize;
    let mut names = BTreeSet::new();

    for _ in 0..total_entries {
        if offset + 46 > archive.len() || read_u32_le(archive, offset) != Some(0x0201_4b50) {
            return Err(ThemeError::ArchiveSecurity("主题包 ZIP 条目无效".into()));
        }
        let version_made_by = read_u16_le(archive, offset + 4).unwrap_or(0);
        let flags = read_u16_le(archive, offset + 8).unwrap_or(0);
        let method = read_u16_le(archive, offset + 10).unwrap_or(u16::MAX);
        let compressed_size = read_u32_le(archive, offset + 20).unwrap_or(u32::MAX);
        let uncompressed_size = read_u32_le(archive, offset + 24).unwrap_or(u32::MAX);
        let name_len = read_u16_le(archive, offset + 28).unwrap_or(0) as usize;
        let extra_len = read_u16_le(archive, offset + 30).unwrap_or(0) as usize;
        let comment_entry_len = read_u16_le(archive, offset + 32).unwrap_or(0) as usize;
        let external_attrs = read_u32_le(archive, offset + 38).unwrap_or(0);
        let entry_len = 46 + name_len + extra_len + comment_entry_len;

        if offset + entry_len > archive.len()
            || (flags & 0x1) != 0
            || (method != 0 && method != 8)
            || compressed_size == 0xffff_ffff
            || uncompressed_size == 0xffff_ffff
        {
            return Err(ThemeError::ArchiveSecurity(
                "主题包 ZIP 条目不受支持".into(),
            ));
        }

        let name = std::str::from_utf8(&archive[offset + 46..offset + 46 + name_len])
            .map_err(|_| ThemeError::ArchiveSecurity("主题资源路径编码无效".into()))?;
        let path_part = name.strip_suffix('/').unwrap_or(name);
        let unix_mode = external_attrs >> 16;
        let is_symlink = (version_made_by >> 8) == 3 && (unix_mode & 0o170000) == 0o120000;

        if name.is_empty()
            || name.contains('\\')
            || name.starts_with('/')
            || has_windows_drive_prefix(name)
            || path_part
                .split('/')
                .any(|seg| seg.is_empty() || seg == "..")
            || is_symlink
            || !names.insert(name.to_string())
        {
            return Err(ThemeError::ArchiveSecurity("主题资源路径越界或重复".into()));
        }

        if !name.ends_with('/') {
            file_count += 1;
            total_bytes = total_bytes.saturating_add(uncompressed_size as usize);
            if name == "theme.json" {
                if uncompressed_size as usize > MAX_THEME_JSON_BYTES {
                    return Err(ThemeError::ArchiveSecurity("theme.json 过大".into()));
                }
            } else if !name.starts_with("assets/") || !is_supported_asset_extension(name) {
                return Err(ThemeError::ArchiveSecurity(
                    "主题包只能包含 theme.json 与受支持的 assets/".into(),
                ));
            }
        }
        if total_bytes > MAX_THEME_EXTRACTED_BYTES || file_count > MAX_THEME_ARCHIVE_FILES {
            return Err(ThemeError::ArchiveSecurity("主题包解压规模超过限制".into()));
        }
        offset += entry_len;
    }

    if offset != dir_end || !names.contains("theme.json") {
        return Err(ThemeError::ArchiveSecurity(
            "主题包 ZIP 目录与 theme.json 不完整".into(),
        ));
    }
    Ok(())
}

/// Parses and validates a user theme ZIP archive from bytes (`importThemeArchive`).
pub fn parse_theme_archive_bytes(bytes: &[u8]) -> ThemeResult<ParsedThemeArchive> {
    preflight_theme_archive_bytes(bytes)?;
    let archive_sha256 = sha256_hex(bytes);

    let mut archive = ZipArchive::new(Cursor::new(bytes))?;
    let mut entries: IndexMap<String, Vec<u8>> = IndexMap::new();
    let mut actual_total = 0usize;

    for i in 0..archive.len() {
        let mut file = archive.by_index(i)?;
        if file.is_dir() {
            continue;
        }
        let name = file.name().to_string();
        let cap = if name == "theme.json" {
            MAX_THEME_JSON_BYTES
        } else {
            MAX_THEME_EXTRACTED_BYTES
        };
        let mut buf = Vec::new();
        let mut limited = (&mut file).take((cap + 1) as u64);
        limited.read_to_end(&mut buf)?;
        if buf.len() > cap {
            return Err(ThemeError::ArchiveSecurity(format!(
                "{name} 真实解压大小超出限制"
            )));
        }
        actual_total = actual_total.saturating_add(buf.len());
        if actual_total > MAX_THEME_EXTRACTED_BYTES {
            return Err(ThemeError::ArchiveSecurity("主题包解压后超过 40 MB".into()));
        }
        entries.insert(name, buf);
    }

    let theme_json_bytes = entries
        .get("theme.json")
        .ok_or_else(|| ThemeError::ArchiveSecurity("主题包根目录缺少 theme.json".into()))?;
    if theme_json_bytes.len() > MAX_THEME_JSON_BYTES {
        return Err(ThemeError::ArchiveSecurity("theme.json 过大".into()));
    }
    let parsed_doc = parse_json_with_depth_limit(theme_json_bytes, MAX_ARCHIVE_JSON_DEPTH)?;
    let doc_obj = parsed_doc
        .as_object()
        .ok_or_else(|| ThemeError::ArchiveSecurity("theme.json 必须是对象".into()))?;
    let schema_ver = doc_obj
        .get("schemaVersion")
        .and_then(|v| v.as_u64())
        .map(|v| v as u32)
        .filter(|v| *v == 1 || *v == THEME_ARCHIVE_SCHEMA_VERSION)
        .ok_or_else(|| ThemeError::ArchiveSecurity("不支持的主题包版本".into()))?;

    let raw_profile = doc_obj
        .get("profile")
        .and_then(|v| v.as_object())
        .ok_or_else(|| ThemeError::ArchiveSecurity("theme.json 缺少 profile 对象".into()))?;
    let profile_schema_ver = raw_profile
        .get("schemaVersion")
        .and_then(|v| v.as_u64())
        .map(|v| v as u32);
    if profile_schema_ver != Some(schema_ver) {
        return Err(ThemeError::ArchiveSecurity("主题包与档案版本不一致".into()));
    }

    let declared_assets = validate_declared_archive_assets(doc_obj.get("assets"), &entries)?;

    let mut profile_value = serde_json::Value::Object(raw_profile.clone());
    if let Some(obj) = profile_value.as_object_mut() {
        obj.insert("assets".into(), serde_json::to_value(&declared_assets)?);
    }
    let profile = normalize_theme_profile_json(&profile_value)
        .ok_or_else(|| ThemeError::ArchiveSecurity("主题包中的档案无效".into()))?;

    let mut asset_bytes = IndexMap::new();
    for (name, data) in entries {
        if let Some(rel) = name.strip_prefix("assets/") {
            asset_bytes.insert(rel.to_string(), data);
        }
    }

    Ok(ParsedThemeArchive {
        schema_version: schema_ver,
        profile,
        asset_bytes,
        archive_sha256,
    })
}

/// Serializes and packages a `ThemeProfileV2` + raw asset buffers into a STORED user theme ZIP
/// matching `exportThemeArchive` (`themeArchive.ts`).
pub fn write_theme_archive_bytes(
    profile: &ThemeProfileV2,
    asset_bytes: &IndexMap<String, Vec<u8>>,
) -> ThemeResult<Vec<u8>> {
    let profile_val = serde_json::to_value(profile)?;
    let normalized = normalize_theme_profile_json(&profile_val)
        .ok_or_else(|| ThemeError::ArchiveSecurity("主题档案无效".into()))?;

    let mut zip_entries: Vec<(String, Vec<u8>)> = Vec::new();
    let mut doc_assets: Vec<ThemeAssetReference> = Vec::new();
    let mut image_ids = BTreeSet::new();

    for asset in normalized.assets.as_deref().unwrap_or(&[]) {
        let data = asset_bytes
            .get(&asset.path)
            .ok_or_else(|| ThemeError::InvalidAsset(format!("主题资源不存在: {}", asset.id)))?;
        let ext = lowercase_extension(&asset.path);
        if !is_valid_asset_magic_bytes(data, &ext) {
            return Err(ThemeError::InvalidAsset(format!(
                "主题资源内容与扩展名不匹配: {}",
                asset.path
            )));
        }
        let archive_path = format!("assets/{}", asset.path);
        if asset.r#type == ThemeAssetType::Image {
            image_ids.insert(asset.id.as_str());
        }
        doc_assets.push(ThemeAssetReference {
            id: asset.id.clone(),
            path: archive_path.clone(),
            r#type: asset.r#type,
        });
        zip_entries.push((archive_path, data.clone()));
    }

    if let Some(icon_bindings) = &normalized.icon_bindings {
        if icon_bindings
            .values()
            .any(|id| !image_ids.contains(id.as_str()))
        {
            return Err(ThemeError::InvalidAsset("主题图标的本地资源不可用".into()));
        }
    }

    let document = serde_json::json!({
        "schemaVersion": THEME_ARCHIVE_SCHEMA_VERSION,
        "profile": normalized,
        "assets": doc_assets,
    });
    let theme_json_bytes = serde_json::to_vec_pretty(&document)?;
    if theme_json_bytes.len() > MAX_THEME_JSON_BYTES {
        return Err(ThemeError::ArchiveSecurity("theme.json 过大".into()));
    }
    zip_entries.push(("theme.json".into(), theme_json_bytes));
    zip_entries.sort_by(|a, b| a.0.cmp(&b.0));

    let entry_refs: Vec<(&str, Vec<u8>)> = zip_entries
        .iter()
        .map(|(k, v)| (k.as_str(), v.clone()))
        .collect();
    let bytes = write_stored_zip_from_entries(&entry_refs)?;
    if bytes.len() > MAX_THEME_ARCHIVE_BYTES {
        return Err(ThemeError::ArchiveSecurity("主题包超过 20 MB 上限".into()));
    }
    Ok(bytes)
}

// ---------------------------------------------------------------------------
// Internal Validation Helpers
// ---------------------------------------------------------------------------

fn validate_plugin_manifest_json(raw: &serde_json::Value) -> ThemeResult<PluginManifestSummary> {
    let obj = raw.as_object().ok_or_else(|| {
        ThemeError::InvalidPluginContribution("plugin.json 必须是 JSON 对象".into())
    })?;
    let require_str = |key: &str| -> ThemeResult<String> {
        let s = obj
            .get(key)
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                ThemeError::InvalidPluginContribution(format!(
                    "plugin.json 缺少必填字符串字段：{key}"
                ))
            })?;
        Ok(s.to_string())
    };
    let id = require_str("id")?;
    if !is_plugin_reverse_domain_id(&id) {
        return Err(ThemeError::InvalidPluginContribution(
            "plugin.json 字段 id 必须是反域名风格，例如 com.example.plugin".into(),
        ));
    }
    let version = require_str("version")?;
    if !is_semver(&version) {
        return Err(ThemeError::InvalidPluginContribution(
            "plugin.json 字段 version 必须遵循 semver".into(),
        ));
    }
    let engines_te = obj
        .get("engines")
        .and_then(|v| v.as_object())
        .and_then(|e| e.get("twilightEcho"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            ThemeError::InvalidPluginContribution(
                "plugin.json 缺少 engines.twilightEcho 兼容范围".into(),
            )
        })?
        .to_string();

    let api_version = obj
        .get("apiVersion")
        .and_then(|v| v.as_u64())
        .filter(|&v| (1..=TWILIGHT_PLUGIN_API_VERSION as u64).contains(&v))
        .map(|v| v as u32)
        .ok_or_else(|| {
            ThemeError::InvalidPluginContribution(format!(
                "plugin.json 字段 apiVersion 必须在 1..={TWILIGHT_PLUGIN_API_VERSION} 之间"
            ))
        })?;

    let raw_types = obj
        .get("type")
        .and_then(|v| v.as_array())
        .filter(|a| !a.is_empty())
        .ok_or_else(|| {
            ThemeError::InvalidPluginContribution("plugin.json 字段 type 必须是非空数组".into())
        })?;
    let mut types = Vec::new();
    for item in raw_types {
        let s = item.as_str().ok_or_else(|| {
            ThemeError::InvalidPluginContribution("plugin.json type 元素必须是字符串".into())
        })?;
        if !PLUGIN_TYPES.contains(&s) {
            return Err(ThemeError::InvalidPluginContribution(format!(
                "plugin.json 含有未知插件类型：{s}"
            )));
        }
        if !types.iter().any(|t| t == s) {
            types.push(s.to_string());
        }
    }

    let main = obj
        .get("main")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let has_binary = obj
        .get("binary")
        .and_then(|v| v.as_object())
        .is_some_and(|b| !b.is_empty());
    if types.len() == 1 && types[0] == "theme" && (main.is_some() || has_binary) {
        return Err(ThemeError::InvalidPluginContribution(
            "纯 theme 插件只能通过 contributes.themes 声明，不能包含 main 或 binary".into(),
        ));
    }

    let raw_perms = obj
        .get("permissions")
        .and_then(|v| v.as_array())
        .ok_or_else(|| {
            ThemeError::InvalidPluginContribution("plugin.json 字段 permissions 必须是数组".into())
        })?;
    let mut permissions = Vec::new();
    for item in raw_perms {
        let s = item.as_str().ok_or_else(|| {
            ThemeError::InvalidPluginContribution("permissions 元素必须是字符串".into())
        })?;
        if !PLUGIN_PERMISSIONS.contains(&s) {
            return Err(ThemeError::InvalidPluginContribution(format!(
                "plugin.json 含有未知权限声明：{s}"
            )));
        }
        if !permissions.iter().any(|p| p == s) {
            permissions.push(s.to_string());
        }
    }

    if let Some(themes_arr) = obj
        .get("contributes")
        .and_then(|c| c.get("themes"))
        .and_then(|t| t.as_array())
    {
        for contrib in themes_arr {
            if let Some(structured) = contrib.get("structured").and_then(|s| s.as_object()) {
                let sv = structured
                    .get("schemaVersion")
                    .and_then(|v| v.as_u64())
                    .map(|v| v as u32);
                match sv {
                    Some(1) => {}
                    Some(2) if api_version >= 2 => {}
                    Some(2) => {
                        return Err(ThemeError::InvalidPluginContribution(
                            "structured schemaVersion 2 需要 plugin.json apiVersion 2".into(),
                        ));
                    }
                    Some(3) if api_version >= 3 => {}
                    Some(3) => {
                        return Err(ThemeError::InvalidPluginContribution(
                            "structured schemaVersion 3 需要 plugin.json apiVersion 3".into(),
                        ));
                    }
                    _ => {
                        return Err(ThemeError::InvalidPluginContribution(
                            "theme contribution structured schemaVersion must be 1, 2, or 3".into(),
                        ));
                    }
                }
                if structured.get("layout").is_some_and(|l| !l.is_null()) {
                    if sv != Some(3) {
                        return Err(ThemeError::InvalidPluginContribution(
                            "theme contribution layout requires structured schemaVersion 3".into(),
                        ));
                    }
                    if !structured.get("layout").is_some_and(|l| l.is_object()) {
                        return Err(ThemeError::InvalidPluginContribution(
                            "theme contribution layout must be an object".into(),
                        ));
                    }
                }
            }
        }
    }

    Ok(PluginManifestSummary {
        id,
        name: require_str("name")?,
        version,
        description: require_str("description")?,
        author: require_str("author")?,
        license: require_str("license")?,
        r#type: types,
        api_version,
        engines_twilight_echo: engines_te,
        permissions,
        main,
    })
}

pub(crate) fn normalize_theme_contribution_json(
    api_version: u32,
    plugin_types: &[String],
    raw: &serde_json::Value,
) -> ThemeResult<ParsedTepThemeContribution> {
    if !plugin_types.iter().any(|t| t == "theme") {
        return Err(ThemeError::InvalidPluginContribution(
            "只有 theme 类型插件可以注册主题".into(),
        ));
    }
    let obj = raw
        .as_object()
        .ok_or_else(|| ThemeError::InvalidPluginContribution("主题注册信息必须是对象".into()))?;
    let id = obj
        .get("id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| is_contribution_id(s))
        .ok_or_else(|| ThemeError::InvalidPluginContribution("扩展 id 必须是小写标识符".into()))?
        .to_string();
    let name: String = obj
        .get("name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ThemeError::InvalidPluginContribution("主题名称必填".into()))?
        .chars()
        .take(120)
        .collect();
    let description = obj
        .get("description")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string());

    let variables = obj.get("variables").and_then(|v| v.as_object()).map(|map| {
        let mut out = IndexMap::new();
        for (k, val) in map {
            if !is_safe_te_css_var_name(k) {
                continue;
            }
            if let Some(s) = val.as_str() {
                let trimmed = s.trim();
                if !trimmed.is_empty() && !has_unsafe_css_value_constructs(trimmed) {
                    out.insert(k.clone(), trimmed.chars().take(240).collect());
                }
            }
        }
        out
    });

    let stylesheet_path = match obj
        .get("stylesheet")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(rel) => Some(normalize_safe_relative_package_path(rel)?),
        None => None,
    };

    let structured_raw = obj.get("structured");
    if let Some(sv) = structured_raw
        .and_then(|s| s.get("schemaVersion"))
        .and_then(|v| v.as_u64())
    {
        if sv == STRUCTURED_PLUGIN_THEME_MODE_SCHEMA_VERSION as u64 && api_version < 2 {
            return Err(ThemeError::InvalidPluginContribution(
                "structured schemaVersion 2 需要 plugin.json apiVersion 2".into(),
            ));
        }
        if sv == STRUCTURED_PLUGIN_THEME_SCHEMA_VERSION as u64
            && api_version < STRUCTURED_PLUGIN_THEME_SCHEMA_VERSION
        {
            return Err(ThemeError::InvalidPluginContribution(
                "structured schemaVersion 3 requires plugin.json apiVersion 3".into(),
            ));
        }
    }

    let structured = structured_raw.and_then(normalize_structured_plugin_theme_json);
    let compatibility_notes = collect_contribution_compat_notes(structured_raw);
    if variables.is_none() && stylesheet_path.is_none() && structured.is_none() {
        return Err(ThemeError::InvalidPluginContribution(
            "主题必须声明 variables、stylesheet 或 structured".into(),
        ));
    }

    Ok(ParsedTepThemeContribution {
        id,
        name,
        description,
        variables,
        stylesheet_path,
        stylesheet_css: None,
        extracted_css: None,
        structured,
        editor: obj.get("editor").and_then(normalize_theme_editor_json),
        compatibility_notes,
    })
}

fn collect_contribution_compat_notes(raw: Option<&serde_json::Value>) -> Vec<String> {
    let Some(obj) = raw.and_then(|v| v.as_object()) else {
        return Vec::new();
    };
    let Some(sv) = obj.get("schemaVersion").and_then(|v| v.as_u64()) else {
        return Vec::new();
    };
    if sv == 1 {
        return if obj.get("modes").is_some_and(|m| m.is_object()) {
            vec!["structured schemaVersion 1 不支持 modes，已忽略该字段".into()]
        } else {
            Vec::new()
        };
    }
    if sv != STRUCTURED_PLUGIN_THEME_MODE_SCHEMA_VERSION as u64
        && sv != STRUCTURED_PLUGIN_THEME_SCHEMA_VERSION as u64
    {
        return vec![format!("不支持 structured schemaVersion {sv}，已忽略")];
    }
    let mut notes = Vec::new();
    if let Some(modes) = obj.get("modes") {
        for id in find_unsupported_theme_mode_ids(modes) {
            notes.push(format!("主题 mode {id} 不受当前宿主支持，已忽略"));
        }
    }
    if sv == STRUCTURED_PLUGIN_THEME_SCHEMA_VERSION as u64 {
        if let Some(layout) = obj.get("layout").filter(|l| !l.is_null()) {
            for field in find_invalid_theme_shell_layout_fields(layout) {
                notes.push(format!(
                    "Theme layout {field} is not supported by this host and was ignored"
                ));
            }
        }
    }
    notes
}

fn validate_declared_archive_assets(
    raw_declared: Option<&serde_json::Value>,
    entries: &IndexMap<String, Vec<u8>>,
) -> ThemeResult<Vec<ThemeAssetReference>> {
    let declared = raw_declared
        .and_then(|v| v.as_array())
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let asset_entries: Vec<(&String, &Vec<u8>)> = entries
        .iter()
        .filter(|(k, _)| k.starts_with("assets/"))
        .collect();
    let mut declared_paths = BTreeSet::new();
    let mut declared_ids = BTreeSet::new();
    let mut assets = Vec::new();

    for item in declared {
        let obj = item
            .as_object()
            .ok_or_else(|| ThemeError::InvalidAsset("主题资源声明无效".into()))?;
        let path = obj.get("path").and_then(|v| v.as_str()).unwrap_or("");
        let asset_type_str = obj.get("type").and_then(|v| v.as_str()).unwrap_or("");
        let id = obj.get("id").and_then(|v| v.as_str()).unwrap_or("");
        let ext = lowercase_extension(path);

        let asset_type = match asset_type_str {
            "image" if ext != ".woff2" => ThemeAssetType::Image,
            "font" if ext == ".woff2" => ThemeAssetType::Font,
            _ => {
                return Err(ThemeError::InvalidAsset(
                    "主题资源声明与包内容不一致".into(),
                ));
            }
        };
        if !is_valid_asset_id(id)
            || !path.starts_with("assets/")
            || !entries.contains_key(path)
            || !declared_paths.insert(path.to_string())
            || !declared_ids.insert(id.to_string())
        {
            return Err(ThemeError::InvalidAsset(
                "主题资源声明与包内容不一致".into(),
            ));
        }
        assets.push(ThemeAssetReference {
            id: id.to_string(),
            path: path["assets/".len()..].to_string(),
            r#type: asset_type,
        });
    }

    if declared_paths.len() != asset_entries.len() {
        return Err(ThemeError::InvalidAsset("主题包包含未声明的资源".into()));
    }
    for (path, data) in asset_entries {
        let ext = lowercase_extension(path);
        if !is_valid_asset_magic_bytes(data, &ext) {
            return Err(ThemeError::InvalidAsset(format!(
                "主题资源内容与扩展名不匹配: {path}"
            )));
        }
    }

    let val = serde_json::to_value(&assets)?;
    Ok(normalize_theme_assets_json(Some(&val)))
}

fn write_stored_zip_from_entries(entries: &[(&str, Vec<u8>)]) -> ThemeResult<Vec<u8>> {
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut writer = ZipWriter::new(&mut cursor);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        for (name, data) in entries {
            writer.start_file(*name, opts)?;
            writer.write_all(data)?;
        }
        writer.finish()?;
    }
    Ok(cursor.into_inner())
}

fn parse_json_with_depth_limit(bytes: &[u8], max_depth: usize) -> ThemeResult<serde_json::Value> {
    let value: serde_json::Value = serde_json::from_slice(bytes)?;
    check_json_depth(&value, 0, max_depth)?;
    Ok(value)
}

fn check_json_depth(value: &serde_json::Value, depth: usize, max_depth: usize) -> ThemeResult<()> {
    if depth > max_depth {
        return Err(ThemeError::ArchiveSecurity(
            "JSON 嵌套深度超过安全上限".into(),
        ));
    }
    match value {
        serde_json::Value::Array(arr) => {
            for item in arr {
                check_json_depth(item, depth + 1, max_depth)?;
            }
        }
        serde_json::Value::Object(obj) => {
            for v in obj.values() {
                check_json_depth(v, depth + 1, max_depth)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn normalize_zip_entry_name(raw: &str) -> String {
    raw.trim_start_matches("./").to_string()
}

fn normalize_safe_relative_package_path(raw: &str) -> ThemeResult<String> {
    let slash = raw.replace('\\', "/");
    if slash.contains('\0')
        || slash.starts_with('/')
        || slash.starts_with('~')
        || has_windows_drive_prefix(&slash)
    {
        return Err(ThemeError::InvalidPluginContribution(
            "stylesheet 路径不能指向插件目录外".into(),
        ));
    }
    let mut stack = Vec::new();
    for seg in slash.split('/') {
        match seg {
            "" | "." => continue,
            ".." => {
                if stack.pop().is_none() {
                    return Err(ThemeError::InvalidPluginContribution(
                        "stylesheet 路径不能逃逸插件目录".into(),
                    ));
                }
            }
            s => stack.push(s),
        }
    }
    if stack.is_empty() {
        return Err(ThemeError::InvalidPluginContribution(
            "stylesheet 路径不能为空".into(),
        ));
    }
    Ok(stack.join("/"))
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

fn has_windows_drive_prefix(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

fn is_plugin_reverse_domain_id(id: &str) -> bool {
    let segments: Vec<&str> = id.split('.').collect();
    if segments.len() < 2 {
        return false;
    }
    segments.iter().all(|seg| {
        let sub: Vec<&str> = seg.split('-').collect();
        !sub.is_empty()
            && sub.iter().all(|part| {
                !part.is_empty()
                    && part
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            })
    })
}

fn is_contribution_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    !bytes.is_empty()
        && bytes[0].is_ascii_lowercase()
        && bytes[1..].iter().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_' | b'.')
        })
}

fn is_safe_te_css_var_name(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("--te-") else {
        return false;
    };
    !rest.is_empty()
        && rest
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

fn is_semver(version: &str) -> bool {
    let core = version.split(['-', '+']).next().unwrap_or(version);
    let parts: Vec<&str> = core.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

fn read_u16_le(buf: &[u8], offset: usize) -> Option<u16> {
    let slice: [u8; 2] = buf.get(offset..offset + 2)?.try_into().ok()?;
    Some(u16::from_le_bytes(slice))
}

fn read_u32_le(buf: &[u8], offset: usize) -> Option<u32> {
    let slice: [u8; 4] = buf.get(offset..offset + 4)?.try_into().ok()?;
    Some(u32::from_le_bytes(slice))
}
