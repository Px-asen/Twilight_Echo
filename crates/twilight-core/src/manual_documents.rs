//! Native OS selection → bounded document/bitmap → fenced playlist operation.
use super::*;
use std::{
    fs,
    io::{Read, Write},
    path::Path,
};
use twilight_db::{manual_documents as documents, personal_artwork::Bitmap, playlist_view};
fn bytes(path: &Path, max: u64, locale: crate::i18n::AppLocale) -> Result<Vec<u8>> {
    let f = fs::File::open(path).map_err(|e| e.to_string())?;
    let meta = f.metadata().map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.len() > max {
        return Err(match locale {
            crate::i18n::AppLocale::ZhCn => {
                format!("不是普通文件或超过 {} MiB 上限", max / (1 << 20))
            }
            crate::i18n::AppLocale::EnUs => {
                format!("Not a regular file or exceeds {} MiB limit", max / (1 << 20))
            }
        });
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    f.take(meta.len() + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 != meta.len() {
        return Err(
            crate::i18n::pick(
                locale,
                "所选文件已变化，请重新选择",
                "Selected file changed; please choose again",
            )
            .into(),
        );
    }
    Ok(bytes)
}
impl ExternalImports {
    pub async fn manual_import(&self, id: String, name: String, p: PathBuf) -> Result<String> {
        let locale = self.locale();
        let (filename, text) = tokio::task::spawn_blocking(move || {
            let data = bytes(&p, 8 << 20, locale)?;
            Ok::<_, String>((
                p.file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("")
                    .to_owned(),
                String::from_utf8_lossy(&data).into_owned(),
            ))
        })
        .await
        .map_err(|e| e.to_string())??;
        let dto = self
            .act("manual-read", json!({"text":text,"name":filename}))
            .await?;
        let r = self.runtime()?;
        let (added, missing) = tokio::task::spawn_blocking(move || {
            documents::import_document(r.app().db(), &id, &name, &dto)
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
        Ok(match locale {
            crate::i18n::AppLocale::ZhCn => format!(
                "已导入 {added} 首{}",
                if missing > 0 {
                    format!("，{missing} 首未匹配")
                } else {
                    String::new()
                }
            ),
            crate::i18n::AppLocale::EnUs => format!(
                "Imported {added} track(s){}",
                if missing > 0 {
                    format!(", {missing} unmatched")
                } else {
                    String::new()
                }
            ),
        })
    }
    pub async fn manual_export(&self, id: String, fmt: String, dest: PathBuf) -> Result<String> {
        let locale = self.locale();
        if !matches!(fmt.as_str(), "m3u" | "m3u8" | "pls") {
            return Err(
                crate::i18n::pick(locale, "不支持此导出格式", "Unsupported export format").into(),
            );
        }
        let r = self.runtime()?;
        let d = r.app().db().clone();
        let view = Arc::new(
            tokio::task::spawn_blocking(move || {
                playlist_view::open_playlist(&d, &id, &Default::default())
            })
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?,
        );
        let key = uuid::Uuid::new_v4().to_string();
        self.act("manual-export-begin", json!({"key":key,"format":fmt}))
            .await?;
        let result = async {
            for offset in (0..view.entry_ids.len()).step_by(200) {
                let v = view.clone();
                let d = r.app().db().clone();
                let rows =
                    tokio::task::spawn_blocking(move || documents::export_page(&d, &v, offset))
                        .await
                        .map_err(|e| e.to_string())?
                        .map_err(|e| e.to_string())?;
                self.act("manual-export-rows", json!({"key":key,"rows":rows}))
                    .await?;
            }
            let data = self.act("manual-export-end", json!({"key":key})).await?;
            let text = data
                .as_str()
                .ok_or_else(|| {
                    crate::i18n::pick(
                        locale,
                        "歌单导出结果无效",
                        "Invalid playlist export result",
                    )
                })?
                .to_owned();
            tokio::task::spawn_blocking(move || -> Result<()> {
                let dir = dest.parent().ok_or_else(|| {
                    crate::i18n::pick(locale, "无效的保存位置", "Invalid save location")
                })?;
                let mut temp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
                temp.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
                temp.flush().map_err(|e| e.to_string())?;
                temp.persist(&dest).map_err(|e| e.to_string())?;
                Ok(())
            })
            .await
            .map_err(|e| e.to_string())??;
            let fmt_upper = fmt.to_uppercase();
            Ok(match locale {
                crate::i18n::AppLocale::ZhCn => format!("已导出 {fmt_upper} 歌单"),
                crate::i18n::AppLocale::EnUs => format!("Exported {fmt_upper} playlist"),
            })
        }
        .await;
        if result.is_err() {
            let _ = self
                .act("manual-export-end", json!({"key":key,"cancel":true}))
                .await;
        }
        result
    }
    pub async fn manual_cover(&self, id: String, name: String, path: PathBuf) -> Result<String> {
        let r = self.runtime()?;
        let locale = r.app().resolved_locale();
        tokio::task::spawn_blocking(move || {
            let data = bytes(&path, 6 << 20, locale)?;
            let (ext, mime) = match path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase()
                .as_str()
            {
                "png" => ("png", "image/png"),
                "jpeg" | "jpg" | "jfif" => ("jpg", "image/jpeg"),
                "webp" => ("webp", "image/webp"),
                _ => {
                    return Err(crate::i18n::pick(
                        locale,
                        "封面必须是 PNG、JPEG 或 WebP 图片",
                        "Cover must be a PNG, JPEG, or WebP image",
                    )
                    .into());
                }
            };
            let bitmap = Bitmap::decode(&data, mime).map_err(str::to_owned)?;
            if u64::from(bitmap.width()) * u64::from(bitmap.height()) > 16_000_000 {
                return Err(crate::i18n::pick(
                    locale,
                    "封面超过 1600 万像素限制",
                    "Cover exceeds 16 megapixel limit",
                )
                .into());
            }
            let dir = &r.app().paths().cover_cache_dir;
            fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            let key = format!("playlist-{}.{ext}", uuid::Uuid::new_v4());
            let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
            tmp.write_all(&data).map_err(|e| e.to_string())?;
            let path = dir.join(&key);
            tmp.persist_noclobber(&path).map_err(|e| e.to_string())?;
            if let Err(e) =
                documents::set_cover(r.app().db(), &id, &name, &format!("cover://{key}"))
            {
                let _ = fs::remove_file(&path);
                return Err(e.to_string());
            }
            Ok(crate::i18n::pick(locale, "歌单封面已更新", "Playlist cover updated").into())
        })
        .await
        .map_err(|e| e.to_string())?
    }
}
