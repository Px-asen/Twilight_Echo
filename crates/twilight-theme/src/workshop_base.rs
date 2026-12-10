//! Portable snapshots of an installed theme's current files, shared with the editor.
use crate::{
    ThemeEditorControlType, WorkshopBase,
    error::{ThemeError, ThemeResult},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use indexmap::IndexMap;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

fn invalid(message: &str) -> ThemeError {
    ThemeError::InvalidWorkshopProject(message.into())
}
fn inside(root: &Path, path: &Path) -> ThemeResult<PathBuf> {
    let path = fs::canonicalize(path)?;
    if !path.starts_with(root) {
        return Err(invalid("主题素材超出插件目录"));
    }
    Ok(path)
}
fn read(root: &Path, path: &Path, max: usize) -> ThemeResult<Vec<u8>> {
    let file = fs::File::open(inside(root, path)?)?;
    let mut bytes = Vec::new();
    file.take(max as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > max {
        return Err(invalid(&format!(
            "来源文件不能超过 {} MB",
            max / (1024 * 1024)
        )));
    }
    Ok(bytes)
}

/// The caller supplies the current enabled descriptor, never an editor cache.
pub fn snapshot(root: &Path, manifest: &Value, theme_id: &str) -> ThemeResult<WorkshopBase> {
    let root = fs::canonicalize(root)?;
    let types: Vec<String> = manifest["type"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect();
    let raw = manifest["contributes"]["themes"]
        .as_array()
        .and_then(|themes| themes.iter().find(|t| t["id"] == theme_id))
        .ok_or_else(|| invalid("请先启用来源主题插件"))?;
    let mut theme = crate::archive::normalize_theme_contribution_json(
        manifest["apiVersion"].as_u64().unwrap_or(1) as u32,
        &types,
        raw,
    )?;
    let css_path = theme.stylesheet_path.as_ref().map(|s| root.join(s));
    let folder = css_path.as_ref().and_then(|p| p.parent()).unwrap_or(&root);
    let css = css_path
        .as_ref()
        .map(|p| {
            read(&root, p, 64 * 1024 * 1024).and_then(|b| {
                String::from_utf8(b).map_err(|_| invalid("stylesheet 不是有效 UTF-8"))
            })
        })
        .transpose()?
        .unwrap_or_default();
    if css.to_ascii_lowercase().contains("@import") {
        return Err(invalid("请将主题 @import 合并为单一 stylesheet 后再导入"));
    }
    let css = embed(&root, folder, &css)?;
    let variables = theme
        .variables
        .take()
        .unwrap_or_default()
        .into_iter()
        .map(|(key, value)| Ok((key, embed(&root, folder, &value)?)))
        .collect::<ThemeResult<IndexMap<_, _>>>()?;
    if let Some(editor) = &mut theme.editor {
        let extracted = crate::extract_theme_css(&css);
        for control in &mut editor.controls {
            if control.r#type != ThemeEditorControlType::Image {
                continue;
            }
            if let Some(value) = control
                .variable
                .as_ref()
                .and_then(|v| extracted.custom_variables.get(v))
                .filter(|v| v.trim().starts_with("url("))
            {
                if control.defaults.pure_white == "none" {
                    control.defaults.pure_white = value.clone();
                }
                if control.defaults.dark == "none" {
                    control.defaults.dark = value.clone();
                }
            }
            control.defaults.pure_white = embed(&root, folder, &control.defaults.pure_white)?;
            control.defaults.dark = embed(&root, folder, &control.defaults.dark)?;
        }
    }
    let mut notices = IndexMap::new();
    for name in ["LICENSE", "THIRD_PARTY_NOTICES.md", "ATTRIBUTION.json"] {
        match read(&root, &root.join(name), 64 * 1024 * 1024) {
            Ok(bytes) => {
                notices.insert(
                    name.into(),
                    String::from_utf8(bytes).map_err(|_| invalid("来源许可文件不是有效 UTF-8"))?,
                );
            }
            Err(ThemeError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    let content = serde_json::to_vec(
        &serde_json::json!({"structured":theme.structured,"variables":variables,"editor":theme.editor}),
    )?;
    let mut digest = Sha256::new();
    digest.update(css.as_bytes());
    digest.update(content);
    let text = |key: &str| manifest[key].as_str().unwrap_or_default().to_string();
    Ok(WorkshopBase {
        plugin_id: Some(text("id")),
        theme_id: Some(theme.id),
        version: Some(text("version")),
        digest: Some(format!("{:x}", digest.finalize())),
        author: text("author"),
        license: text("license"),
        notices: Some(notices),
        css,
        variables,
        structured: theme.structured,
        editor: theme.editor,
    })
}

fn embed(root: &Path, folder: &Path, text: &str) -> ThemeResult<String> {
    let lower = text.to_ascii_lowercase();
    let mut output = String::new();
    let mut offset = 0;
    while let Some(start) = lower[offset..].find("url(").map(|i| offset + i) {
        output.push_str(&text[offset..start]);
        let begin = start + 4;
        let mut end = begin;
        let mut quote = None;
        let mut escaped = false;
        for (index, c) in text[begin..].char_indices() {
            if escaped {
                escaped = false;
                continue;
            }
            if c == '\\' {
                escaped = true;
                continue;
            }
            if let Some(q) = quote {
                if c == q {
                    quote = None;
                }
            } else if c == '\'' || c == '"' {
                quote = Some(c);
            } else if c == ')' {
                end = begin + index;
                break;
            }
        }
        if end == begin {
            return Err(invalid("来源主题包含无效 url()"));
        }
        let raw = text[begin..end].trim().trim_matches(['\'', '"']).trim();
        if raw.starts_with("data:") || raw.starts_with('#') {
            output.push_str(&text[start..=end]);
        } else {
            if raw.starts_with(['/', '\\']) || url::Url::parse(raw).is_ok() {
                return Err(invalid("独立主题需要使用包内素材，不能引用远程或绝对 URL"));
            }
            let base =
                url::Url::from_directory_path(folder).map_err(|_| invalid("来源主题目录无效"))?;
            let path = base
                .join(raw)
                .map_err(|_| invalid("来源主题素材路径无效"))?
                .to_file_path()
                .map_err(|_| invalid("来源主题素材路径无效"))?;
            let ext = path
                .extension()
                .and_then(|v| v.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            let mime = match ext.as_str() {
                "png" => "image/png",
                "jpg" | "jpeg" => "image/jpeg",
                "webp" => "image/webp",
                "woff2" => "font/woff2",
                _ => return Err(invalid("支持 PNG、JPEG、WebP 和 WOFF2")),
            };
            let bytes = read(root, &path, 20 * 1024 * 1024)?;
            output.push_str(&format!(
                "url('data:{mime};base64,{}')",
                STANDARD.encode(bytes)
            ));
        }
        offset = end + 1;
    }
    output.push_str(&text[offset..]);
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn workshop_base_snapshot_embeds_files_and_preserves_metadata() {
        let dir = std::env::temp_dir().join(format!("twilight-base-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let manifest = serde_json::json!({"id":"com.test.theme","type":["theme"],"apiVersion":3,"version":"1.1.0","author":"作者","license":"MIT","contributes":{"themes":[{"id":"base","name":"Base","stylesheet":"theme.css","editor":{"schemaVersion":1,"controls":[{"id":"image","label":"Image","group":"背景","type":"image","variable":"--image","defaults":{"pureWhite":"none","dark":"none"}}]}}]}});
        fs::write(dir.join("base.png"), [1u8, 2, 3]).unwrap();
        fs::write(dir.join("LICENSE"), "License").unwrap();
        fs::write(
            dir.join("theme.css"),
            ":root{--image:url('base.png')} .side-menu{background:#d8ece2}",
        )
        .unwrap();
        let base = snapshot(&dir, &manifest, "base").unwrap();
        assert!(base.css.contains("data:image/png;base64,AQID"));
        assert_eq!(base.license, "MIT");
        assert_eq!(base.notices.unwrap()["LICENSE"], "License");
        assert!(
            base.editor.unwrap().controls[0]
                .defaults
                .pure_white
                .contains("data:image/png")
        );
        for css in [
            "@import 'base.css';",
            ".x{background:url('https://example.invalid/a.png')}",
            ".x{background:url('../escape.png')}",
        ] {
            fs::write(dir.join("theme.css"), css).unwrap();
            assert!(snapshot(&dir, &manifest, "base").is_err());
        }
        fs::remove_dir_all(dir).unwrap();
    }
}
