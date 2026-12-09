//! Both the Electron spelling and profiles written by older GPUI builds must load.
use twilight_core::settings::SettingsStore;
#[test]
fn cache_limit_survives_unrelated_edits_and_reopens_under_the_electron_key() {
    for key in ["autoMixStemCacheMiB", "autoMixStemCacheMib"] {
        for (input, expected) in [
            (0, 0),
            (256, 256),
            (512, 512),
            (1024, 1024),
            (2048, 2048),
            (42, 512),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("settings.json");
            std::fs::write(&path, format!(r#"{{"{key}":{input}}}"#)).unwrap();
            let store = SettingsStore::load_or_default(&path, dir.path()).unwrap();
            assert_eq!(store.snapshot().auto_mix_stem_cache_mib, expected);
            store.update(|s| s.onboarding_completed = true).unwrap();
            let json: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            assert_eq!(json["autoMixStemCacheMiB"], expected);
            assert!(json.get("autoMixStemCacheMib").is_none());
            assert_eq!(
                SettingsStore::load_or_default(path, dir.path())
                    .unwrap()
                    .snapshot()
                    .auto_mix_stem_cache_mib,
                expected
            );
        }
    }
}
