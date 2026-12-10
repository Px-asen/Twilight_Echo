use serde_json::json;
use twilight_core::{hub::DeclarativeExperienceHost, twilight_plugins::normalize_overlay_config};

#[test]
fn island_defaults_and_edited_limits_follow_source_settings() {
    let cfg = normalize_overlay_config(&json!({}));
    assert_eq!(
        cfg["appearance"],
        json!({"backgroundColor":"#000000","backgroundOpacity":100,"textColor":"#ffffff","accentColor":"#ff8fb6","accentSource":"custom","visualizerColor":"#a89de3","fontScale":100,"collapsedRadius":25,"expandedRadius":58,"audioReactive":true})
    );
    assert_eq!(
        cfg["layout"],
        json!({"collapsedWidth":250,"collapsedHeight":48,"expandedWidth":430,"anchor":"center","offsetX":0,"offsetY":12,"display":"main-window"})
    );
    assert_eq!(cfg["components"]["collapsedContent"], "artwork");
    assert_eq!(
        cfg["behavior"],
        json!({"expandTrigger":"hover","collapseDelayMs":420,"motion":"normal","visibility":"always"})
    );
    let edited = normalize_overlay_config(
        &json!({"appearance":{"textColor":" #AB12EF ","accentColor":"pink","collapsedRadius":-1},"layout":{"collapsedWidth":9000,"expandedWidth":0,"offsetX":-2.5},"behavior":{"collapseDelayMs":0}}),
    );
    assert_eq!(edited["appearance"]["textColor"], "#ab12ef");
    assert_eq!(edited["appearance"]["accentColor"], "#ff8fb6");
    assert_eq!(edited["appearance"]["collapsedRadius"], 0);
    assert_eq!(edited["layout"]["offsetX"], -2);
    assert_eq!(edited["layout"]["collapsedWidth"], 360);
    assert_eq!(edited["layout"]["expandedWidth"], 360);
    assert_eq!(edited["behavior"]["collapseDelayMs"], 0);
}

#[test]
fn only_the_live_owner_can_change_the_window_and_hide_preserves_its_settings() {
    let host = DeclarativeExperienceHost::default();
    host.configure_overlay("a", &json!({"layout":{"collapsedWidth":340}}))
        .unwrap();
    host.set_overlay_visible("a", true, None).unwrap();
    assert!(host.configure_overlay("b", &json!({})).is_err());
    assert!(host.set_overlay_visible("b", true, None).is_err());
    host.set_overlay_visible("b", false, None).unwrap();
    assert!(host.overlay_visible());
    host.set_overlay_visible("a", false, None).unwrap();
    assert_eq!(host.overlay_state().owner_plugin_id, None);
    host.set_overlay_visible("a", true, None).unwrap();
    assert_eq!(host.overlay_state().config["layout"]["collapsedWidth"], 340);
    host.clear_ui_contributions("a");
    host.set_overlay_visible("b", true, None).unwrap();
    assert_eq!(host.overlay_state().config["layout"]["collapsedWidth"], 250);
}
