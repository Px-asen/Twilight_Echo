#![cfg(target_os = "linux")]

use ashpd::zbus::{
    self, Connection,
    message::Header,
    zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value},
};
use std::{collections::HashMap, sync::Arc, time::Duration};
use tokio::{
    sync::{Mutex, Notify},
    time::{sleep, timeout},
};
use twilight_win32::hotkeys::{
    GlobalHotkeyManager, GlobalShortcutBindings, PlayerShortcutAction, ShortcutRegistrationStatus,
    build_player_shortcut_definitions,
};

const DESKTOP: &str = "/org/freedesktop/portal/desktop";
const INTERFACE: &str = "org.freedesktop.portal.GlobalShortcuts";
type Options = HashMap<String, OwnedValue>;

struct Session(Arc<Notify>);

#[zbus::interface(name = "org.freedesktop.portal.Session", crate = "ashpd::zbus")]
impl Session {
    fn close(&self) {
        self.0.notify_one();
    }
}

#[derive(Clone, Default)]
struct Portal {
    path: Arc<Mutex<String>>,
    closed: Arc<Notify>,
}

fn path(header: &Header<'_>, kind: &str, token: &OwnedValue) -> OwnedObjectPath {
    let sender = header
        .sender()
        .unwrap()
        .trim_start_matches(':')
        .replace('.', "_");
    let token = <&str>::try_from(token).unwrap();
    format!("{DESKTOP}/{kind}/{sender}/{token}")
        .try_into()
        .unwrap()
}

fn granted(key: &str) -> Vec<(&'static str, HashMap<&'static str, Value<'_>>)> {
    vec![(
        "playPause",
        HashMap::from([
            ("description", Value::from("Play")),
            ("trigger_description", Value::from(key)),
        ]),
    )]
}

#[zbus::interface(name = "org.freedesktop.portal.GlobalShortcuts", crate = "ashpd::zbus")]
impl Portal {
    #[zbus(property)]
    fn version(&self) -> u32 {
        2
    }

    async fn create_session(
        &self,
        options: Options,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] bus: &Connection,
    ) -> OwnedObjectPath {
        let request = path(&header, "request", &options["handle_token"]);
        let session = path(&header, "session", &options["session_handle_token"]);
        bus.object_server()
            .at(&session, Session(self.closed.clone()))
            .await
            .unwrap();
        *self.path.lock().await = session.to_string();
        let data = HashMap::from([("session_handle", Value::from(session.as_str()))]);
        bus.emit_signal(
            header.sender().cloned(),
            &request,
            "org.freedesktop.portal.Request",
            "Response",
            &(0u32, data),
        )
        .await
        .unwrap();
        request
    }

    async fn bind_shortcuts(
        &self,
        session: OwnedObjectPath,
        keys: Vec<(String, Options)>,
        _window: String,
        options: Options,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] bus: &Connection,
    ) -> OwnedObjectPath {
        assert_eq!(session.as_str(), *self.path.lock().await);
        assert!(keys.iter().any(|(id, fields)| id == "playPause"
            && <&str>::try_from(&fields["preferred_trigger"]).unwrap() == "CTRL+ALT+space"));
        assert!(!keys.iter().any(|(id, _)| id == "volumeDown"));
        let request = path(&header, "request", &options["handle_token"]);
        let data = HashMap::from([("shortcuts", Value::from(granted("Ctrl+F8")))]);
        bus.emit_signal(
            header.sender().cloned(),
            &request,
            "org.freedesktop.portal.Request",
            "Response",
            &(0u32, data),
        )
        .await
        .unwrap();
        request
    }
}

async fn status(manager: &GlobalHotkeyManager) -> Vec<ShortcutRegistrationStatus> {
    timeout(Duration::from_secs(4), async {
        loop {
            if let Some(items) = manager.poll_portal() {
                return items;
            }
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("no portal status")
}

#[tokio::test]
async fn private_wayland_session() {
    if std::env::var_os("TE_TEST_PRIVATE_SHORTCUT_BUS").is_none() {
        let child = std::process::Command::new("dbus-run-session")
            .arg("--")
            .arg(std::env::current_exe().unwrap())
            .args(["--exact", "private_wayland_session"])
            .env("TE_TEST_PRIVATE_SHORTCUT_BUS", "1")
            .env("WAYLAND_DISPLAY", "wayland-test")
            .status()
            .unwrap();
        assert!(child.success());
        return;
    }
    let mgr = GlobalHotkeyManager::new();
    let defs =
        build_player_shortcut_definitions(&GlobalShortcutBindings::default(), &["volumeDown"]);
    assert!(
        mgr.register_shortcuts(defs.clone(), true)
            .unwrap()
            .is_empty()
    );
    assert!(
        status(&mgr)
            .await
            .iter()
            .all(|s| !s.registered && (!s.enabled || s.error.is_some()))
    );

    let portal = Portal::default();
    let bus = zbus::connection::Builder::session()
        .unwrap()
        .name("org.freedesktop.portal.Desktop")
        .unwrap()
        .serve_at(DESKTOP, portal.clone())
        .unwrap()
        .build()
        .await
        .unwrap();
    assert!(mgr.register_shortcuts(defs, true).unwrap().is_empty());
    let approved = status(&mgr).await;
    assert_eq!(
        approved.iter().filter(|s| s.registered).count(),
        1,
        "{approved:?}"
    );
    let key = approved.iter().find(|s| s.registered).unwrap();
    assert_eq!(key.accelerator, "Ctrl+F8");
    let session = ObjectPath::try_from(portal.path.lock().await.clone()).unwrap();
    for (target, id) in [
        (
            ObjectPath::from_static_str("/foreign").unwrap(),
            "playPause",
        ),
        (session.clone(), "volumeUp"),
        (session.clone(), "playPause"),
    ] {
        bus.emit_signal(
            None::<&str>,
            DESKTOP,
            INTERFACE,
            "Activated",
            &(target, id, 1u64, Options::new()),
        )
        .await
        .unwrap();
    }
    timeout(Duration::from_secs(2), async {
        while mgr.events().is_empty() {
            mgr.poll_portal();
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(
        mgr.events().try_recv().unwrap().action,
        PlayerShortcutAction::PlayPause
    );
    bus.emit_signal(
        None::<&str>,
        DESKTOP,
        INTERFACE,
        "ShortcutsChanged",
        &(&session, granted("Ctrl+F9")),
    )
    .await
    .unwrap();
    assert!(
        status(&mgr)
            .await
            .iter()
            .any(|s| s.registered && s.accelerator == "Ctrl+F9")
    );
    assert!(mgr.events().is_empty());
    bus.emit_signal(
        None::<&str>,
        DESKTOP,
        INTERFACE,
        "ShortcutsChanged",
        &(&session, granted("")),
    )
    .await
    .unwrap();
    assert!(!status(&mgr).await.iter().any(|s| s.registered));
    mgr.unregister_all().unwrap();
    timeout(Duration::from_secs(2), portal.closed.notified())
        .await
        .unwrap();
}
