#![cfg(feature = "full")]
use twilight_app::navigation_projection::{project, save};
use twilight_core::navigation::NavigationPagePreferences;
use twilight_core::{AppCore, AppCorePaths};
use twilight_pages::navigation_editor::NavigationEditorModel;

#[test]
fn navigation_draft_failure_retry_and_restart_preserve_hidden_pages_and_settings() {
    let temp = tempfile::tempdir().unwrap();
    let paths = AppCorePaths::isolated(temp.path());
    let core = AppCore::bootstrap(paths.clone(), None, false).unwrap();
    let previous = NavigationPagePreferences {
        version: 1,
        order: vec!["plugin:absent:page".into()],
        hidden: vec!["plugin:absent:page".into()],
    };
    core.update_settings(|settings| {
        settings.navigation_pages = previous.clone();
        settings.language = twilight_core::LanguagePreference::EnUs;
    })
    .unwrap();
    let original = project(&previous);
    assert_eq!(original.iter().filter(|page| page.visible).count(), 13);
    assert_eq!(
        &original
            .iter()
            .filter(|page| page.visible)
            .map(|page| page.id.as_str())
            .collect::<Vec<_>>()[..3],
        &["local-home", "search", "streaming-home"]
    );
    let mut editor = NavigationEditorModel::open(&previous);
    for id in ["analytics", "radio", "network"] {
        assert!(editor.draft.hidden.iter().any(|hidden| hidden == id));
    }
    editor.toggle("albums");
    editor.toggle("analytics");
    editor.move_to("playlists", "allSongs");
    let draft = editor.draft.clone();
    editor.pending = true;
    editor.toggle("recent");
    editor.reset();
    editor.step("playlists", 1);
    assert_eq!(
        editor.draft, draft,
        "pending save must retain the submitted draft"
    );
    let blocker = paths.settings_path.with_extension("json.tmp");
    std::fs::create_dir(&blocker).unwrap();
    assert!(save(&core, draft.clone()).is_err());
    assert_eq!(core.settings().snapshot().navigation_pages, previous);
    assert_eq!(
        project(&core.settings().snapshot().navigation_pages),
        original
    );
    std::fs::remove_dir(blocker).unwrap();
    let accepted = save(&core, draft.clone()).unwrap();
    assert_eq!(accepted, draft);
    assert_eq!(
        core.settings().snapshot().language,
        twilight_core::LanguagePreference::EnUs
    );
    assert!(accepted.order.contains(&"plugin:absent:page".into()));
    let result = project(&accepted);
    assert!(
        !result
            .iter()
            .find(|page| page.id == "albums")
            .unwrap()
            .visible
    );
    assert!(
        result
            .iter()
            .find(|page| page.id == "analytics")
            .unwrap()
            .visible
    );
    assert!(
        result
            .iter()
            .position(|page| page.id == "playlists")
            .unwrap()
            < result
                .iter()
                .position(|page| page.id == "allSongs")
                .unwrap()
    );
    core.shutdown().unwrap();
    drop(core);
    let reopened = AppCore::bootstrap(paths, None, false).unwrap();
    assert_eq!(
        project(&reopened.settings().snapshot().navigation_pages),
        result
    );
    let mut editor = NavigationEditorModel::open(&reopened.settings().snapshot().navigation_pages);
    editor.reset();
    assert_eq!(
        project(&editor.draft),
        project(&NavigationPagePreferences::default())
    );
    reopened.shutdown().unwrap();
}
