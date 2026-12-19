use super::*;

const MAX_EXPERIENCE_OVERLAY_NOTIFICATIONS: usize = 64;
const MAX_EXPERIENCE_HOST_EVENTS: usize = 256;

/// Registered declarative GPUI UI schema pushed by a plugin (`(plugin_id, experience_id)`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredExperienceSchema {
    pub plugin_id: String,
    pub experience_id: String,
    pub schema: ExperienceUiSchema,
    pub updated_at_ms: i64,
}

/// Overlay notification recorded via `HostServices::register_overlay_notification`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordedOverlayNotification {
    pub notification: OverlayNotification,
    pub received_at_ms: i64,
}

/// Host event emitted by a plugin via `HostServices::emit_host_event`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordedHostEvent {
    pub plugin_id: String,
    pub event: String,
    pub payload: Value,
    pub emitted_at_ms: i64,
}

/// Hosts declarative GPUI experience schemas, overlay notifications, host events,
/// and UI contribution registries for active plugins.
pub struct DeclarativeExperienceHost {
    schemas: SyncRwLock<BTreeMap<(String, String), StoredExperienceSchema>>,
    notifications: SyncMutex<VecDeque<RecordedOverlayNotification>>,
    events: SyncMutex<VecDeque<RecordedHostEvent>>,
    ui_contributions: SyncRwLock<BTreeMap<String, Vec<TwilightUiContribution>>>,
    // A hidden island releases the window owner but retains the last DIY configuration.
    overlay_state: SyncRwLock<(OverlayRuntimeState, Option<String>)>,
    clipboard_fallback: SyncMutex<String>,
    settings: std::sync::OnceLock<std::sync::Weak<crate::settings::SettingsStore>>,
}

impl Default for DeclarativeExperienceHost {
    fn default() -> Self {
        Self::new()
    }
}

impl DeclarativeExperienceHost {
    pub(super) fn read_clipboard(&self) -> String {
        hub_plugins::platform_clipboard_read(&self.clipboard_fallback)
    }

    pub(super) fn write_clipboard(&self, text: String) -> twilight_plugins::Result<()> {
        hub_plugins::platform_clipboard_write(&self.clipboard_fallback, text)
    }

    /// Attaches `SettingsStore` so error messages follow the active locale.
    pub fn attach_settings(&self, settings: &Arc<crate::settings::SettingsStore>) {
        let _ = self.settings.set(Arc::downgrade(settings));
    }

    fn resolved_locale(&self) -> crate::i18n::AppLocale {
        self.settings
            .get()
            .and_then(std::sync::Weak::upgrade)
            .map(|s| s.resolved_locale())
            .unwrap_or(crate::i18n::AppLocale::ZhCn)
    }

    /// Creates an empty declarative experience host store.
    pub fn new() -> Self {
        Self {
            schemas: SyncRwLock::new(BTreeMap::new()),
            notifications: SyncMutex::new(VecDeque::new()),
            events: SyncMutex::new(VecDeque::new()),
            ui_contributions: SyncRwLock::new(BTreeMap::new()),
            overlay_state: SyncRwLock::new((
                OverlayRuntimeState {
                    owner_plugin_id: None,
                    visible: false,
                    config: normalize_overlay_config(&json!({})),
                },
                None,
            )),
            clipboard_fallback: SyncMutex::new(String::new()),
            settings: std::sync::OnceLock::new(),
        }
    }

    pub fn record_ui_contribution(&self, plugin_id: &str, contribution: TwilightUiContribution) {
        let mut map = self.ui_contributions.write();
        let list = map.entry(plugin_id.to_string()).or_default();
        list.retain(|c| c.id != contribution.id);
        list.push(contribution);
    }

    pub fn clear_ui_contributions(&self, plugin_id: &str) {
        self.ui_contributions.write().remove(plugin_id);
        let _ = self.set_overlay_visible(plugin_id, false, None);
        self.schemas.write().retain(|(pid, _), _| pid != plugin_id);
    }

    pub fn list_ui_contributions(&self) -> Vec<TwilightUiContribution> {
        self.ui_contributions
            .read()
            .values()
            .flat_map(|v| v.iter().cloned())
            .collect()
    }

    pub fn overlay_visible(&self) -> bool {
        self.overlay_state.read().0.visible
    }
    pub fn overlay_state(&self) -> OverlayRuntimeState {
        self.overlay_state.read().0.clone()
    }

    pub fn set_overlay_visible(
        &self,
        plugin_id: &str,
        visible: bool,
        opts: Option<Value>,
    ) -> twilight_plugins::Result<()> {
        let mut slot = self.overlay_state.write();
        let (ov, config_owner) = &mut *slot;
        if visible {
            if let Some(owner) = ov
                .owner_plugin_id
                .as_ref()
                .filter(|owner| owner.as_str() != plugin_id)
            {
                return Err(PluginError::Runtime(match self.resolved_locale() {
                    crate::i18n::AppLocale::ZhCn => format!("灵动岛已被插件 {owner} 使用"),
                    crate::i18n::AppLocale::EnUs => {
                        format!("Dynamic Island is in use by plugin {owner}")
                    }
                }));
            }
            if let Some(config) = opts {
                ov.config = normalize_overlay_config(&config);
            } else if config_owner.as_deref() != Some(plugin_id) {
                ov.config = normalize_overlay_config(&Value::Null);
            }
            *config_owner = Some(plugin_id.to_owned());
            ov.owner_plugin_id = Some(plugin_id.to_owned());
            ov.visible = true;
        } else if ov.owner_plugin_id.as_deref() == Some(plugin_id) {
            ov.owner_plugin_id = None;
            ov.visible = false;
        }
        Ok(())
    }
    pub fn configure_overlay(
        &self,
        plugin_id: &str,
        config: &Value,
    ) -> twilight_plugins::Result<Value> {
        let mut slot = self.overlay_state.write();
        let (ov, config_owner) = &mut *slot;
        if let Some(owner) = ov
            .owner_plugin_id
            .as_ref()
            .filter(|owner| owner.as_str() != plugin_id)
        {
            return Err(PluginError::Runtime(match self.resolved_locale() {
                crate::i18n::AppLocale::ZhCn => format!("灵动岛已被插件 {owner} 使用"),
                crate::i18n::AppLocale::EnUs => {
                    format!("Dynamic Island is in use by plugin {owner}")
                }
            }));
        }
        let normalized = normalize_overlay_config(config);
        ov.config = normalized.clone();
        *config_owner = Some(plugin_id.to_owned());
        Ok(normalized)
    }

    pub fn upsert_schema(&self, plugin_id: &str, experience_id: &str, schema: ExperienceUiSchema) {
        let entry = StoredExperienceSchema {
            plugin_id: plugin_id.to_string(),
            experience_id: experience_id.to_string(),
            schema,
            updated_at_ms: now_epoch_ms(),
        };
        self.schemas
            .write()
            .insert((plugin_id.to_string(), experience_id.to_string()), entry);
    }

    pub fn push_notification(&self, notification: OverlayNotification) {
        let mut queue = self.notifications.lock();
        if queue.len() >= MAX_EXPERIENCE_OVERLAY_NOTIFICATIONS {
            queue.pop_front();
        }
        queue.push_back(RecordedOverlayNotification {
            notification,
            received_at_ms: now_epoch_ms(),
        });
    }

    pub fn record_event(&self, plugin_id: &str, event: &str, payload: Value) {
        let mut queue = self.events.lock();
        if queue.len() >= MAX_EXPERIENCE_HOST_EVENTS {
            queue.pop_front();
        }
        queue.push_back(RecordedHostEvent {
            plugin_id: plugin_id.to_string(),
            event: event.to_string(),
            payload,
            emitted_at_ms: now_epoch_ms(),
        });
    }

    /// Lists all active declarative experience schemas registered by plugins.
    pub fn list_schemas(&self) -> Vec<StoredExperienceSchema> {
        self.schemas.read().values().cloned().collect()
    }

    /// Fetches a specific experience schema if registered.
    pub fn get_schema(
        &self,
        plugin_id: &str,
        experience_id: &str,
    ) -> Option<StoredExperienceSchema> {
        self.schemas
            .read()
            .get(&(plugin_id.to_string(), experience_id.to_string()))
            .cloned()
    }

    /// Drains pending overlay notifications queued by plugins.
    pub fn drain_notifications(&self) -> Vec<RecordedOverlayNotification> {
        let mut queue = self.notifications.lock();
        queue.drain(..).collect()
    }

    /// Returns a snapshot of recent host events emitted by plugins.
    pub fn recent_events(&self) -> Vec<RecordedHostEvent> {
        self.events.lock().iter().cloned().collect()
    }
}
