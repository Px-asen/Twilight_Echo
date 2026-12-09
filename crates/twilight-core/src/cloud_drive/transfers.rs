use super::*;
use parking_lot::Mutex;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tokio::sync::watch;
use twilight_plugins::ncm::cloud_panel_io as io;
use uuid::Uuid;

pub const EXTENSIONS: &[&str] = &[
    "mp3", "flac", "wav", "wave", "aac", "ogg", "wma", "m4a", "mp4", "aiff", "aif", "opus", "webm",
    "alac", "ape", "wv", "dsf", "dff", "mqa",
];
#[derive(Clone, Serialize)]
pub struct SelectedFile {
    pub handle: String,
    pub name: String,
    pub size: u64,
    pub format: String,
}
#[derive(Clone)]
struct Grant {
    file: SelectedFile,
    path: PathBuf,
    until: Instant,
}
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: String,
    pub upload: bool,
    pub target: String,
    pub file_name: String,
    pub stage: &'static str,
    pub bytes: u64,
    pub total: Option<u64>,
    pub message: String,
    pub error: Option<String>,
}
impl Task {
    pub fn active(&self) -> bool {
        !matches!(self.stage, "completed" | "cancelled" | "failed")
    }
    pub fn percent(&self) -> Option<u64> {
        self.total
            .filter(|&s| s > 0)
            .map(|s| self.bytes.saturating_mul(100).saturating_add(s / 2) / s)
            .map(|n| n.min(100))
    }
}
#[derive(Default, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub files: Vec<SelectedFile>,
    pub tasks: Vec<Task>,
    pub uploads_completed: u64,
}
struct Active {
    cancel: watch::Sender<bool>,
    resource: PathBuf,
}
#[derive(Default)]
struct State {
    scope: Option<Session>,
    files: Vec<Grant>,
    tasks: Vec<Task>,
    active: HashMap<String, Active>,
    completed: u64,
    locale: crate::i18n::AppLocale,
}
#[derive(Default)]
pub struct Board(Mutex<State>);
impl Board {
    pub fn set_locale(&self, locale: crate::i18n::AppLocale) {
        self.0.lock().locale = locale;
    }
    pub fn bind(&self, scope: Option<&Session>) {
        let mut s = self.0.lock();
        if s.scope.as_ref() != scope {
            for v in s.active.values() {
                v.cancel.send_replace(true);
            }
            let locale = s.locale;
            *s = State {
                scope: scope.cloned(),
                locale,
                ..State::default()
            };
        }
    }
    pub fn snapshot(&self) -> Snapshot {
        let s = self.0.lock();
        Snapshot {
            files: s.files.iter().map(|g| g.file.clone()).collect(),
            tasks: s.tasks.clone(),
            uploads_completed: s.completed,
        }
    }
    pub fn cancel(&self, id: &str) -> bool {
        let s = self.0.lock();
        if let Some(a) = s.active.get(id) {
            a.cancel.send_replace(true);
            true
        } else {
            false
        }
    }
    pub fn remove(&self, handle: &str) {
        let mut s = self.0.lock();
        if !s
            .tasks
            .iter()
            .any(|t| t.upload && t.target == handle && t.active())
        {
            s.files.retain(|g| g.file.handle != handle);
        }
    }
    pub fn select(&self, scope: &Session, paths: Vec<PathBuf>) -> CoreResult<()> {
        let locale = self.0.lock().locale;
        self.select_for(scope, paths, locale)
    }
    pub fn select_for(
        &self,
        scope: &Session,
        paths: Vec<PathBuf>,
        locale: crate::i18n::AppLocale,
    ) -> CoreResult<()> {
        self.set_locale(locale);
        if paths.len() > 20 {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "一次最多选择 20 个音频文件",
                "Select at most 20 audio files at a time",
            )));
        }
        let mut grants = Vec::new();
        for p in paths {
            let format = p
                .extension()
                .and_then(|v| v.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if !EXTENSIONS.contains(&format.as_str()) {
                continue;
            }
            let path = p.canonicalize()?;
            let m = path.metadata()?;
            if !m.is_file() || m.len() == 0 {
                continue;
            }
            let name = p
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            grants.push(Grant {
                path,
                file: SelectedFile {
                    handle: Uuid::new_v4().to_string(),
                    name,
                    size: m.len(),
                    format,
                },
                until: Instant::now() + Duration::from_secs(1800),
            });
        }
        let mut s = self.0.lock();
        check_scope(&s, scope)?;
        s.files.extend(grants);
        Ok(())
    }
    fn reserve(
        &self,
        scope: &Session,
        task: Task,
        resource: PathBuf,
    ) -> CoreResult<watch::Receiver<bool>> {
        let mut s = self.0.lock();
        check_scope(&s, scope)?;
        if s.tasks.iter().any(|t| {
            t.active()
                && t.upload == task.upload
                && (t.target == task.target
                    || s.active.get(&t.id).is_some_and(|a| a.resource == resource))
        }) {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    s.locale,
                    "该文件已有传输任务正在运行",
                    "A transfer task is already running for this file",
                )
                .into(),
            ));
        }
        let (tx, rx) = watch::channel(false);
        s.active.insert(
            task.id.clone(),
            Active {
                cancel: tx,
                resource,
            },
        );
        s.tasks.push(task);
        Ok(rx)
    }
    fn update(&self, id: &str, stage: &'static str, message: &str, bytes: u64, total: Option<u64>) {
        if let Some(t) = self
            .0
            .lock()
            .tasks
            .iter_mut()
            .find(|t| t.id == id && t.active())
        {
            t.stage = stage;
            t.message = message.into();
            t.bytes = bytes;
            t.total = total;
        }
    }
    fn progress(
        self: &Arc<Self>,
        id: &str,
        stage: &'static str,
        message: &'static str,
    ) -> io::Progress {
        let b = self.clone();
        let id = id.to_string();
        Arc::new(move |n, total| b.update(&id, stage, message, n, total))
    }
    fn finish(&self, id: &str, result: CoreResult<()>, cancelled: bool) {
        let mut s = self.0.lock();
        let locale = s.locale;
        s.active.remove(id);
        let Some(t) = s.tasks.iter_mut().find(|t| t.id == id) else {
            return;
        };
        match result {
            Ok(()) => {
                t.stage = "completed";
                t.message = if t.upload {
                    crate::i18n::pick(locale, "已上传到网易云云盘", "Uploaded to NetEase Cloud Drive")
                } else {
                    crate::i18n::pick(locale, "下载完成", "Download complete")
                }
                .into();
                if t.upload {
                    let target = t.target.clone();
                    s.files.retain(|g| g.file.handle != target);
                    s.completed += 1;
                }
            }
            Err(e) => {
                t.stage = if cancelled { "cancelled" } else { "failed" };
                t.message = if cancelled {
                    crate::i18n::pick(locale, "传输已取消", "Transfer cancelled")
                } else {
                    crate::i18n::pick(locale, "传输失败", "Transfer failed")
                }
                .into();
                t.error = Some(twilight_plugins::redact_sensitive_text(&e.to_string()));
            }
        }
        let mut drop_count = s
            .tasks
            .iter()
            .filter(|t| !t.active())
            .count()
            .saturating_sub(200);
        s.tasks.retain(|t| {
            if !t.active() && drop_count > 0 {
                drop_count -= 1;
                false
            } else {
                true
            }
        });
    }
    pub async fn upload(
        self: &Arc<Self>,
        rt: Arc<TwilightRuntime>,
        scope: Session,
        handle: &str,
    ) -> CoreResult<String> {
        let locale = rt.app.resolved_locale();
        self.set_locale(locale);
        scope.check(&rt).await?;
        let g = {
            let s = self.0.lock();
            check_scope(&s, &scope)?;
            s.files
                .iter()
                .find(|g| g.file.handle == handle && g.until > Instant::now())
                .cloned()
                .ok_or_else(|| {
                    CoreError::Conflict(
                        crate::i18n::pick(
                            locale,
                            "文件选择凭证已失效，请重新选择文件",
                            "File selection token expired; please select the file again",
                        )
                        .into(),
                    )
                })?
        };
        let id = Uuid::new_v4().to_string();
        let mut rx = self.reserve(
            &scope,
            Task {
                id: id.clone(),
                upload: true,
                target: handle.into(),
                file_name: g.file.name.clone(),
                stage: "queued",
                message: crate::i18n::pick(locale, "上传任务已创建", "Upload task created").into(),
                bytes: 0,
                total: Some(g.file.size),
                error: None,
            },
            g.path.clone(),
        )?;
        let b = self.clone();
        let jid = id.clone();
        tokio::spawn(async move {
            let result = tokio::select! {biased;r=guard(&scope,&rt,&mut rx)=>(Err(r),true),r=b.write_upload(&rt,&scope,&jid,&g)=>(r,false)};
            b.finish(&jid, result.0, result.1);
        });
        Ok(id)
    }
    async fn write_upload(
        self: &Arc<Self>,
        rt: &TwilightRuntime,
        scope: &Session,
        id: &str,
        g: &Grant,
    ) -> CoreResult<()> {
        let locale = rt.app.resolved_locale();
        let f = &g.file;
        let hashing_msg = crate::i18n::pick(locale, "正在计算 MD5", "Computing MD5");
        self.update(id, "hashing", hashing_msg, 0, Some(f.size));
        let (md5, file) = io::hash_selected(
            &g.path,
            f.size,
            self.progress(id, "hashing", hashing_msg),
        )
        .await?;
        self.update(
            id,
            "metadata",
            crate::i18n::pick(locale, "正在读取音频元数据", "Reading audio metadata"),
            0,
            None,
        );
        let p = g.path.clone();
        let meta = tokio::task::spawn_blocking(move || {
            twilight_media::tags::read_audio_metadata(&p, false).ok()
        })
        .await
        .map_err(|e| CoreError::Conflict(e.to_string()))?;
        let mut arg = json!({"filename":f.name,"fileSize":f.size,"md5":md5});
        if let Some(br) = meta.as_ref().and_then(|m| m.bitrate).filter(|&x| x > 0) {
            arg["bitrate"] = (br.saturating_mul(1000)).into()
        }
        self.update(
            id,
            "authorizing",
            crate::i18n::pick(locale, "正在获取上传凭证", "Requesting upload token"),
            0,
            None,
        );
        let prep = scope
            .call(rt, "prepareCloudUpload", std::slice::from_ref(&arg), None)
            .await?;
        if key(&prep["songId"]).is_none() || key(&prep["resourceId"]).is_none() {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "网易云未返回上传凭证",
                    "NetEase did not return an upload token",
                )
                .into(),
            ));
        }
        let need = prep["needUpload"].as_bool().ok_or_else(|| {
            CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "网易云未返回文件检查结果",
                    "NetEase did not return a file check result",
                )
                .into(),
            )
        })?;
        if need {
            let field = |k: &str| {
                prep[k]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| {
                        CoreError::Conflict(
                            crate::i18n::pick(
                                locale,
                                "网易云上传凭证不完整",
                                "NetEase upload token is incomplete",
                            )
                            .into(),
                        )
                    })
            };
            let uploading_msg = crate::i18n::pick(locale, "正在上传", "Uploading");
            self.update(id, "uploading", uploading_msg, 0, Some(f.size));
            io::send(
                rt.ncm_gateway(),
                file,
                io::UploadBody {
                    url: field("uploadUrl")?,
                    token: field("uploadToken")?,
                    md5: &md5,
                    ext: &f.format,
                    size: f.size,
                },
                self.progress(id, "uploading", uploading_msg),
            )
            .await?;
        }
        self.update(
            id,
            "importing",
            if need {
                crate::i18n::pick(locale, "上传完成，正在导入云盘", "Upload complete; importing to Cloud Drive")
            } else {
                crate::i18n::pick(locale, "文件已存在，正在导入云盘", "File already exists; importing to Cloud Drive")
            },
            f.size,
            Some(f.size),
        );
        arg.as_object_mut().unwrap().remove("fileSize");
        arg["resourceId"] = prep["resourceId"].clone();
        arg["songId"] = prep["songId"].clone();
        arg["song"] = meta
            .as_ref()
            .map(|m| m.title.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                Path::new(&f.name)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or(&f.name)
            })
            .into();
        arg["artist"] = meta
            .as_ref()
            .map(|m| m.artist.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(crate::i18n::pick(locale, "未知艺术家", "Unknown Artist"))
            .into();
        arg["album"] = meta
            .as_ref()
            .map(|m| m.album.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(crate::i18n::pick(locale, "未知专辑", "Unknown Album"))
            .into();
        scope
            .call(rt, "completeCloudUpload", &[arg], Some(id))
            .await?;
        Ok(())
    }
    pub async fn download(
        self: &Arc<Self>,
        rt: Arc<TwilightRuntime>,
        scope: Session,
        song: &CloudSong,
        dest: PathBuf,
    ) -> CoreResult<String> {
        let locale = rt.app.resolved_locale();
        self.set_locale(locale);
        scope.check(&rt).await?;
        let target = key(&song.cloud_song_id).ok_or_else(|| {
            CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "云盘曲目标识无效",
                "Invalid Cloud Drive track ID",
            ))
        })?;
        let id = Uuid::new_v4().to_string();
        let mut rx = self.reserve(
            &scope,
            Task {
                id: id.clone(),
                upload: false,
                target,
                file_name: safe_filename_for(&song.file_name, locale),
                stage: "queued",
                message: crate::i18n::pick(locale, "下载任务已创建", "Download task created").into(),
                bytes: 0,
                total: None,
                error: None,
            },
            dest.clone(),
        )?;
        let b = self.clone();
        let jid = id.clone();
        let song = song.cloud_song_id.clone();
        tokio::spawn(async move {
            let work = async {
                let src = scope
                    .call(&rt, "getCloudDownloadUrl", &[song], None)
                    .await?;
                let src = src.as_str().ok_or_else(|| {
                    CoreError::Conflict(
                        crate::i18n::pick(
                            locale,
                            "网易云未返回下载地址",
                            "NetEase did not return a download URL",
                        )
                        .into(),
                    )
                })?;
                let downloading_msg = crate::i18n::pick(locale, "正在下载", "Downloading");
                b.update(&jid, "downloading", downloading_msg, 0, None);
                let (part, total) = io::download(
                    rt.ncm_gateway(),
                    src,
                    dest.parent().ok_or_else(|| {
                        CoreError::invalid_arg(crate::i18n::pick(
                            locale,
                            "下载目标无效",
                            "Invalid download destination",
                        ))
                    })?,
                    b.progress(&jid, "downloading", downloading_msg),
                )
                .await?;
                scope.check(&rt).await?;
                part.persist(&dest).map_err(|e| CoreError::Io(e.error))?;
                b.update(&jid, "downloading", downloading_msg, total, Some(total));
                Ok(())
            };
            let result = tokio::select! {biased;r=guard(&scope,&rt,&mut rx)=>(Err(r),true),r=work=>(r,false)};
            b.finish(&jid, result.0, result.1);
        });
        Ok(id)
    }
}
fn check_scope(s: &State, x: &Session) -> CoreResult<()> {
    if s.scope.as_ref() == Some(x) {
        Ok(())
    } else {
        Err(CoreError::Conflict(
            crate::i18n::pick(
                s.locale,
                "网易云账号已变化，请重新打开云盘",
                "NetEase account changed; please reopen Cloud Drive",
            )
            .into(),
        ))
    }
}
async fn guard(scope: &Session, rt: &TwilightRuntime, rx: &mut watch::Receiver<bool>) -> CoreError {
    loop {
        if *rx.borrow() {
            break;
        }
        tokio::select! {_=rx.changed()=>break,_=tokio::time::sleep(Duration::from_millis(500))=>if let Err(e)=scope.check(rt).await{return e}}
    }
    CoreError::Conflict(
        crate::i18n::pick(
            rt.app.resolved_locale(),
            "用户已取消传输",
            "User cancelled transfer",
        )
        .into(),
    )
}
pub fn safe_filename(s: &str) -> String {
    safe_filename_for(s, crate::i18n::AppLocale::ZhCn)
}
pub fn safe_filename_for(s: &str, locale: crate::i18n::AppLocale) -> String {
    let name: String = s
        .chars()
        .map(|c| {
            if c.is_control() || r#"<>:"/\|?*"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let cleaned = name.trim_end_matches(['.', ' ']).trim();
    let base = cleaned.split('.').next().unwrap_or("").to_ascii_lowercase();
    if cleaned.is_empty()
        || matches!(base.as_str(), "con" | "prn" | "aux" | "nul")
        || ((base.starts_with("com") || base.starts_with("lpt"))
            && base.len() == 4
            && matches!(base.as_bytes()[3], b'1'..=b'9'))
    {
        let ext = Path::new(cleaned)
            .extension()
            .map(|e| format!(".{}", e.to_string_lossy()))
            .unwrap_or_default();
        return match locale {
            crate::i18n::AppLocale::ZhCn => format!("网易云云盘歌曲{ext}"),
            crate::i18n::AppLocale::EnUs => format!("NetEase Cloud Track{ext}"),
        };
    }
    cleaned.chars().take(255).collect()
}
