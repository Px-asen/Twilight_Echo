//! Account-bound editing for the bundled NetEase library. A create plus seeding
//! is a transaction with a *receipt*, not an atomic server write: retries never
//! recreate the acknowledged playlist or resend an acknowledged 200-song batch.
use crate::{BrowseSelection, CoreError, CoreResult, ProviderBrowse, TwilightRuntime};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    sync::atomic::{AtomicBool, Ordering},
};
use twilight_plugins::INTERNAL_NCM_PLUGIN_ID as PLUGIN;
const SAFE_ID: u64 = 9_007_199_254_740_991;
fn id(v: &Value) -> Option<u64> {
    v.as_u64()
        .or_else(|| v.as_str()?.parse().ok())
        .filter(|n| (1..=SAFE_ID).contains(n))
}
fn context_error(locale: crate::i18n::AppLocale) -> CoreError {
    CoreError::Conflict(
        crate::i18n::pick(
            locale,
            "网易云账号或音源已变化，请重新打开歌单",
            "NetEase account or audio source changed; please reopen the playlist",
        )
        .into(),
    )
}
fn cancelled(cancel: &AtomicBool, locale: crate::i18n::AppLocale) -> CoreResult<()> {
    if cancel.load(Ordering::Acquire) {
        Err(CoreError::Conflict(
            crate::i18n::pick(locale, "歌单操作已停止", "Playlist operation stopped").into(),
        ))
    } else {
        Ok(())
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    user: u64,
    generation: u64,
    locale: crate::i18n::AppLocale,
}
impl Account {
    pub async fn capture(rt: &TwilightRuntime, expected: &Value) -> CoreResult<Self> {
        let locale = rt.app().resolved_locale();
        let user = id(expected).ok_or_else(|| {
            CoreError::Conflict(
                crate::i18n::pick(locale, "请先登录网易云音乐", "Please sign in to NetEase Cloud Music first")
                    .into(),
            )
        })?;
        let generation = rt
            .plugin_manager()
            .account_generation(PLUGIN, "ncm")
            .await
            .ok_or_else(|| context_error(locale))?;
        let auth = rt
            .plugin_manager()
            .invoke_provider(PLUGIN, "ncm", "checkLogin", &[], None)
            .await?;
        if auth["loggedIn"] != true || id(&auth["profile"]["userId"]) != Some(user) {
            return Err(context_error(locale));
        }
        let a = Self {
            user,
            generation,
            locale,
        };
        a.live(rt).await?;
        Ok(a)
    }
    async fn live(&self, rt: &TwilightRuntime) -> CoreResult<()> {
        if rt.plugin_manager().account_generation(PLUGIN, "ncm").await != Some(self.generation) {
            return Err(context_error(rt.app().resolved_locale()));
        }
        Ok(())
    }
    /// Only the originating, verified selection can rebind its display after this
    /// account's own durable write receipt changed the old browse stamp.
    pub async fn refresh_discovery(
        &self,
        rt: &TwilightRuntime,
        proof: &TrackProof,
        opened: &str,
        kind: crate::DiscoveryKind,
        cancel: std::sync::Arc<AtomicBool>,
    ) -> CoreResult<crate::DiscoveryContext> {
        let locale = rt.app().resolved_locale();
        if !proof
            .origin
            .as_ref()
            .is_some_and(|(session, actor)| session == opened && actor == self)
        {
            return Err(context_error(locale));
        }
        self.live(rt).await?;
        let fresh = rt
            .discovery_context(kind, Some("ncm".into()), cancel)
            .await?;
        if !fresh.logged_in
            || !fresh
                .active
                .as_ref()
                .is_some_and(|v| v.id == "ncm" && v.plugin_id == PLUGIN)
        {
            return Err(context_error(locale));
        }
        if Self::capture(rt, &self.user.into()).await? != *self {
            return Err(context_error(locale));
        }
        Ok(fresh)
    }
    pub fn matches_profile(&self, p: &Value) -> bool {
        id(&p["userId"]) == Some(self.user)
    }
    async fn inventory(&self, rt: &TwilightRuntime) -> CoreResult<Vec<Value>> {
        self.live(rt).await?;
        let read = rt
            .plugin_manager()
            .invoke_provider(PLUGIN, "ncm", "fetchUserLibrary", &[json!(true)], None)
            .await?;
        self.live(rt).await?;
        let locale = rt.app().resolved_locale();
        let liked = id(&read["likedPlaylist"]["id"]);
        Ok(read["playlists"]
            .as_array()
            .ok_or_else(|| {
                CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "网易云音乐库响应不完整",
                        "NetEase Cloud Music library response is incomplete",
                    )
                    .into(),
                )
            })?
            .iter()
            .filter(|v| id(&v["id"]).is_some_and(|i| Some(i) != liked))
            .cloned()
            .collect())
    }
    async fn verify_target(
        &self,
        rt: &TwilightRuntime,
        wanted: u64,
        owned: bool,
    ) -> CoreResult<()> {
        let locale = rt.app().resolved_locale();
        if !self
            .inventory(rt)
            .await?
            .iter()
            .any(|p| id(&p["id"]) == Some(wanted) && p["owned"].as_bool() == Some(owned))
        {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "歌单已不存在或归属已变化，请刷新音乐库",
                    "Playlist no longer exists or ownership changed; please refresh Library",
                )
                .into(),
            ));
        }
        Ok(())
    }
    async fn write(
        &self,
        rt: &TwilightRuntime,
        method: &str,
        mut args: Vec<Value>,
        key: &str,
        cancel: &AtomicBool,
    ) -> CoreResult<Value> {
        let locale = rt.app().resolved_locale();
        self.live(rt).await?;
        cancelled(cancel, locale)?;
        // Already-issued writes may commit even if navigation changes. Keep the
        // provider's idempotency context and serialized host write key together.
        args.push(json!({"idempotencyKey":key}));
        let ack = rt
            .plugin_manager()
            .invoke_provider(PLUGIN, "ncm", method, &args, Some(key))
            .await?;
        self.live(rt).await?;
        if ack == false {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "网易云未确认歌单修改",
                    "NetEase did not confirm playlist change",
                )
                .into(),
            ));
        }
        Ok(ack)
    }
    pub async fn remove_playlist(
        &self,
        rt: &TwilightRuntime,
        target: &Value,
        owned: bool,
        key: &str,
        cancel: &AtomicBool,
    ) -> CoreResult<()> {
        let pid = id(target).ok_or_else(|| {
            CoreError::invalid_arg(crate::i18n::pick(
                rt.app().resolved_locale(),
                "歌单标识无效",
                "Invalid playlist ID",
            ))
        })?;
        // Refresh the official provider's ownership index. Its deletePlaylist
        // method deletes an owned list but unsubscribes from someone else's.
        self.verify_target(rt, pid, owned).await?;
        self.write(rt, "deletePlaylist", vec![pid.into()], key, cancel)
            .await?;
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditKind {
    Create,
    Add,
    Remove,
}
#[derive(Clone, Debug, Default)]
pub struct TrackProof {
    ids: Vec<u64>,
    origin: Option<(String, Account)>,
}
impl TrackProof {
    pub fn count(&self) -> usize {
        self.ids.len()
    }
    pub fn from_tracks<'a>(rows: impl IntoIterator<Item = &'a Value>) -> Self {
        let mut seen = HashSet::new();
        Self {
            origin: None,
            ids: rows
                .into_iter()
                .filter_map(|r| {
                    r["ncmSongId"]
                        .as_u64()
                        .filter(|n| (1..=SAFE_ID).contains(n))
                })
                .filter(|n| seen.insert(*n))
                .collect(),
        }
    }
    pub async fn from_browse(
        rt: &TwilightRuntime,
        scope: &ProviderBrowse,
        selection: &BrowseSelection,
        account: &Account,
        cancel: &AtomicBool,
    ) -> CoreResult<Self> {
        let locale = rt.app().resolved_locale();
        if scope.provider != "ncm" || scope.plugin != PLUGIN {
            return Err(context_error(locale));
        }
        account.live(rt).await?;
        let anchor = rt
            .provider_browse_window(scope, selection.row, 1, &selection.order, cancel)
            .await?;
        if !anchor
            .items
            .first()
            .is_some_and(|t| t["id"] == selection.track_id)
        {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "选中的歌曲已变化，请重新选择",
                    "Selected track changed; please re-select",
                )
                .into(),
            ));
        }
        let mut previous = 0;
        let mut seen = HashSet::new();
        let mut ids = vec![];
        for range in &selection.ranges {
            if range.start < previous || range.start >= range.end || range.end > anchor.total {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "选区已变化，请重新选择",
                        "Selection changed; please re-select",
                    )
                    .into(),
                ));
            }
            previous = range.end;
            let mut i = range.start;
            while i < range.end {
                cancelled(cancel, locale)?;
                let limit = (range.end - i).min(200);
                let page = rt
                    .provider_browse_window(scope, i, limit, &selection.order, cancel)
                    .await?;
                if page.items.is_empty() || page.items.len() > limit {
                    return Err(CoreError::Conflict(
                        crate::i18n::pick(
                            locale,
                            "音源分页未前进",
                            "Provider pagination did not advance",
                        )
                        .into(),
                    ));
                }
                i += page.items.len();
                ids.extend(
                    Self::from_tracks(&page.items)
                        .ids
                        .into_iter()
                        .filter(|v| seen.insert(*v)),
                );
            }
        }
        if ids.is_empty() {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "所选曲目没有可写入网易云歌单的歌曲 ID",
                "Selected tracks have no song IDs writable to a NetEase playlist",
            )));
        }
        account.live(rt).await?;
        Ok(Self {
            ids,
            origin: Some((scope.id.clone(), account.clone())),
        })
    }
}
#[derive(Clone, Debug)]
pub struct Draft {
    pub kind: EditKind,
    account: Account,
    nonce: String,
    ids: Vec<u64>,
    pub acknowledged: usize,
    pub created: Option<Value>,
    target: Option<u64>,
    name: String,
}
impl Draft {
    pub fn new(
        account: Account,
        kind: EditKind,
        proof: TrackProof,
        target: Option<&Value>,
    ) -> CoreResult<Self> {
        let locale = account.locale;
        if kind != EditKind::Create && proof.ids.is_empty() {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "所选曲目没有可写入网易云歌单的歌曲 ID",
                "Selected tracks have no song IDs writable to a NetEase playlist",
            )));
        }
        let target = match target {
            Some(v) => Some(id(v).ok_or_else(|| {
                CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "无效歌单标识",
                    "Invalid playlist ID",
                ))
            })?),
            None => None,
        };
        if kind != EditKind::Create && target.is_none() {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "请选择目标歌单",
                "Please select a target playlist",
            )));
        }
        Ok(Self {
            kind,
            account,
            nonce: uuid::Uuid::new_v4().to_string(),
            ids: proof.ids,
            acknowledged: 0,
            created: None,
            target,
            name: String::new(),
        })
    }
    pub fn count(&self) -> usize {
        self.ids.len()
    }
    pub fn target(&self) -> Option<u64> {
        self.target
    }
    pub async fn submit(
        &mut self,
        rt: &TwilightRuntime,
        name: &str,
        cancel: &AtomicBool,
    ) -> CoreResult<()> {
        let locale = rt.app().resolved_locale();
        self.account.live(rt).await?;
        cancelled(cancel, locale)?;
        let creating = self.kind == EditKind::Create && self.created.is_none();
        if creating {
            let name = name.trim();
            if name.is_empty() || name.encode_utf16().count() > 50 {
                return Err(CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "歌单名称须为 1 至 50 个字符",
                    "Playlist name must be 1 to 50 characters",
                )));
            }
            if self.name != name {
                self.nonce = uuid::Uuid::new_v4().to_string();
                self.name = name.to_owned()
            }
            let v = self
                .account
                .write(
                    rt,
                    "createPlaylist",
                    vec![name.into(), json!({"privacy":0})],
                    &format!("{}:create", self.nonce),
                    cancel,
                )
                .await?;
            let pid = id(&v["id"]).ok_or_else(|| {
                CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "未收到新歌单 ID，请先刷新音乐库核实",
                        "New playlist ID not received; please refresh Library to verify",
                    )
                    .into(),
                )
            })?;
            self.target = Some(pid);
            self.created = Some(v);
        }
        if self.ids.is_empty() {
            return Ok(());
        }
        let pid = self.target.ok_or_else(|| {
            CoreError::Conflict(
                crate::i18n::pick(locale, "目标歌单未确认", "Target playlist not confirmed").into(),
            )
        })?;
        if !creating {
            self.account.verify_target(rt, pid, true).await?;
        }
        let method = if self.kind == EditKind::Remove {
            "removeTracksFromPlaylist"
        } else {
            "addTracksToPlaylist"
        };
        while self.acknowledged < self.ids.len() {
            let end = (self.acknowledged + 200).min(self.ids.len());
            let key = format!("{}:{method}:{}", self.nonce, self.acknowledged);
            self.account
                .write(
                    rt,
                    method,
                    vec![pid.into(), json!(self.ids[self.acknowledged..end])],
                    &key,
                    cancel,
                )
                .await?;
            self.acknowledged = end;
        }
        Ok(())
    }
}
