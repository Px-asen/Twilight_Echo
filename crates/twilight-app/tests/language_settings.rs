#![cfg(feature = "full")]

use twilight_app::localization::{project, save_preference};
use twilight_core::{AppCore, AppCorePaths, AppLocale, LanguagePreference};
use twilight_ui::workspaces::SettingsPageModel;

#[test]
fn language_projects_live_and_persists_without_overwriting_failed_changes() {
    let directory = tempfile::tempdir().unwrap();
    let paths = AppCorePaths::isolated(directory.path());
    let core = AppCore::bootstrap(paths.clone(), None, false).unwrap();
    core.set_system_locale_hint(Some("en-GB".into()));
    let mut ui = SettingsPageModel::default();
    project(&core, &mut ui);
    assert_eq!(ui.language, "system");
    assert_eq!(ui.language_ui.locale, "en-US");
    assert_eq!(ui.language_ui.title, "Language");
    assert_eq!(ui.language_ui.system_label, "Follow system");

    save_preference(&core, "zh-Hans-CN").unwrap();
    project(&core, &mut ui);
    assert_eq!(ui.language, "zh-CN");
    assert_eq!(ui.language_ui.title, "语言");
    assert_eq!(ui.language_ui.description, "界面与错误提示使用的语言。");
    let blocker = paths.settings_path.with_extension("json.tmp");
    std::fs::create_dir(&blocker).unwrap();
    assert!(save_preference(&core, "en-US").is_err());
    project(&core, &mut ui);
    assert_eq!(ui.language, "zh-CN");
    assert_eq!(core.resolved_locale(), AppLocale::ZhCn);
    let disk: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&paths.settings_path).unwrap()).unwrap();
    assert_eq!(disk["language"], "zh-CN");
    std::fs::remove_dir(blocker).unwrap();
    save_preference(&core, "en-US").unwrap();
    core.shutdown().unwrap();
    drop(core);

    let reopened = AppCore::bootstrap(paths, None, false).unwrap();
    reopened.set_system_locale_hint(Some("zh-CN".into()));
    project(&reopened, &mut ui);
    assert_eq!(ui.language, "en-US");
    assert_eq!(ui.language_ui.title, "Language");
    save_preference(&reopened, "system").unwrap();
    project(&reopened, &mut ui);
    assert_eq!(ui.language_ui.title, "语言");
    reopened.shutdown().unwrap();
}

#[test]
fn legacy_preferences_normalize_without_resetting_the_settings_document() {
    for (raw, expected) in [
        (serde_json::json!("en_GB"), LanguagePreference::EnUs),
        (serde_json::json!("zh-Hant-TW"), LanguagePreference::ZhCn),
        (serde_json::json!("fr-FR"), LanguagePreference::System),
        (serde_json::json!(null), LanguagePreference::System),
    ] {
        assert_eq!(
            serde_json::from_value::<LanguagePreference>(raw).unwrap(),
            expected
        );
        assert_eq!(serde_json::to_value(expected).unwrap(), expected.tag());
    }
}
