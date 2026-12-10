//! User-selected Rhine introduction files; the shared player and catalogue remain live.
use super::*;
impl TwilightDesktopApp {
    pub(super) fn rhine_choose_introduction(&mut self, cx: &mut Context<Self>) {
        let epoch = self.rhine.epoch;
        let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("选择 AI 介绍结果 JSON 文件".into()),
        });
        cx.spawn(async move |weak, cx| {
            let chosen = picker
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| e.to_string()));
            let path = match chosen {
                Ok(p) => p.and_then(|p| p.into_iter().next()),
                Err(e) => {
                    let _ = weak.update(cx, |app, cx| {
                        if app.rhine.epoch == epoch {
                            if let Some(view) = &app.rhine.view {
                                view.update(cx, |v, cx| v.introduction_file_result(Err(e), cx));
                            }
                        }
                    });
                    return;
                }
            };
            let live = weak
                .update(cx, |app, _| app.rhine.active && app.rhine.epoch == epoch)
                .unwrap_or(false);
            if !live {
                return;
            }
            let result = cx
                .background_executor()
                .spawn(async move { path.map(read_introduction).transpose() })
                .await;
            let _ = weak.update(cx, |app, cx| {
                if app.rhine.active && app.rhine.epoch == epoch {
                    if let Some(view) = &app.rhine.view {
                        view.update(cx, |v, cx| v.introduction_file_result(result, cx));
                    }
                }
            });
        })
        .detach();
    }
    pub(super) fn rhine_export_introduction(&mut self, content: String, cx: &mut Context<Self>) {
        let epoch = self.rhine.epoch;
        let base = self
            .runtime
            .as_ref()
            .map(|rt| rt.app().paths().data_dir.clone())
            .unwrap_or_else(std::env::temp_dir);
        let picker = cx.prompt_for_new_path(&base, Some("agent.md"));
        cx.spawn(async move |weak, cx| {
            let chosen = picker
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| e.to_string()));
            let path = match chosen {
                Ok(p) => p,
                Err(e) => {
                    let _ = weak.update(cx, |app, cx| {
                        if app.rhine.epoch == epoch {
                            if let Some(view) = &app.rhine.view {
                                view.update(cx, |v, cx| v.introduction_export_result(Err(e), cx));
                            }
                        }
                    });
                    return;
                }
            };
            let live = weak
                .update(cx, |app, _| app.rhine.active && app.rhine.epoch == epoch)
                .unwrap_or(false);
            if !live {
                return;
            }
            let result = cx
                .background_executor()
                .spawn(async move {
                    match path {
                        Some(path) => write_task(path, content.as_bytes()).map(|_| true),
                        None => Ok(false),
                    }
                })
                .await;
            let _ = weak.update(cx, |app, cx| {
                if app.rhine.active && app.rhine.epoch == epoch {
                    if let Some(view) = &app.rhine.view {
                        view.update(cx, |v, cx| v.introduction_export_result(result, cx));
                    }
                }
            });
        })
        .detach();
    }
}
fn read_introduction(path: PathBuf) -> Result<(String, String), String> {
    use std::io::Read;
    let mut file = std::fs::File::open(&path).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    file.by_ref()
        .take(4 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > 4 * 1024 * 1024 {
        return Err("结果文件超过 4 MiB，请让 AI 分批返回。".into());
    }
    let text = String::from_utf8(bytes).map_err(|_| "结果文件必须使用 UTF-8 编码。".to_string())?;
    Ok((
        path.file_name()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default(),
        text.trim_start_matches('\u{feff}').to_owned(),
    ))
}
fn write_task(path: PathBuf, content: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let parent = path.parent().ok_or("导出目录无效")?;
    let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    temp.write_all(content)
        .and_then(|_| temp.as_file().sync_all())
        .map_err(|e| e.to_string())?;
    temp.persist(path).map_err(|e| e.error.to_string())?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::{read_introduction,write_task};
    #[test]
    fn input_limit_bom_and_atomic_export() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("result.json");
        std::fs::write(&p, "\u{feff}{\"version\":1}").unwrap();
        assert_eq!(read_introduction(p.clone()).unwrap().1, "{\"version\":1}");
        std::fs::write(&p, vec![b'a'; 4 * 1024 * 1024 + 1]).unwrap();
        assert!(read_introduction(p).unwrap_err().contains("4 MiB"));
        let out = dir.path().join("agent.md");
        write_task(out.clone(), b"first").unwrap();
        write_task(out.clone(), b"second").unwrap();
        assert_eq!(std::fs::read(out).unwrap(), b"second");
    }
}
