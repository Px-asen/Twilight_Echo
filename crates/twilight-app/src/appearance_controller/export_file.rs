//! Save all appearance formats through the same atomic completion path.
use super::*;

impl TwilightDesktopApp {
    pub(super) fn prompt_appearance_export(
        &mut self,
        name: &str,
        extension: &'static str,
        bytes: Vec<u8>,
        cx: &mut Context<Self>,
    ) {
        let default_dir = self
            .runtime
            .as_ref()
            .map(|runtime| runtime.app().paths().data_dir.clone())
            .unwrap_or_else(std::env::temp_dir);
        let name = name
            .chars()
            .map(|c| {
                if c.is_control() || "<>:\"/\\|?*".contains(c) {
                    '_'
                } else {
                    c
                }
            })
            .take(80)
            .collect::<String>();
        let name = if name.trim().is_empty() {
            "theme"
        } else {
            &name
        };
        let picker = cx.prompt_for_new_path(&default_dir, Some(&format!("{name}.{extension}")));
        let queue = self.event_queue.clone();
        cx.spawn(async move |_, _| {
            let result = async {
                let Some(path) = picker.await?? else {
                    return Ok(None);
                };
                save_export_file(path, extension, &bytes).map(Some)
            }
            .await
            .map_err(|error: anyhow::Error| error.to_string());
            push_event(
                &queue,
                AppEvent::AppearanceDomainEvent(Event::ExportFinished(result)),
            );
        })
        .detach();
    }
}

fn save_export_file(mut path: PathBuf, extension: &str, bytes: &[u8]) -> anyhow::Result<PathBuf> {
    if !path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|candidate| candidate.eq_ignore_ascii_case(extension))
    {
        let mut name = path.into_os_string();
        name.push(format!(".{extension}"));
        path = PathBuf::from(name);
    }
    use std::io::Write;
    let mut file = tempfile::NamedTempFile::new_in(
        path.parent()
            .ok_or_else(|| anyhow::anyhow!("导出目录无效"))?,
    )?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist(&path).map_err(|error| error.error)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_appearance_format_saves_replaces_and_reports_failure() {
        let dir = tempfile::tempdir().unwrap();
        for extension in ["tep", "tetheme", "teworkshop"] {
            let requested = dir.path().join(format!("双态-{extension}"));
            let path = save_export_file(requested, extension, b"first").unwrap();
            assert_eq!(path.extension().unwrap(), extension);
            assert_eq!(std::fs::read(&path).unwrap(), b"first");
            assert_eq!(
                save_export_file(path.clone(), extension, b"second").unwrap(),
                path
            );
            assert_eq!(std::fs::read(&path).unwrap(), b"second");
            let blocked = dir.path().join(format!("blocked.{extension}"));
            std::fs::create_dir(&blocked).unwrap();
            assert!(save_export_file(blocked.clone(), extension, b"invalid").is_err());
            assert!(blocked.is_dir());
            assert_eq!(std::fs::read(&path).unwrap(), b"second");
        }
    }
}
