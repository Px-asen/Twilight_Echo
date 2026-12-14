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

#[test]
fn english_navigation_keeps_order_visibility_and_group_ids() {
    use twilight_app::navigation_projection::project_catalog;
    use twilight_core::navigation::{NavigationCatalog, NavigationPagePreferences};

    let preferences = NavigationPagePreferences {
        order: vec!["artists".into(), "albums".into(), "allSongs".into()],
        hidden: vec!["albums".into()],
        ..Default::default()
    };
    let catalog = NavigationCatalog::default();
    let zh = project_catalog(&preferences, &catalog, AppLocale::ZhCn);
    let en = project_catalog(&preferences, &catalog, AppLocale::EnUs);
    assert_eq!(zh.len(), en.len());
    for (before, after) in zh.iter().zip(&en) {
        assert_eq!(before.id, after.id);
        assert_eq!(before.group_id, after.group_id);
        assert_eq!(before.visible, after.visible);
    }
    let albums = en.iter().find(|p| p.id == "albums").unwrap();
    assert!(!albums.visible);
    assert_eq!(albums.title, "Albums");
    assert_eq!(albums.group_title.as_deref(), Some("Music Library"));
    let radio = en.iter().find(|p| p.id == "radio").unwrap();
    assert_eq!(radio.group_title.as_deref(), Some("Streaming"));
}

#[test]
fn english_palette_and_settings_share_titles_and_search_terms() {
    use twilight_core::{CommandPaletteContext, Translator};
    use twilight_pages::command_palette::{Model, Target, actions, rebuild};
    use twilight_ui::{
        UiLocale,
        workspaces::settings_workspace::{DEFAULT_SETTINGS_SEARCH_ITEMS, localized_search_title},
    };

    let context = CommandPaletteContext {
        translator: Some(Translator::new(AppLocale::EnUs)),
        ..Default::default()
    };
    let rows = actions(&context);
    for (index, item) in DEFAULT_SETTINGS_SEARCH_ITEMS.iter().enumerate() {
        let title = localized_search_title(item, UiLocale::EnUs);
        assert!(
            !title.is_empty()
                && !title
                    .chars()
                    .any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)),
            "{}: {title}",
            item.id
        );
        let id = format!("setting:{index}");
        let row = rows.iter().find(|r| r.id == id).unwrap();
        assert_eq!(row.title, title);
        assert!(matches!(&row.target, Target::Settings { section, anchor }
            if *section == item.section && anchor.as_deref() == Some(item.id)));
    }
    let mut model = Model::default();
    for query in [">语言", ">interface language"] {
        rebuild(&mut model, &context, query);
        assert!(model.rows.iter().any(|r| r.title == "Interface Language"));
    }
}

#[test]
fn scan_progress_changes_language_without_changing_counts() {
    use twilight_app::scan_projection::project_scan;
    use twilight_core::{ScanJobSnapshot, ScanJobState};

    let mut scan = ScanJobSnapshot {
        state: ScanJobState::Completed,
        removed_tracks: 3,
        ..Default::default()
    };
    scan.progress.checked_files = 18;
    scan.progress.persisted_tracks = 15;
    let mut model = SettingsPageModel::default();
    project_scan(&scan, &mut model);
    assert_eq!(
        model.library_scan_status,
        "扫描完成：检查 18 个文件，入库 15 首，移除 3 首"
    );
    model.language_ui.locale = "en-US".into();
    project_scan(&scan, &mut model);
    assert_eq!(
        model.library_scan_status,
        "Scan complete. Files checked: 18 · Tracks indexed: 15 · Tracks removed: 3"
    );
}
