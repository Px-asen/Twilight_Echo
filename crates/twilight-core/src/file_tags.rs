//! File tags use a captured selection, rollback journal and the scanner's maintenance lane.
use crate::{AppCore, CoreError, CoreResult, maintenance};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use twilight_db::file_tags::{self, Selection};
use twilight_media::tag_writer::{
    TagCoverUpdate, TagFieldUpdate, TagOperationStatus, TagWriteInput, TagWriteItem,
};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Patch {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub track: String,
    pub disc: String,
    pub year: String,
    pub genre: String,
    pub cover: Option<(String, Vec<u8>)>,
}
/// Display fallbacks the scanner stores for files without these tags. They are not file values.
const SCANNER_PLACEHOLDERS: [&str; 2] = ["Unknown Album", "Unknown Artist"];
impl Patch {
    /// The editable values one captured file carries. Scanner placeholders stay blank so an
    /// untouched field can never write "Unknown Album" into a file that has no album.
    pub fn from_file(before: &serde_json::Value) -> Self {
        let value = |key: &str| {
            let text = before[key].as_str().unwrap_or("");
            if SCANNER_PLACEHOLDERS.contains(&text.trim()) {
                String::new()
            } else {
                text.to_owned()
            }
        };
        Self {
            title: value("title"),
            artist: value("artist"),
            album: value("album"),
            album_artist: value("albumArtist"),
            genre: value("genre"),
            ..Default::default()
        }
    }
    /// Only fields that differ from the prefilled `original` are written; the rest keep
    /// whatever each tag in the file already holds.
    pub fn changes_from(&self, original: &Patch) -> Patch {
        let changed = |now: &String, was: &String| {
            if now.trim() == was.trim() {
                String::new()
            } else {
                now.clone()
            }
        };
        Patch {
            title: changed(&self.title, &original.title),
            artist: changed(&self.artist, &original.artist),
            album: changed(&self.album, &original.album),
            album_artist: changed(&self.album_artist, &original.album_artist),
            track: changed(&self.track, &original.track),
            disc: changed(&self.disc, &original.disc),
            year: changed(&self.year, &original.year),
            genre: changed(&self.genre, &original.genre),
            cover: self.cover.clone(),
        }
    }
    pub fn values(&self) -> Vec<(&'static str, String)> {
        self.values_for(crate::i18n::AppLocale::ZhCn)
    }
    pub fn values_for(&self, locale: crate::i18n::AppLocale) -> Vec<(&'static str, String)> {
        let mut result = vec![];
        for (name, value) in [
            (crate::i18n::pick(locale, "标题", "Title"), &self.title),
            (crate::i18n::pick(locale, "歌手", "Artist"), &self.artist),
            (crate::i18n::pick(locale, "专辑", "Album"), &self.album),
            (
                crate::i18n::pick(locale, "专辑歌手", "Album Artist"),
                &self.album_artist,
            ),
            (crate::i18n::pick(locale, "流派", "Genre"), &self.genre),
        ] {
            if !value.trim().is_empty() {
                result.push((name, value.trim().to_owned()))
            }
        }
        for (name, value) in [
            (crate::i18n::pick(locale, "曲目号", "Track #"), &self.track),
            (crate::i18n::pick(locale, "碟号", "Disc #"), &self.disc),
            (crate::i18n::pick(locale, "年份", "Year"), &self.year),
        ] {
            if let Ok(n) = value.trim().parse::<u32>()
                && n > 0
            {
                result.push((name, n.to_string()))
            }
        }
        if let Some((name, _)) = &self.cover {
            result.push((crate::i18n::pick(locale, "封面", "Cover"), name.clone()))
        }
        result
    }
    pub fn tags(&self) -> CoreResult<TagWriteInput> {
        self.tags_for(crate::i18n::AppLocale::ZhCn)
    }
    pub fn tags_for(&self, locale: crate::i18n::AppLocale) -> CoreResult<TagWriteInput> {
        if [
            &self.title,
            &self.artist,
            &self.album,
            &self.album_artist,
            &self.genre,
        ]
        .iter()
        .any(|v| v.encode_utf16().count() > 1024)
        {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "标签文本不能超过 1024 个字符",
                "Tag text cannot exceed 1024 characters",
            )));
        }
        if [&self.track, &self.disc, &self.year].iter().any(|v| {
            !v.trim().is_empty()
                && !v
                    .trim()
                    .parse::<u32>()
                    .is_ok_and(|n| (1..=9999).contains(&n))
        }) {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "曲目号、碟号与年份应为 1 至 9999 的整数",
                "Track, disc, and year must be integers between 1 and 9999",
            )));
        }
        let one = |v: &str| {
            if v.trim().is_empty() {
                TagFieldUpdate::Keep
            } else {
                TagFieldUpdate::Set(v.trim().to_owned())
            }
        };
        let many = |v: &str| {
            if v.trim().is_empty() {
                TagFieldUpdate::Keep
            } else {
                TagFieldUpdate::Set(vec![v.trim().to_owned()])
            }
        };
        let number = |v: &str| {
            v.trim()
                .parse::<u32>()
                .ok()
                .filter(|v| *v > 0)
                .map_or(TagFieldUpdate::Keep, TagFieldUpdate::Set)
        };
        let cover = if let Some((name, bytes)) = &self.cover {
            let mime = if name.to_lowercase().ends_with(".png") {
                "image/png"
            } else {
                "image/jpeg"
            };
            twilight_media::tag_writer::validate_cover_image(bytes, Some(mime))
                .map_err(|e| CoreError::invalid_arg(e.to_string()))?;
            TagCoverUpdate::Replace {
                data: bytes.clone(),
                mime_type: Some(mime.into()),
            }
        } else {
            TagCoverUpdate::Keep
        };
        Ok(TagWriteInput {
            title: one(&self.title),
            artists: many(&self.artist),
            album: one(&self.album),
            album_artists: many(&self.album_artist),
            track_number: number(&self.track),
            disc_number: number(&self.disc),
            year: number(&self.year),
            genres: many(&self.genre),
            cover,
            ..Default::default()
        })
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ResultRow {
    pub id: Option<String>,
    pub name: String,
    pub path: String,
    pub status: String,
    pub message: String,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Receipt {
    pub rows: Vec<ResultRow>,
    pub warning: String,
}
fn status(s: TagOperationStatus) -> &'static str {
    match s {
        TagOperationStatus::Success => "success",
        TagOperationStatus::Failed => "failed",
        TagOperationStatus::RolledBack => "rolledBack",
        TagOperationStatus::NotAttempted => "notAttempted",
    }
}
/// Keep the configured library spelling alongside the canonical I/O root. On Windows,
/// canonicalize() returns a verbatim path; using it as a scan root would reindex the
/// same file under a second identity (and lose links from existing playlists).
fn managed_roots(core: &AppCore) -> Vec<(PathBuf, PathBuf)> {
    let settings = core.settings().snapshot();
    let mut roots = settings
        .library_folders
        .iter()
        .map(PathBuf::from)
        .filter_map(|spelling| Some((spelling.canonicalize().ok()?, spelling)))
        .filter(|(canonical, _)| canonical.is_dir())
        .collect::<Vec<_>>();
    let cache_spelling = Path::new(&settings.music_cache_path);
    if let Ok(cache) = cache_spelling.canonicalize() {
        for name in [
            "renderer-cache",
            "audio-engine-cache",
            "ncm-cache",
            "network-cache",
            "cover-cache",
        ] {
            let spelling = cache_spelling.join(name);
            if let Ok(dir) = spelling.canonicalize()
                && dir.is_dir()
                && dir.starts_with(&cache)
            {
                roots.push((dir, spelling));
            }
        }
    }
    roots.sort_by_key(|(root, _)| std::cmp::Reverse(root.components().count()));
    roots
}
fn resync(core: &AppCore, paths: &[PathBuf]) {
    let roots = managed_roots(core);
    let catalog = paths
        .iter()
        .filter_map(|path| {
            roots.iter().find_map(|(root, spelling)| {
                path.strip_prefix(root)
                    .ok()
                    .map(|relative| spelling.join(relative))
            })
        })
        .collect::<Vec<_>>();
    maintenance::resync_modified_tag_paths(core, &catalog);
}
fn authorize(core: &AppCore, paths: &[PathBuf]) -> CoreResult<Vec<PathBuf>> {
    let locale = core.resolved_locale();
    let roots = managed_roots(core);
    paths
        .iter()
        .map(|raw| {
            if !raw.is_absolute() || !crate::scanner::is_supported_audio_path(raw) {
                return Err(CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "不是本地音频文件",
                    "Not a local audio file",
                )));
            }
            let path = raw.canonicalize().map_err(CoreError::from)?;
            if !path.is_file()
                || !crate::scanner::is_supported_audio_path(&path)
                || !roots.iter().any(|(root, _)| path.starts_with(root))
            {
                return Err(CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "选中的音频文件不在当前音乐库目录中",
                    "Selected audio file is not in any current music library folder",
                )));
            }
            Ok(path)
        })
        .collect()
}
pub fn restore(core: Arc<AppCore>) -> CoreResult<Receipt> {
    let worker = core.clone();
    let ((result, paths), warning) = core.scan_service().maintain_files(move || {
        let mut paths = vec![];
        let result = (|| -> CoreResult<_> {
            let Some(journal) = maintenance::inspect_tag_write_journal(&worker)? else {
                return Ok(vec![]);
            };
            paths = authorize(&worker, &journal.written_paths)?;
            release_files(&worker, &paths)?;
            maintenance::restore_tags_from_backup(&worker, &paths)
        })();
        (result, paths)
    })?;
    resync(&core, &paths);
    let rows = result?
        .into_iter()
        .map(|r| ResultRow {
            id: None,
            name: r
                .file_path
                .file_name()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
            path: r.file_path.to_string_lossy().into_owned(),
            // The shared writer calls a successful backup copy "rolled back";
            // this explicit restore command reports that requested operation as success.
            status: if r.status == TagOperationStatus::RolledBack {
                "success"
            } else {
                status(r.status)
            }
            .into(),
            message: r.message.unwrap_or_default(),
        })
        .collect();
    Ok(Receipt {
        rows,
        warning: warning.unwrap_or_default(),
    })
}
fn release_files(core: &AppCore, paths: &[PathBuf]) -> CoreResult<()> {
    let matches = |raw: &str| {
        let norm = twilight_db::identity::normalize_portable_library_path(raw);
        paths.iter().any(|p| {
            twilight_db::identity::normalize_portable_library_path(&p.to_string_lossy())
                .eq_ignore_ascii_case(&norm)
        })
    };
    let current = core
        .playback()
        .snapshot()
        .window
        .and_then(|w| w.current)
        .and_then(|c| c.track)
        .is_some_and(|t| t.source == "local" && matches(&t.portable_path));
    let held = core.playback().native().is_some_and(|n| {
        n.engine.playback_info().is_ok_and(|i| {
            matches(&i.source) || i.upcoming_track.is_some_and(|q| matches(&q.source))
        }) || n
            .engine
            .upcoming_track_json()
            .ok()
            .and_then(|j| serde_json::from_str::<tae::types::QueueItem>(&j).ok())
            .is_some_and(|q| matches(&q.source))
    });
    if current || held {
        core.playback().stop()?;
    }
    Ok(())
}
/// The only write path for the new editor. Failed files never fall back to patching SQLite.
pub fn write(core: Arc<AppCore>, selection: Selection, patch: Patch) -> CoreResult<Receipt> {
    let locale = core.resolved_locale();
    if selection.files.is_empty() {
        return Err(CoreError::invalid_arg(crate::i18n::pick(
            locale,
            "请选择至少一个本地文件",
            "Please select at least one local file",
        )));
    }
    if patch.values_for(locale).is_empty() {
        return Err(CoreError::invalid_arg(crate::i18n::pick(
            locale,
            "请填写需要修改的字段",
            "Please enter at least one field to update",
        )));
    }
    let input = patch.tags_for(locale)?;
    let worker = core.clone();
    let captured = selection.clone();
    let ((result, reindex), warning) = core.scan_service().maintain_files(move || {
        let mut reindex = vec![];
        let result = (|| -> CoreResult<_> {
            if let Some(journal) = maintenance::inspect_tag_write_journal(&worker)?
                && journal.interrupted
            {
                let recovery_paths = authorize(&worker, &journal.written_paths)?;
                release_files(&worker, &recovery_paths)?;
                reindex.extend(recovery_paths);
                if let Some(recovery) = maintenance::restore_tag_journal(&worker)?
                    && recovery
                        .results
                        .iter()
                        .any(|r| matches!(r.status, TagOperationStatus::Failed))
                {
                    return Err(CoreError::invalid_arg(crate::i18n::pick(
                        locale,
                        "上次中断的标签写入尚未完全恢复，请先从恢复日志还原",
                        "Previous interrupted tag write has not fully recovered; restore from the recovery journal first",
                    )));
                }
            }
            file_tags::validate(worker.db(), &captured)?;
            let paths = authorize(
                &worker,
                &captured
                    .files
                    .iter()
                    .map(|f| PathBuf::from(&f.path))
                    .collect::<Vec<_>>(),
            )?;
            release_files(&worker, &paths)?;
            file_tags::validate(worker.db(), &captured)?;
            reindex.extend(paths.iter().cloned());
            let items = paths
                .iter()
                .map(|p| TagWriteItem {
                    file_path: p.clone(),
                    tags: input.clone(),
                })
                .collect::<Vec<_>>();
            maintenance::batch_write_tags(&worker, &items)
        })();
        (result, reindex)
    })?;
    // Reindex after the maintenance lane releases its scan lock, including rollback/error paths.
    resync(&core, &reindex);
    let batch = result?;
    let mut receipt = Receipt {
        warning: warning.unwrap_or_default(),
        ..Default::default()
    };
    for result in batch.results {
        let path = result.file_path.to_string_lossy().into_owned();
        let id = selection
            .files
            .iter()
            .find(|f| Path::new(&f.path).canonicalize().ok().as_ref() == Some(&result.file_path))
            .map(|f| f.id.clone());
        receipt.rows.push(ResultRow {
            id,
            name: result
                .file_path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.clone()),
            path,
            status: status(result.status).into(),
            message: result.message.unwrap_or_default(),
        });
    }
    Ok(receipt)
}
