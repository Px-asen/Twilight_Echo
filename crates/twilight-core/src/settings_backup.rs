//! Portable settings file: v2 includes the theme library; flat backups merge with the live profile.
use crate::{
    CoreError, CoreResult,
    settings::{AppSettings, SettingsStore},
};
use rquickjs::{CatchResultExt, Context, Function, Promise, Runtime};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::Read,
    path::{Component, Path},
};
use twilight_media::atomic_json::{JsonFileOptions, write_json_value_atomic};
use twilight_theme::ThemeLibraryDocument;
pub const MAX_BYTES: usize = 2 * 1024 * 1024;
const LIBRARY_OPTS: JsonFileOptions = JsonFileOptions {
    label: "theme-library.json",
    max_bytes: 16 * 1024 * 1024,
};
static THEME_WRITER: parking_lot::Mutex<()> = parking_lot::Mutex::new(());
pub fn save_theme_document(data: &Path, doc: &ThemeLibraryDocument) -> CoreResult<()> {
    let _guard = THEME_WRITER.lock();
    write_json_value_atomic(&data.join("theme-library.json"), doc, LIBRARY_OPTS, |v| {
        v.schema_version == 1
    })?;
    Ok(())
}
#[derive(Default, Debug)]
pub(crate) struct PathGrants {
    libraries: std::collections::HashSet<String>,
    caches: std::collections::HashSet<String>,
    downloads: std::collections::HashSet<String>,
    impulses: std::collections::HashSet<String>,
}
impl PathGrants {
    pub(crate) fn remember_removed(&mut self, old: &AppSettings, next: &AppSettings) {
        // The currently configured path is already authorized. Only remember relinquished selections:
        // unrelated and high-frequency preference changes must not probe potentially offline volumes.
        if old.library_folders != next.library_folders {
            self.libraries.extend(
                old.library_folders
                    .iter()
                    .filter(|p| !next.library_folders.contains(p))
                    .map(|p| path_key(p)),
            );
        }
        for (a, b, set) in [
            (&old.cache_path, &next.cache_path, &mut self.caches),
            (
                &old.download_folder,
                &next.download_folder,
                &mut self.downloads,
            ),
            (
                &old.audio_processing.convolver_ir_path,
                &next.audio_processing.convolver_ir_path,
                &mut self.impulses,
            ),
        ] {
            if a != b && !a.is_empty() {
                set.insert(path_key(a));
            }
        }
        if old.dsp_scenes != next.dsp_scenes {
            for scene in &old.dsp_scenes {
                for n in &scene.graph.nodes {
                    if let Some(ir) = n
                        .params
                        .get("impulseResponsePath")
                        .and_then(Value::as_str)
                        .filter(|p| !p.is_empty())
                    {
                        self.impulses.insert(path_key(ir));
                    }
                }
            }
        }
    }
    pub(crate) fn impulse(&self, p: &str) -> bool {
        self.impulses.contains(&path_key(p))
    }
}
pub type PluginThemes = BTreeMap<String, Value>;
pub fn read_selected(path: &Path) -> CoreResult<String> {
    read_selected_for(path, crate::i18n::AppLocale::ZhCn)
}
pub fn read_selected_for(path: &Path, locale: crate::i18n::AppLocale) -> CoreResult<String> {
    let f = std::fs::File::open(path)?;
    let mut bytes = Vec::new();
    f.take((MAX_BYTES + 1) as u64).read_to_end(&mut bytes)?;
    if bytes.len() > MAX_BYTES {
        return Err(CoreError::invalid_arg(crate::i18n::pick(
            locale,
            "设置备份超过 2 MiB",
            "Settings backup exceeds 2 MiB",
        )));
    }
    String::from_utf8(bytes).map_err(CoreError::invalid_arg)
}
fn contract(op: &str, packet: Value) -> CoreResult<String> {
    let vm = Runtime::new().map_err(CoreError::invalid_arg)?;
    vm.set_memory_limit(128 * 1024 * 1024);
    vm.set_max_stack_size(4 * 1024 * 1024);
    let ctx = Context::full(&vm).map_err(CoreError::invalid_arg)?;
    ctx.with(|cx| {
        let g = cx.globals();
        g.set(
            "__settingsPath",
            Function::new(cx.clone(), |p: String| {
                std::path::absolute(&p)
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or(p)
            })
            .map_err(CoreError::invalid_arg)?,
        )
        .map_err(CoreError::invalid_arg)?;
        cx.eval::<(), _>(include_str!("../assets/settings-backup.js"))
            .catch(&cx)
            .map_err(|e| CoreError::invalid_arg(e.to_string()))?;
        let act: Function = g.get("settingsBundle").map_err(CoreError::invalid_arg)?;
        let p: Promise = act
            .call((op, packet.to_string()))
            .catch(&cx)
            .map_err(|e| CoreError::invalid_arg(e.to_string()))?;
        p.finish::<String>()
            .catch(&cx)
            .map_err(|e| CoreError::invalid_arg(e.to_string()))
    })
}
/// Missing means a new profile. Malformed existing data must not be silently exported as an empty library.
fn library(data: &Path, locale: crate::i18n::AppLocale) -> CoreResult<ThemeLibraryDocument> {
    let p = data.join("theme-library.json");
    match std::fs::File::open(&p) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Default::default()),
        Err(e) => Err(e.into()),
        Ok(f) => {
            let mut buf = Vec::new();
            f.take((LIBRARY_OPTS.max_bytes + 1) as u64)
                .read_to_end(&mut buf)?;
            if buf.len() > LIBRARY_OPTS.max_bytes {
                return Err(CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "主题库过大",
                    "Theme library is too large",
                )));
            }
            let value: ThemeLibraryDocument = serde_json::from_slice(&buf)?;
            if value.schema_version != 1 {
                return Err(CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "主题库版本无效",
                    "Invalid theme library version",
                )));
            }
            Ok(value)
        }
    }
}
fn path_key(s: &str) -> String {
    let p = Path::new(s);
    let x = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let portable = twilight_db::identity::normalize_portable_library_path(&x.to_string_lossy());
    if cfg!(windows) {
        portable.to_lowercase()
    } else {
        portable
    }
}
fn permitted(
    old: &AppSettings,
    new: &AppSettings,
    cache: &Path,
    grants: &PathGrants,
    locale: crate::i18n::AppLocale,
) -> CoreResult<()> {
    let same = |a: &str, b: &str| path_key(a) == path_key(b);
    for path in &new.library_folders {
        if !grants.libraries.contains(&path_key(path))
            && !old.library_folders.iter().any(|r| same(r, path))
        {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "备份中的音乐目录尚未授权，请先在曲库中选择该目录",
                "Music folder in backup is not authorized yet; select it in Library first",
            )));
        }
    }
    if !new.download_folder.is_empty()
        && !grants.downloads.contains(&path_key(&new.download_folder))
        && !same(&new.download_folder, &old.download_folder)
    {
        return Err(CoreError::invalid_arg(crate::i18n::pick(
            locale,
            "备份中的下载目录尚未授权，请先在设置中选择该目录",
            "Download folder in backup is not authorized yet; select it in Settings first",
        )));
    }
    let cache = cache.to_string_lossy();
    if !grants.caches.contains(&path_key(&new.cache_path))
        && !same(&new.cache_path, &old.cache_path)
        && !same(&new.cache_path, &cache)
    {
        return Err(CoreError::invalid_arg(crate::i18n::pick(
            locale,
            "备份中的缓存目录尚未授权，请先在设置中选择该目录",
            "Cache folder in backup is not authorized yet; select it in Settings first",
        )));
    }
    // A pasted IR path cannot grant the engine access to an arbitrary local file.
    let ir = &new.audio_processing.convolver_ir_path;
    if !ir.is_empty() && !grants.impulse(ir) && !same(ir, &old.audio_processing.convolver_ir_path) {
        return Err(CoreError::invalid_arg(crate::i18n::pick(
            locale,
            "备份中的脉冲响应文件尚未授权，请先在音效中选择该文件",
            "Impulse response file in backup is not authorized yet; select it in Audio Effects first",
        )));
    }
    Ok(())
}
fn active_available(doc: &Value, data: &Path, plugins: &PluginThemes) -> (bool, Value) {
    let a = &doc["activeTheme"];
    if a["kind"] == "plugin" {
        let k = format!(
            "{}:{}",
            a["pluginId"].as_str().unwrap_or(""),
            a["themeId"].as_str().unwrap_or("")
        );
        return (
            plugins.contains_key(&k),
            plugins.get(&k).cloned().unwrap_or(Value::Null),
        );
    }
    if a["kind"] != "user" {
        return (true, Value::Null);
    }
    let Some(id) = a["id"].as_str() else {
        return (false, Value::Null);
    };
    let Some(profile) = doc["profiles"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|p| p["id"] == id)
    else {
        return (false, Value::Null);
    };
    let refs = profile["assetBindings"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
        .filter_map(Value::as_str);
    let safe: String = id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let root = data.join("theme-assets").join(safe);
    let valid = refs.into_iter().all(|i| {
        let Some(asset) = profile["assets"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|a| a["id"] == i)
        else {
            return false;
        };
        let Some(rel) = asset["path"].as_str() else {
            return false;
        };
        let p = Path::new(rel.strip_prefix("assets/").unwrap_or(rel));
        if p.components().any(|c| !matches!(c, Component::Normal(_))) || p.as_os_str().is_empty() {
            return false;
        }
        let (Ok(owned), Ok(base), Ok(file)) = (
            data.join("theme-assets").canonicalize(),
            root.canonicalize(),
            root.join(p).canonicalize(),
        ) else {
            return false;
        };
        base.starts_with(owned) && file.starts_with(base) && file.is_file()
    });
    (valid, Value::Null)
}
pub struct Prepared {
    before: AppSettings,
    revision: u64,
    old_library: ThemeLibraryDocument,
    next: AppSettings,
    theme: Option<ThemeLibraryDocument>,
}
impl Prepared {
    pub fn previous(&self) -> &AppSettings {
        &self.before
    }
    pub fn settings(&self) -> &AppSettings {
        &self.next
    }
    pub fn theme(&self) -> Option<&ThemeLibraryDocument> {
        self.theme.as_ref()
    }
}
impl SettingsStore {
    /// The Adjust source picker activates an installed preset immediately. Commit
    /// only its selection and inherited player-bar mode, never an unrelated editor draft.
    pub fn activate_builtin_theme(&self,id:twilight_theme::BuiltInThemePresetId)->CoreResult<AppSettings>{
        let locale = self.resolved_locale();
        let (before,revision)=self.backup_snapshot();
        let data=self.file_path().parent().ok_or_else(||CoreError::invalid_arg(crate::i18n::pick(locale, "未配置设置目录", "Settings directory is not configured")))?;
        let old_library=library(data, locale)?;
        let mut theme=old_library.clone();
        let mut next=before.clone();
        let selected=twilight_theme::ThemeSelection::Builtin{id};
        next.active_theme=selected.clone();theme.active_theme=selected.clone();
        next.plugin_theme_id=None;
        next.theme_window_inheritance=theme.window_inheritance.clone();
        let defaults=twilight_theme::resolve_theme_profile_window_defaults(twilight_theme::get_built_in_theme_preset(id.as_str()));
        let inherited=serde_json::to_value(defaults)?;
        // Until a window is customized an absent JSON record means the default document.
        // Start with the canonical portable settings normalizer rather than a second copy of its window profiles.
        let baseline:Value=if (theme.window_inheritance.mini_player && next.mini_player.is_none()) ||
            (theme.window_inheritance.desktop_lyrics && next.desktop_lyrics.is_none()){
            serde_json::from_str(&contract("export",json!({"current":before,"cache":self.default_cache_for_backup(),"library":old_library}))?)?
        } else {Value::Null};
        if theme.window_inheritance.mini_player && inherited["miniPlayer"].is_object() {
            let mp=next.mini_player.get_or_insert_with(||baseline["settings"]["miniPlayer"].clone());
            let key=mp["activeStyleId"].as_str().unwrap_or("aurora-glass").to_owned();
            if let Some(profile)=mp.get_mut("profiles").and_then(|p|p.get_mut(&key)).filter(|p|p.is_object()){
                let a=&inherited["miniPlayer"];
                let bg=&mut profile["background"];if !bg.is_object(){*bg=json!({});}
                if let Some(c)=a["surfaceColor"].as_str(){bg["solidColor"]=json!(c);bg["fallbackColor"]=json!(c);}
                let appearance=&mut profile["appearance"];if !appearance.is_object(){*appearance=json!({});}
                if a["accentColor"].is_string(){appearance["accentMode"]=json!("custom");}
                if a["primaryTextColor"].is_string()||a["mutedTextColor"].is_string(){appearance["textMode"]=json!("custom");}
                for key in ["accentColor","primaryTextColor","mutedTextColor","fontFamily","surfaceOpacity","glassBlur","cornerRadius","borderWidth","borderColor","shadowStrength","shadowColor"]{
                    if let Some(value)=a.get(key).filter(|v|!v.is_null()){appearance[key]=value.clone();}
                }
            }
        }
        if theme.window_inheritance.desktop_lyrics && inherited["desktopLyrics"].is_object(){
            let l=next.desktop_lyrics.get_or_insert_with(||baseline["settings"]["desktopLyrics"].clone());
            if !l.is_object(){*l=json!({});}
            let a=&inherited["desktopLyrics"];
            for (from,to) in [("fontFamily","fontFamily"),("fontSize","fontSize"),("fontWeight","fontWeight"),("color","color"),("backgroundColor","bgColor"),("backgroundOpacity","bgOpacity"),("shadow","shadow"),("shadowBlur","shadowBlur"),("shadowColor","shadowColor")]{
                if let Some(value)=a.get(from).filter(|v|!v.is_null()){l[to]=value.clone();}
            }
            if let Some(c)=a["highlightColor"].as_str(){l["colorMode"]=json!("custom");l["highlightStart"]=json!(c);l["highlightEnd"]=json!(c);}
        }
        if let Some(mode)=twilight_theme::resolve_theme_player_bar_mode(Some(&selected),None){
            let raw=next.player_bar.get_or_insert_with(||json!({}));
            if !raw.is_object() {*raw=json!({});}
            if raw["modeSource"]!="user" {
                let mode=serde_json::to_value(mode)?;
                if raw["mode"]!=mode {raw["mode"]=mode;raw["modeSource"]="theme".into();}
            }
        }
        self.commit_portable(Prepared{before,revision,old_library,next,theme:Some(theme)})
    }

    pub fn export_portable(&self) -> CoreResult<String> {
        let locale = self.resolved_locale();
        let _theme = THEME_WRITER.lock();
        let current = self.snapshot();
        let data = self
            .file_path()
            .parent()
            .ok_or_else(|| {
                CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "未配置设置目录",
                    "Settings directory is not configured",
                ))
            })?;
        let text = contract(
            "export",
            json!({"current":current,"cache":self.default_cache_for_backup(),"library":library(data, locale)?}),
        )?;
        Ok(text)
    }
    pub fn prepare_portable(&self, text: &str, plugins: &PluginThemes) -> CoreResult<Prepared> {
        let locale = self.resolved_locale();
        if text.len() > MAX_BYTES {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "设置备份超过 2 MiB",
                "Settings backup exceeds 2 MiB",
            )));
        }
        let (before, revision) = self.backup_snapshot();
        let data = self
            .file_path()
            .parent()
            .ok_or_else(|| {
                CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "未配置设置目录",
                    "Settings directory is not configured",
                ))
            })?;
        let mut packet =
            json!({"current":before,"cache":self.default_cache_for_backup(),"text":text});
        let mut parsed: Value = serde_json::from_str(&contract("inspect", packet.clone())?)?;
        if parsed["themeLibrary"].is_object() {
            let (active, defaults) = active_available(&parsed["themeLibrary"], data, plugins);
            packet["activeAvailable"] = json!(active);
            packet["pluginDefaults"] = defaults;
            parsed = serde_json::from_str(&contract("import", packet)?)?;
        }
        let theme: Option<ThemeLibraryDocument> =
            serde_json::from_value(parsed["themeLibrary"].take())?;
        let old_library = if theme.is_some() {
            library(data, locale)?
        } else {
            ThemeLibraryDocument::default()
        };
        // The portable normalizer returns the original setting fields. Native-only preferences retain their current values.
        // The managed IR is authoritative. Never carry a second raw path to the engine.
        for scene in parsed["settings"]["dspScenes"]
            .as_array_mut()
            .into_iter()
            .flatten()
        {
            for node in scene["graph"]["nodes"].as_array_mut().into_iter().flatten() {
                if let Some(params) = node["params"].as_object_mut()
                    && params
                        .get("impulseResponseAssetId")
                        .and_then(Value::as_str)
                        .is_some_and(|x| !x.is_empty())
                {
                    params.remove("impulseResponsePath");
                }
            }
        }
        let mut native = serde_json::to_value(&before)?;
        for (k, v) in parsed["settings"]
            .as_object()
            .ok_or_else(|| {
                CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "设置格式无效",
                    "Invalid settings format",
                ))
            })?
        {
            if parsed["prior"].get(k) == Some(v) {
                continue;
            }
            if matches!(k.as_str(), "audioProcessing" | "audioOutputConfig")
                && native[k].is_object()
                && v.is_object()
            {
                native[k]
                    .as_object_mut()
                    .unwrap()
                    .extend(v.as_object().unwrap().clone())
            } else {
                native[k] = v.clone()
            }
        }
        let mut next: AppSettings = serde_json::from_value(native)?;
        next.normalize(self.default_cache_for_backup());
        permitted(
            &before,
            &next,
            self.default_cache_for_backup(),
            &self.backup_paths.lock(),
            locale,
        )?;
        Ok(Prepared {
            before,
            revision,
            old_library,
            next,
            theme,
        })
    }
    pub fn prepare_group(
        &self,
        group: crate::settings::SettingsResetGroup,
    ) -> CoreResult<Prepared> {
        let locale = self.resolved_locale();
        let (before, revision) = self.backup_snapshot();
        let data = self
            .file_path()
            .parent()
            .ok_or_else(|| {
                CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "未配置设置目录",
                    "Settings directory is not configured",
                ))
            })?;
        let old_library = if group == crate::settings::SettingsResetGroup::Appearance {
            library(data, locale)?
        } else {
            ThemeLibraryDocument::default()
        };
        let mut next = before.clone();
        next.reset_group(group);
        next.normalize(self.default_cache_for_backup());
        let theme = if group == crate::settings::SettingsResetGroup::Appearance {
            let mut t = old_library.clone();
            t.active_theme = next.active_theme.clone();
            Some(t)
        } else {
            None
        };
        Ok(Prepared {
            before,
            revision,
            next,
            old_library,
            theme,
        })
    }
    pub fn commit_portable(&self, prepared: Prepared) -> CoreResult<AppSettings> {
        self.commit_portable_with(prepared, |_, _| Ok(()))
    }
    pub(crate) fn commit_portable_with(
        &self,
        prepared: Prepared,
        effects: impl Fn(&AppSettings, &AppSettings) -> CoreResult<()>,
    ) -> CoreResult<AppSettings> {
        let locale = self.resolved_locale();
        let data = self
            .file_path()
            .parent()
            .ok_or_else(|| {
                CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "未配置设置目录",
                    "Settings directory is not configured",
                ))
            })?;
        let _theme = THEME_WRITER.lock();
        let write_theme = prepared.theme.is_some();
        let old = prepared.old_library;
        let path = data.join("theme-library.json");
        self.commit_settings_pair(
            prepared.revision,
            &prepared.before,
            prepared.next,
            || {
                if write_theme && library(data, locale)? != old {
                    return Err(CoreError::Conflict(
                        crate::i18n::pick(
                            locale,
                            "主题库已变化，请重新选择备份",
                            "Theme library changed; please choose the backup again",
                        )
                        .into(),
                    ));
                }
                Ok(())
            },
            || {
                if let Some(theme) = prepared.theme {
                    write_json_value_atomic(&path, &theme, LIBRARY_OPTS, |t| t.schema_version == 1)
                        .map_err(|e| CoreError::invalid_arg(e.to_string()))?;
                }
                Ok(())
            },
            effects,
        )
    }
}

impl crate::AppCore {
    pub fn restore_portable_settings(&self, prepared: Prepared) -> CoreResult<AppSettings> {
        self.restore_portable_with_host(prepared, |_, _| Ok(()))
    }
    pub fn restore_portable_with_host(
        &self,
        prepared: Prepared,
        host: impl Fn(&AppSettings, &AppSettings) -> CoreResult<()>,
    ) -> CoreResult<AppSettings> {
        self.playback().with_settings_restore(|| {
            self.playback().check_import_dsp_assets(
                &prepared.before,
                &prepared.next,
                &self.settings().backup_paths.lock(),
            )?;
            let result = self
                .settings()
                .commit_portable_with(prepared, |prior, next| {
                    self.playback().apply_import_audio(prior, next)?;
                    if prior.watch_library != next.watch_library
                        || prior.library_folders != next.library_folders
                    {
                        let roots = if next.watch_library {
                            next.library_folders
                                .iter()
                                .map(std::path::PathBuf::from)
                                .collect()
                        } else {
                            Vec::new()
                        };
                        self.watcher().apply_roots(&roots)?;
                    }
                    host(prior, next)?;
                    Ok(())
                })?;
            self.playback().apply_settings(&result);
            Ok(result)
        })
    }
}

#[cfg(test)]
mod rollback_tests {
    use super::*;
    #[test]
    fn rejected_second_file_does_not_publish_new_settings_or_leave_them_on_disk() {
        let d = tempfile::tempdir().unwrap();
        let s =
            SettingsStore::load_or_default(d.path().join("settings.json"), d.path().join("cache"))
                .unwrap();
        let old = s.update(|v| v.developer_mode = false).unwrap();
        let (_, rev) = s.backup_snapshot();
        let mut next = old.clone();
        next.developer_mode = true;
        let calls = std::cell::RefCell::new(vec![]);
        let r = s.commit_settings_pair(
            rev,
            &old,
            next,
            || Ok(()),
            || {
                Err(CoreError::Conflict(
                    "test: theme document write failed".into(),
                ))
            },
            |a, b| {
                calls
                    .borrow_mut()
                    .push((a.developer_mode, b.developer_mode));
                Ok(())
            },
        );
        assert!(r.is_err());
        assert_eq!(s.snapshot(), old);
        assert_eq!(calls.into_inner(), vec![(false, true), (true, false)]);
        drop(s);
        let s =
            SettingsStore::load_or_default(d.path().join("settings.json"), d.path().join("cache"))
                .unwrap();
        assert_eq!(s.snapshot(), old);
    }
}
