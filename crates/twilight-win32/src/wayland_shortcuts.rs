use super::{
    HotkeyTriggerEvent, ShortcutDefinition, ShortcutRegistrationStatus, parse_accelerator,
};
use crate::locale::active_locale;
use ashpd::desktop::global_shortcuts::{GlobalShortcuts, NewShortcut, Shortcut};
use crossbeam_channel::{Receiver, Sender};
use futures_util::StreamExt;
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use std::{collections::HashSet, time::Duration};
use tokio::{runtime::Handle, sync::oneshot, time::timeout};

enum Update {
    Status(Vec<ShortcutRegistrationStatus>),
    Trigger(HotkeyTriggerEvent),
}

pub(super) struct Registration {
    updates: Receiver<Update>,
    // Dropping the sender also cancels a pending permission prompt.
    _cancel: oneshot::Sender<()>,
}

impl Registration {
    pub fn start(handle: &Handle, defs: Vec<ShortcutDefinition>) -> Self {
        let (tx, updates) = crossbeam_channel::unbounded();
        let (cancel, stop) = oneshot::channel();
        let locale = active_locale();
        handle.spawn(async move {
            let (mut statuses, shortcuts) = prepare(defs);
            if shortcuts.is_empty() {
                let _ = tx.send(Update::Status(statuses));
                return;
            }
            if let Err(error) = run(&mut statuses, &shortcuts, &tx, stop).await {
                tracing::warn!(%error, "Wayland global shortcuts unavailable");
                for status in &mut statuses {
                    if status.enabled && (status.registered || status.error.is_none()) {
                        status.registered = false;
                        status.error = Some(
                            locale
                                .l(
                                    "桌面未授权或不支持全局快捷键",
                                    "Desktop denied or does not support global shortcuts",
                                )
                                .into(),
                        );
                    }
                }
                let _ = tx.send(Update::Status(statuses));
            }
        });
        Self {
            updates,
            _cancel: cancel,
        }
    }

    pub fn poll(
        &self,
        events: &Sender<HotkeyTriggerEvent>,
    ) -> Option<Vec<ShortcutRegistrationStatus>> {
        let mut latest = None;
        for update in self.updates.try_iter() {
            match update {
                Update::Status(statuses) => latest = Some(statuses),
                Update::Trigger(event) => {
                    let _ = events.send(event);
                }
            }
        }
        latest
    }
}

fn trigger(key: HotKey) -> Option<String> {
    let mut text = String::new();
    for (flag, prefix) in [
        (Modifiers::CONTROL, "CTRL+"),
        (Modifiers::ALT, "ALT+"),
        (Modifiers::SHIFT, "SHIFT+"),
        (Modifiers::SUPER, "LOGO+"),
    ] {
        if key.mods.contains(flag) {
            text.push_str(prefix);
        }
    }
    let code = key.key.to_string();
    let name = match key.key {
        Code::ArrowLeft => "Left",
        Code::ArrowRight => "Right",
        Code::ArrowUp => "Up",
        Code::ArrowDown => "Down",
        Code::Space => "space",
        Code::Backspace => "BackSpace",
        Code::Enter => "Return",
        Code::PageUp => "Page_Up",
        Code::PageDown => "Page_Down",
        Code::MediaTrackPrevious => "XF86AudioPrev",
        Code::MediaTrackNext => "XF86AudioNext",
        Code::MediaPlayPause => "XF86AudioPlay",
        Code::MediaStop => "XF86AudioStop",
        Code::Comma => "comma",
        Code::Period => "period",
        Code::Slash => "slash",
        Code::Semicolon => "semicolon",
        Code::Quote => "apostrophe",
        Code::Backquote => "grave",
        Code::Minus => "minus",
        Code::Equal => "equal",
        Code::Backslash => "backslash",
        Code::BracketLeft => "bracketleft",
        Code::BracketRight => "bracketright",
        Code::Home | Code::End | Code::Tab | Code::Escape | Code::Delete | Code::Insert => &code,
        _ if code.starts_with("Key") => return Some(text + &code[3..].to_ascii_lowercase()),
        _ if code.starts_with("Digit") => &code[5..],
        _ if code.starts_with('F') && code[1..].parse::<u8>().is_ok() => &code,
        _ => return None,
    };
    Some(text + name)
}

fn prepare(defs: Vec<ShortcutDefinition>) -> (Vec<ShortcutRegistrationStatus>, Vec<NewShortcut>) {
    let mut keys = HashSet::new();
    let mut shortcuts = Vec::new();
    let statuses = defs
        .into_iter()
        .map(|d| {
            let mut error = None;
            if d.enabled {
                match parse_accelerator(&d.accelerator).ok().and_then(trigger) {
                    Some(key) if keys.insert(key.clone()) => {
                        shortcuts.push(
                            NewShortcut::new(&d.id, &d.label).preferred_trigger(key.as_str()),
                        );
                    }
                    Some(_) => {
                        error = Some(active_locale().l("快捷键重复", "Duplicate shortcut").into())
                    }
                    None => {
                        error = Some(
                            active_locale()
                                .l("不支持此组合键", "Unsupported shortcut")
                                .into(),
                        )
                    }
                }
            }
            ShortcutRegistrationStatus {
                id: d.id,
                label: d.label,
                accelerator: d.accelerator,
                enabled: d.enabled,
                action: d.action,
                registered: false,
                error,
            }
        })
        .collect();
    (statuses, shortcuts)
}

fn publish(
    statuses: &mut [ShortcutRegistrationStatus],
    allowed: &HashSet<String>,
    shortcuts: &[Shortcut],
    tx: &Sender<Update>,
) {
    for s in statuses.iter_mut().filter(|s| allowed.contains(&s.id)) {
        let actual = shortcuts
            .iter()
            .find(|item| item.id() == s.id)
            .map(Shortcut::trigger_description)
            .filter(|s| !s.trim().is_empty());
        s.registered = actual.is_some();
        s.error = None;
        if let Some(actual) = actual {
            s.accelerator = actual.to_owned();
        } else {
            s.error = Some(
                active_locale()
                    .l("桌面未分配此快捷键", "Not assigned by desktop")
                    .into(),
            );
        }
    }
    let _ = tx.send(Update::Status(statuses.to_vec()));
}

type Failure = Box<dyn std::error::Error + Send + Sync>;

async fn run(
    statuses: &mut [ShortcutRegistrationStatus],
    shortcuts: &[NewShortcut],
    tx: &Sender<Update>,
    mut stop: oneshot::Receiver<()>,
) -> Result<(), Failure> {
    let allowed: HashSet<_> = statuses
        .iter()
        .filter(|s| s.enabled && s.error.is_none())
        .map(|s| s.id.clone())
        .collect();
    let connect = async {
        let proxy =
            GlobalShortcuts::with_connection(ashpd::zbus::Connection::session().await?).await?;
        let session = proxy.create_session(Default::default()).await?;
        Ok::<_, Failure>((proxy, session))
    };
    let (proxy, session) = tokio::select! {
        _ = &mut stop => return Ok(()),
        result = timeout(Duration::from_secs(10), connect) => result??,
    };
    let listen = async {
        // ashpd serializes a Session as its D-Bus object path; the accessor is private.
        let path: String = serde_json::from_value(serde_json::to_value(&session)?)?;
        let mut activations = proxy.receive_activated().await?;
        let mut changes = proxy.receive_shortcuts_changed().await?;
        let mut closed = session.receive_closed().await?;
        let binding = proxy
            .bind_shortcuts(&session, shortcuts, None, Default::default())
            .await?
            .response()?;
        publish(statuses, &allowed, binding.shortcuts(), tx);
        loop {
            tokio::select! {
                _ = closed.next() => return Err::<(), Failure>("shortcut session closed".into()),
                signal = changes.next() => {
                    let change = signal.ok_or("shortcut changes disconnected")?;
                    if change.session_handle().as_str() == path {
                        publish(statuses, &allowed, change.shortcuts(), tx);
                    }
                }
                signal = activations.next() => {
                    let event = signal.ok_or("shortcut activations disconnected")?;
                    if event.session_handle().as_str() != path { continue; }
                    if let Some(s) = statuses.iter().find(|s| s.registered && s.id == event.shortcut_id()) {
                        let _ = tx.send(Update::Trigger(HotkeyTriggerEvent { id: s.id.clone(),
                            accelerator: s.accelerator.clone(), action: s.action }));
                    }
                }
            }
        }
    };
    let result = tokio::select! { _ = stop => Ok(()), result = listen => result };
    let _ = timeout(Duration::from_secs(1), session.close()).await;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hotkeys::{GlobalShortcutBindings, build_player_shortcut_definitions};

    #[test]
    fn xdg_triggers_cover_player_media_and_restore() {
        for (accel, expected) in [
            ("CommandOrControl+Alt+Space", "CTRL+ALT+space"),
            ("CommandOrControl+Alt+Up", "CTRL+ALT+Up"),
            ("MediaPreviousTrack", "XF86AudioPrev"),
            ("CommandOrControl+Shift+E", "CTRL+SHIFT+e"),
            ("Alt+F10", "ALT+F10"),
        ] {
            assert_eq!(
                trigger(parse_accelerator(accel).unwrap()).as_deref(),
                Some(expected)
            );
        }
        let mut defs =
            build_player_shortcut_definitions(&GlobalShortcutBindings::default(), &["volumeDown"]);
        defs[2].accelerator = defs[0].accelerator.clone();
        let (statuses, requested) = prepare(defs);
        assert_eq!(requested.len(), statuses.len() - 2);
        assert!(!statuses[1].enabled && statuses[1].error.is_none());
        assert!(statuses[2].error.is_some());
    }
}
