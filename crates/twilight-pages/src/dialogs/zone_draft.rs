use super::*;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ZoneModalZoneItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub output_label: String,
    #[serde(default)]
    pub connected: bool,
    #[serde(default)]
    pub group_id: Option<String>,
    #[serde(default)]
    pub peer_name: Option<String>,
    #[serde(default)]
    pub peer_configured: bool,
    #[serde(default)]
    pub adaptive_supported: bool,
    #[serde(default)]
    pub queue_total: usize,
    #[serde(default)]
    pub track_title: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ZoneModalGroupMemberSummary {
    #[serde(default)]
    pub zone_id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub removed: bool,
    #[serde(default)]
    pub return_track_title: Option<String>,
    #[serde(default)]
    pub return_queue_index: usize,
    #[serde(default)]
    pub return_queue_total: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ZoneModalGroupItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub member_ids: Vec<String>,
    #[serde(default)]
    pub members: Vec<ZoneModalGroupMemberSummary>,
    #[serde(default)]
    pub queue_total: usize,
    #[serde(default)]
    pub current_track_title: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ZoneModalDraft {
    #[serde(default)]
    pub zones: Vec<ZoneModalZoneItem>,
    #[serde(default)]
    pub sync_groups: Vec<ZoneModalGroupItem>,
    #[serde(default)]
    pub target_zone_id: String,
    #[serde(default)]
    pub target_group_id: String,
    #[serde(default)]
    pub invitation_input: String,
    #[serde(default)]
    pub attempted: bool,
    #[serde(default)]
    pub handoff_target_id: Option<String>,
    #[serde(default)]
    pub replace_confirmed: bool,
    #[serde(default)]
    pub resume_playback: bool,
    #[serde(default)]
    pub selected_member_ids: Vec<String>,
    #[serde(default)]
    pub delays_ms: BTreeMap<String, u16>,
    #[serde(default)]
    pub source_zone_id: Option<String>,
    #[serde(default)]
    pub busy: bool,
    #[serde(default)]
    pub error: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ZoneDialogAction {
    UpdateName(String),
    UpdateInvitation(String),
    PickSuggestion(String),
    SelectHandoffTarget(String),
    ToggleReplace(bool),
    ToggleResume(bool),
    ToggleComposerMember(String),
    SetComposerDelay(String, u16),
    SelectComposerSource(String),
}

pub(crate) fn zone_member_readiness_for(
    zone_id: &str,
    connected: bool,
    peer_configured: bool,
    adaptive_supported: bool,
    locale: UiLocale,
) -> (bool, &'static str) {
    if zone_id == "local" && !peer_configured {
        return (false, l(locale, "需要输出桥", "Bridge Required"));
    }
    if peer_configured && !connected {
        return (false, l(locale, "输出桥离线", "Bridge Offline"));
    }
    if !peer_configured {
        return (false, l(locale, "未配对输出桥", "Bridge Unpaired"));
    }
    if connected && adaptive_supported {
        return (true, l(locale, "可同步", "Sync Ready"));
    }
    (
        false,
        l(locale, "不支持时钟自适应", "Adaptive Clock Unsupported"),
    )
}

impl ZoneModalDraft {
    pub fn find_zone(&self, id: &str) -> Option<&ZoneModalZoneItem> {
        self.zones.iter().find(|z| z.id == id)
    }

    pub fn effective_target_zone(&self) -> Option<&ZoneModalZoneItem> {
        if !self.target_zone_id.is_empty() {
            self.find_zone(&self.target_zone_id)
        } else {
            self.zones.first()
        }
    }

    pub fn effective_target_group(&self) -> Option<&ZoneModalGroupItem> {
        if !self.target_group_id.is_empty() {
            self.sync_groups
                .iter()
                .find(|g| g.id == self.target_group_id)
        } else {
            self.sync_groups.first()
        }
    }

    pub fn validate_create(&self, name_input: &str) -> Result<(), String> {
        self.validate_create_for(name_input, UiLocale::ZhCn)
    }

    pub fn validate_create_for(&self, name_input: &str, locale: UiLocale) -> Result<(), String> {
        if let Some(blocked) =
            zone_create_blocked_reason_for(self.zones.len(), ZONE_MAX_LIMIT, locale)
        {
            return Err(blocked);
        }
        let taken: Vec<String> = self.zones.iter().map(|z| z.name.clone()).collect();
        if let Some(issue) = validate_zone_name_for(name_input, &taken, locale) {
            return Err(issue);
        }
        let preview = parse_bridge_invitation_preview_for(&self.invitation_input, locale);
        if let Some(err) = preview.error {
            return Err(err);
        }
        Ok(())
    }

    pub fn validate_connect(&self) -> Result<(), String> {
        self.validate_connect_for(UiLocale::ZhCn)
    }

    pub fn validate_connect_for(&self, locale: UiLocale) -> Result<(), String> {
        if !self.zones.is_empty() && self.effective_target_zone().is_none() {
            return Err(l(locale, "未找到目标声区", "Target zone not found").to_string());
        }
        let zone_id = self
            .effective_target_zone()
            .map(|z| z.id.as_str())
            .unwrap_or(self.target_zone_id.as_str());
        if let Some(blocked) = zone_connect_blocked_reason_for(zone_id, locale) {
            return Err(blocked);
        }
        if self.invitation_input.trim().is_empty() {
            return Err(l(
                locale,
                "请粘贴输出桥邀请",
                "Please paste a bridge invitation",
            )
            .to_string());
        }
        let preview = parse_bridge_invitation_preview_for(&self.invitation_input, locale);
        if !preview.valid {
            return Err(preview
                .error
                .unwrap_or_else(|| invalid_bridge_invitation_msg(locale).to_string()));
        }
        Ok(())
    }

    pub fn validate_remove(&self) -> Result<(), String> {
        self.validate_remove_for(UiLocale::ZhCn)
    }

    pub fn validate_remove_for(&self, locale: UiLocale) -> Result<(), String> {
        let Some(zone) = self.effective_target_zone() else {
            return Err(l(locale, "未找到目标声区", "Target zone not found").to_string());
        };
        if let Some(blocked) =
            zone_remove_blocked_reason_for(&zone.id, zone.group_id.as_deref(), locale)
        {
            return Err(blocked);
        }
        Ok(())
    }

    pub fn validate_handoff(&self) -> Result<(), String> {
        self.validate_handoff_for(UiLocale::ZhCn)
    }

    pub fn validate_handoff_for(&self, locale: UiLocale) -> Result<(), String> {
        let Some(source) = self.effective_target_zone() else {
            return Err(l(
                locale,
                "源声区已不存在，请刷新后重试",
                "Source zone no longer exists; please refresh and retry",
            )
            .to_string());
        };
        if let Some(issue) = handoff_source_issue_for(
            &source.name,
            source.group_id.as_deref(),
            source.queue_total,
            locale,
        ) {
            return Err(issue);
        }
        let Some(tid) = self.handoff_target_id.as_deref() else {
            return Err(l(
                locale,
                "请选择接力的目标声区",
                "Please select a target zone for handoff",
            )
            .to_string());
        };
        if tid == source.id {
            return Err(l(
                locale,
                "请选择另一个声区作为目标",
                "Please choose another zone as the target",
            )
            .to_string());
        }
        let Some(target) = self.find_zone(tid) else {
            return Err(l(
                locale,
                "目标声区已不存在，请刷新后重试",
                "Target zone no longer exists; please refresh and retry",
            )
            .to_string());
        };
        if let Some(issue) = handoff_target_issue_for(target.group_id.as_deref(), locale) {
            return Err(if locale.is_en() {
                format!("\"{}\" {issue}", target.name)
            } else {
                format!("「{}」{issue}", target.name)
            });
        }
        if handoff_needs_replace(target.queue_total) && !self.replace_confirmed {
            return Err(if locale.is_en() {
                format!(
                    "Please confirm replacing \"{}\"'s current queue first",
                    target.name
                )
            } else {
                format!("请先确认替换「{}」当前的队列", target.name)
            });
        }
        Ok(())
    }

    pub fn validate_composer(&self, name_input: &str) -> Result<(String, String), String> {
        self.validate_composer_for(name_input, UiLocale::ZhCn)
    }

    pub fn validate_composer_for(
        &self,
        name_input: &str,
        locale: UiLocale,
    ) -> Result<(String, String), String> {
        let unique: BTreeSet<&str> = self
            .selected_member_ids
            .iter()
            .map(String::as_str)
            .collect();
        if unique.len() != self.selected_member_ids.len() {
            return Err(l(
                locale,
                "同一个声区只能选择一次",
                "The same zone can only be selected once",
            )
            .to_string());
        }
        if unique.len() < ZONE_GROUP_MIN_MEMBERS {
            return Err(if locale.is_en() {
                format!("Select at least {ZONE_GROUP_MIN_MEMBERS} zones")
            } else {
                format!("至少选择 {ZONE_GROUP_MIN_MEMBERS} 个声区")
            });
        }
        if unique.len() > ZONE_GROUP_MAX_MEMBERS {
            return Err(if locale.is_en() {
                format!("Select at most {ZONE_GROUP_MAX_MEMBERS} zones")
            } else {
                format!("最多选择 {ZONE_GROUP_MAX_MEMBERS} 个声区")
            });
        }
        let mut member_names = Vec::with_capacity(unique.len());
        for zid in &self.selected_member_ids {
            let Some(zone) = self.find_zone(zid) else {
                return Err(l(
                    locale,
                    "所选声区已不存在，请刷新后重试",
                    "Selected zone no longer exists; please refresh and retry",
                )
                .to_string());
            };
            if zone.group_id.is_some() {
                return Err(if locale.is_en() {
                    format!("\"{}\" is already in a sync group", zone.name)
                } else {
                    format!("「{}」已在同步组中", zone.name)
                });
            }
            let delay = self.delays_ms.get(zid).copied().unwrap_or(0);
            if delay > ZONE_DOWNSTREAM_DELAY_MAX_MS {
                return Err(if locale.is_en() {
                    format!(
                        "Downstream delay for \"{}\" must be between 0–{ZONE_DOWNSTREAM_DELAY_MAX_MS} ms",
                        zone.name
                    )
                } else {
                    format!(
                        "「{}」的下游延迟需在 0–{ZONE_DOWNSTREAM_DELAY_MAX_MS} ms 之间",
                        zone.name
                    )
                });
            }
            member_names.push(zone.name.as_str());
        }
        let effective_source = self
            .source_zone_id
            .as_deref()
            .filter(|sid| {
                unique.contains(*sid) && self.find_zone(sid).is_some_and(|z| z.queue_total > 0)
            })
            .or_else(|| {
                self.selected_member_ids
                    .iter()
                    .map(String::as_str)
                    .find(|sid| self.find_zone(sid).is_some_and(|z| z.queue_total > 0))
            });
        let Some(src_id) = effective_source else {
            return Err(l(
                locale,
                "所选声区的队列都是空的，先为其中一个选择音乐",
                "All selected zones have empty queues; select music for one first",
            )
            .to_string());
        };
        let suggested = default_group_name(&member_names);
        let final_name = if name_input.trim().is_empty() {
            suggested
        } else {
            name_input.trim().to_string()
        };
        if final_name.is_empty() {
            return Err(l(locale, "请输入组名", "Please enter a group name").to_string());
        }
        if final_name.contains('\0') {
            return Err(l(
                locale,
                "组名包含无效字符",
                "Group name contains invalid characters",
            )
            .to_string());
        }
        if final_name.chars().count() > ZONE_NAME_MAX_CHARS {
            return Err(if locale.is_en() {
                format!("Group name can be at most {ZONE_NAME_MAX_CHARS} characters")
            } else {
                format!("组名最多 {ZONE_NAME_MAX_CHARS} 个字符")
            });
        }
        Ok((final_name, src_id.to_string()))
    }
}
