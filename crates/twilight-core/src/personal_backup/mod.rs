//! Portable file selection and restart-time redo. No restore mutation is possible from a
//! preview, and an interrupted cross-store commit cannot start the live owners mid-replay.
use crate::{CoreError, CoreResult};
pub use db::{DOMAINS, LIMIT, Mapping, Options, Preview};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
};
use twilight_db::{TwilightDb, personal_backup as db};
use uuid::Uuid;
mod files;
const PENDING: &str = "gpui-personal-restore.pending.json";
const REVIEW: &str = "gpui-personal-restore.review.json";
const JOURNAL_LIMIT: usize = LIMIT + 2 * 1024 * 1024;
pub fn read_json(path: &Path, limit: usize) -> CoreResult<Value> {
    read_json_for(path, limit, crate::i18n::AppLocale::ZhCn)
}
pub fn read_json_for(
    path: &Path,
    limit: usize,
    locale: crate::i18n::AppLocale,
) -> CoreResult<Value> {
    let f = File::open(path)?;
    if f.metadata()?.len() > limit as u64 {
        return Err(CoreError::invalid_arg(crate::i18n::pick(
            locale,
            "个人数据超出容量上限，未读取",
            "Personal data exceeds size limit; not read",
        )));
    }
    let mut bytes = vec![];
    f.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(CoreError::invalid_arg(crate::i18n::pick(
            locale,
            "个人数据超出容量上限，未截断读取",
            "Personal data exceeds size limit; refused truncated read",
        )));
    }
    serde_json::from_slice(&bytes).map_err(CoreError::invalid_arg)
}
fn write_json(
    path: &Path,
    v: &Value,
    limit: usize,
    replace: bool,
    locale: crate::i18n::AppLocale,
) -> CoreResult<()> {
    let parent = path
        .parent()
        .ok_or_else(|| {
            CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "文件路径无效",
                "Invalid file path",
            ))
        })?;
    let data = serde_json::to_vec(v).map_err(CoreError::invalid_arg)?;
    if data.len() > limit {
        return Err(CoreError::invalid_arg(crate::i18n::pick(
            locale,
            "备份过大，请减少导出项目",
            "Backup is too large; select fewer items to export",
        )));
    }
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    tmp.write_all(&data)?;
    tmp.as_file().sync_all()?;
    if replace {
        tmp.persist(path)
    } else {
        tmp.persist_noclobber(path)
    }
    .map_err(|e| CoreError::Io(e.error))?;
    Ok(())
}
pub fn timestamp(db: &TwilightDb) -> CoreResult<String> {
    Ok(db.read(|c| {
        Ok(
            c.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%fZ','now')", [], |r| {
                r.get(0)
            })?,
        )
    })?)
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Request {
    version: u8,
    id: String,
    backup: Value,
    options: Options,
    receipt: Option<String>,
    authorized_roots: Vec<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Selection {
    pub id: String,
    pub preview: Preview,
    pub options: Options,
}
struct Selected {
    doc: Arc<Value>,
    selection: Selection,
    folders: Vec<String>,
    review: bool,
}
pub struct Service {
    root: PathBuf,
    db: TwilightDb,
    selected: Mutex<Option<Selected>>,
    locale: std::sync::atomic::AtomicU8,
}
impl Service {
    pub fn new(root: &Path, db: TwilightDb) -> Self {
        Self {
            root: root.into(),
            db,
            selected: Mutex::new(None),
            locale: std::sync::atomic::AtomicU8::new(crate::i18n::AppLocale::ZhCn.to_u8()),
        }
    }
    pub fn set_locale(&self, locale: crate::i18n::AppLocale) {
        self.locale
            .store(locale.to_u8(), std::sync::atomic::Ordering::Release);
    }
    fn locale(&self) -> crate::i18n::AppLocale {
        crate::i18n::AppLocale::from_u8(self.locale.load(std::sync::atomic::Ordering::Acquire))
    }
    pub fn review_available(&self) -> bool {
        self.root.join(REVIEW).is_file()
    }
    pub fn staged(&self) -> bool {
        self.root.join(PENDING).is_file()
    }
    pub fn cancel(&self) {
        self.selected.lock().take();
    }
    pub fn export(&self, path: &Path, domains: &[String]) -> CoreResult<()> {
        let locale = self.locale();
        let bytes = db::export(
            &self.db,
            domains,
            &files::read_for(&self.root, domains, locale)?,
            &timestamp(&self.db)?,
        )?;
        // Never overwrite a profile owner or a live control journal selected by mistake.
        if path
            .extension()
            .and_then(|s| s.to_str())
            .is_none_or(|s| !s.eq_ignore_ascii_case("json"))
        {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "请将备份保存为 JSON 文件",
                "Please save the backup as a JSON file",
            )));
        }
        if path.parent().and_then(|p| p.canonicalize().ok()) == self.root.canonicalize().ok()
            && path.file_name().and_then(|s| s.to_str()).is_some_and(|s| {
                matches!(
                    s.to_ascii_lowercase().as_str(),
                    "settings.json"
                        | "playback-session.json"
                        | "lyrics-management.json"
                        | "podcast-subscriptions.json"
                        | "radio-stations.json"
                        | "queue-workspace.json"
                        | PENDING
                        | REVIEW
                )
            })
        {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "不能覆盖播放器资料文件",
                "Cannot overwrite player profile files",
            )));
        }
        if path.try_exists()? && path.canonicalize()?.starts_with(self.root.canonicalize()?) {
            let existing = read_json_for(path, LIMIT, locale)?;
            if db::codec::contract("validate", &existing).is_err() {
                return Err(CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "不能将备份覆盖到播放器资料文件",
                    "Cannot overwrite player profile files with a backup",
                )));
            }
        }
        write_json(path, &bytes, LIMIT, true, locale)
    }
    pub fn select(&self, path: &Path) -> CoreResult<Selection> {
        self.cancel();
        let doc = read_json_for(path, LIMIT, self.locale())?;
        db::codec::contract("validate", &doc)?;
        self.select_doc(doc, false)
    }
    pub fn select_review(&self) -> CoreResult<Selection> {
        self.cancel();
        let r: Request = serde_json::from_value(read_json_for(
            &self.root.join(REVIEW),
            JOURNAL_LIMIT,
            self.locale(),
        )?)
        .map_err(CoreError::invalid_arg)?;
        self.select_doc(r.backup, true)
    }
    fn select_doc(&self, doc: Value, review: bool) -> CoreResult<Selection> {
        let options = Options::initial(&doc);
        let preview = db::preview(
            &self.db,
            &doc,
            &files::read_for(&self.root, &options.domains, self.locale())?,
            &options,
        )?;
        let selection = Selection {
            id: Uuid::new_v4().to_string(),
            preview,
            options,
        };
        *self.selected.lock() = Some(Selected {
            doc: Arc::new(doc),
            selection: selection.clone(),
            folders: vec![],
            review,
        });
        Ok(selection)
    }
    pub fn permit_folder(&self, id: &str, path: &Path) -> CoreResult<String> {
        let locale = self.locale();
        if !path.is_absolute() || !path.is_dir() {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "请选择已有的绝对目录",
                "Please select an existing absolute folder",
            )));
        }
        let mut selected = self.selected.lock();
        let s = selected
            .as_mut()
            .filter(|s| s.selection.id == id)
            .ok_or_else(|| {
                CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "请重新选择备份",
                    "Please select the backup again",
                ))
            })?;
        let path = path.to_string_lossy().to_string();
        if !s.folders.contains(&path) {
            s.folders.push(path.clone());
        }
        Ok(path)
    }
    pub fn repreview(&self, id: &str, options: Options) -> CoreResult<Selection> {
        let locale = self.locale();
        let mut lock = self.selected.lock();
        let s = lock
            .as_mut()
            .filter(|s| s.selection.id == id)
            .ok_or_else(|| {
                CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "请重新选择备份",
                    "Please select the backup again",
                ))
            })?;
        if options.mappings.iter().any(|m| !s.folders.contains(&m.to)) {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "请通过目录选择器确认新的映射位置",
                "Please confirm the new mapped location via the folder picker",
            )));
        }
        let preview = db::preview(
            &self.db,
            &s.doc,
            &files::read_for(&self.root, &options.domains, locale)?,
            &options,
        )?;
        s.selection = Selection {
            id: id.into(),
            preview,
            options,
        };
        Ok(s.selection.clone())
    }
    pub fn stage(&self, id: &str, options: &Options) -> CoreResult<()> {
        let locale = self.locale();
        let mut lock = self.selected.lock();
        let selected = lock
            .as_ref()
            .filter(|s| s.selection.id == id)
            .ok_or_else(|| {
                CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "请重新选择并预览备份文件",
                    "Please re-select and preview the backup file",
                ))
            })?;
        if selected.doc["version"] == 2 && &selected.selection.options != options {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "选择已变化，请更新预览后再确认",
                "Selection changed; update preview before confirming",
            )));
        }
        if selected.selection.preview.conflict && options.domains.iter().any(|d| d == "music") {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "音乐整理存在引用冲突，请先核对",
                "Music organization has reference conflicts; please check first",
            )));
        }
        if options.domains.is_empty()
            || options
                .mappings
                .iter()
                .any(|m| !selected.folders.contains(&m.to))
        {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "请选择有效的恢复项目和映射目录",
                "Please select valid items to restore and mapped folders",
            )));
        }
        // Validate changed v1 options as well. It does not require a second preview.
        if &selected.selection.options != options {
            db::preview(
                &self.db,
                &selected.doc,
                &files::read_for(&self.root, &options.domains, locale)?,
                options,
            )?;
        }
        db::check_receipt(
            &self.db,
            &selected.doc,
            options,
            selected.selection.preview.receipt.as_deref(),
        )?;
        let req = json!({"version":1,"id":id,"backup":selected.doc.as_ref(),"options":options,"receipt":selected.selection.preview.receipt,"authorizedRoots":selected.folders});
        write_json(&self.root.join(PENDING), &req, JOURNAL_LIMIT, false, locale)?;
        if selected.review && self.root.join(REVIEW).try_exists()? {
            fs::remove_file(self.root.join(REVIEW))?;
        }
        lock.take();
        Ok(())
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Startup {
    NoRequest,
    Restored,
    Review,
}
pub fn apply_on_startup(root: &Path, db: &TwilightDb) -> CoreResult<Startup> {
    apply_on_startup_for(root, db, crate::i18n::AppLocale::ZhCn)
}
pub fn apply_on_startup_for(
    root: &Path,
    db: &TwilightDb,
    locale: crate::i18n::AppLocale,
) -> CoreResult<Startup> {
    let pending = root.join(PENDING);
    if !pending.try_exists()? {
        return Ok(Startup::NoRequest);
    }
    let req: Request = serde_json::from_value(read_json_for(&pending, JOURNAL_LIMIT, locale)?)
        .map_err(CoreError::invalid_arg)?;
    if req.version != 1 {
        return Err(CoreError::invalid_arg(crate::i18n::pick(
            locale,
            "不支持的待恢复请求版本",
            "Unsupported pending restore request version",
        )));
    }
    let prepared = if let Some(writes) = db::prepared(db, &req.id)? {
        writes
    } else {
        let now = timestamp(db)?;
        let current = files::read_for(root, &req.options.domains, locale)?;
        db::codec::contract("validate", &req.backup)?;
        files::snapshot(root, db, &req.id, &req.options, locale)?;
        match db::apply_checked(
            db,
            &req.id,
            &req.backup,
            &current,
            &req.options,
            req.receipt.as_deref(),
            &req.authorized_roots,
            |out| {
                files::prepare_for(out, root, &now, locale)
                    .map_err(|e| twilight_db::DbError::invalid_arg(e.to_string()))
            },
        ) {
            Ok(p) => p,
            Err(e) if e.to_string().contains("RESTORE_REVIEW:") => {
                let review = root.join(REVIEW);
                fs::rename(&pending, review)?;
                return Ok(Startup::Review);
            }
            Err(e) => return Err(e.into()),
        }
    };
    files::publish(root, &prepared.writes, locale)?;
    fs::remove_file(pending)?;
    db::finish_files(db, &req.id)?;
    Ok(Startup::Restored)
}

pub fn has_review(root: &Path) -> bool {
    root.join(REVIEW).is_file()
}
pub fn has_pending(root: &Path) -> bool {
    root.join(PENDING).is_file()
}
