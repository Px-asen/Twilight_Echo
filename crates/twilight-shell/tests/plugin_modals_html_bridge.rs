use twilight_shell::hub_pages::{
    ActivePluginExperienceState, HtmlBridgeSessionStatus, clear_html_bridge_status,
    get_html_bridge_status, request_html_bridge_action, set_html_bridge_status,
    take_html_bridge_action,
};

#[test]
fn html_bridge_status_store_and_action_queue_roundtrip() {
    let pid = "com.example.shell-test";
    let eid = "main-experience";
    clear_html_bridge_status(pid, eid);
    assert_eq!(get_html_bridge_status(pid, eid), HtmlBridgeSessionStatus::Idle);

    set_html_bridge_status(pid, eid, HtmlBridgeSessionStatus::Connecting);
    assert_eq!(
        get_html_bridge_status(pid, eid),
        HtmlBridgeSessionStatus::Connecting
    );

    set_html_bridge_status(
        pid,
        eid,
        HtmlBridgeSessionStatus::Connected {
            bridge_version: 2,
            tone: "night".into(),
        },
    );
    assert_eq!(
        get_html_bridge_status(pid, eid),
        HtmlBridgeSessionStatus::Connected {
            bridge_version: 2,
            tone: "night".into(),
        }
    );

    request_html_bridge_action(pid, eid, "focus");
    assert_eq!(take_html_bridge_action(pid, eid).as_deref(), Some("focus"));
    assert_eq!(take_html_bridge_action(pid, eid), None);

    request_html_bridge_action(pid, eid, "relaunch");
    assert_eq!(
        take_html_bridge_action(pid, eid).as_deref(),
        Some("relaunch")
    );

    set_html_bridge_status(pid, eid, HtmlBridgeSessionStatus::Unavailable("missing".into()));
    assert_eq!(
        get_html_bridge_status(pid, eid),
        HtmlBridgeSessionStatus::Unavailable("missing".into())
    );

    clear_html_bridge_status(pid, eid);
    assert_eq!(get_html_bridge_status(pid, eid), HtmlBridgeSessionStatus::Idle);
}

#[test]
fn active_plugin_experience_html_bridge_preserves_serde_contract() {
    let state = ActivePluginExperienceState::HtmlBridge {
        plugin_id: "com.example.plugin".into(),
        plugin_name: "Demo Plugin".into(),
        experience_id: "demo-exp".into(),
        title: "Demo Experience".into(),
        entry_path: "ui/index.html".into(),
        bridge_version: 2,
        permissions: vec!["ui:inject".into(), "player:observe".into()],
    };
    let json = serde_json::to_string(&state).expect("serialize HtmlBridge");
    let decoded: ActivePluginExperienceState =
        serde_json::from_str(&json).expect("deserialize HtmlBridge");
    assert_eq!(decoded, state);

    let status = HtmlBridgeSessionStatus::Connected {
        bridge_version: 2,
        tone: "day".into(),
    };
    let status_json = serde_json::to_string(&status).unwrap();
    let decoded_status: HtmlBridgeSessionStatus = serde_json::from_str(&status_json).unwrap();
    assert_eq!(decoded_status, status);
}
