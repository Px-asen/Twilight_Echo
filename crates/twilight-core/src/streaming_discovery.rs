//! Account-bound home recommendations and public playlist discovery from active plugins.
use super::{
    ProviderBrowseWindow, TwilightRuntime, music_search::cancellation,
    provider_library::collection_source_for,
};
use crate::{CoreError, CoreResult};
use serde_json::{Value, json};
use std::{
    sync::{Arc, atomic::{AtomicBool, Ordering}},
    time::{Duration, Instant},
};
use twilight_plugins::types::{
    ProviderStreamingSection as Section, TwilightMediaProviderCapability as Cap,
    TwilightMediaProviderRegistration as Provider,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiscoveryKind {
    Home,
    Discover,
}

#[derive(Clone, Debug)]
pub struct DiscoveryContext {
    pub options: Vec<Provider>,
    pub active: Option<Provider>,
    pub logged_in: bool,
    pub warning: Option<String>,
    stamp: String,
    principal: Value,
}
impl DiscoveryContext {
    pub fn playlist_cache_context(&self) -> Option<String> {
        let p = self.active.as_ref()?;
        (!self.stamp.is_empty()).then(|| {
            json!([p.plugin_id, p.id, self.stamp, self.logged_in, self.principal]).to_string()
        })
    }

    pub fn supports(&self, m: &str) -> bool {
        self.active.as_ref().is_some_and(|p| has(p, m))
    }
    fn provider(&self) -> CoreResult<&Provider> {
        self.provider_for(crate::i18n::AppLocale::ZhCn)
    }
    fn provider_for(&self, locale: crate::i18n::AppLocale) -> CoreResult<&Provider> {
        self.active
            .as_ref()
            .ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(locale, "没有可用音源", "No audio source available").into(),
                )
            })
    }
    pub fn home_locked(&self) -> bool {
        !self.logged_in
            && self
                .active
                .as_ref()
                .and_then(|p| p.ui.as_ref()?.streaming_home.as_ref()?.requires_login)
                != Some(false)
    }
}
fn has(p: &Provider, m: &str) -> bool {
    p.supported_methods.iter().any(|v| v == m)
}
fn sections(p: &Provider) -> impl Iterator<Item = &Section> {
    p.ui.iter()
        .filter_map(|u| u.streaming_sections.as_ref())
        .flatten()
        .filter(|s| has(p, &s.method))
        .take(3)
}
#[derive(Clone, Debug, Default)]
pub struct DiscoveryListing {
    pub items: Vec<Value>,
    pub total: usize,
    pub offset: usize,
    pub has_more: bool,
    pub before: i64,
}
pub(super) struct DiscoveryLanding {
    stamp: String,
    provider: String,
    fetched_at: Instant,
    listing: DiscoveryListing,
}

const DISCOVERY_LANDING_TTL: Duration = Duration::from_secs(60);

impl DiscoveryListing {
    pub fn append(&mut self, next: Self) {
        let mut ids: std::collections::HashSet<String> =
            self.items.iter().map(|v| v["id"].to_string()).collect();
        self.items.extend(
            next.items
                .into_iter()
                .filter(|v| ids.insert(v["id"].to_string())),
        );
        self.total = next.total;
        self.before = next.before;
        self.has_more = next.has_more;
    }
}
#[derive(Clone, Debug)]
pub struct HomeSection {
    pub definition: Section,
    pub tracks: Arc<[Value]>,
    pub error: Option<String>,
}
#[derive(Clone, Debug, Default)]
pub struct HomeFeed {
    pub sections: Vec<HomeSection>,
    pub playlists: Vec<Value>,
    pub charts: Vec<Value>,
    pub error: Option<String>,
    pub chart_error: Option<String>,
}
#[allow(dead_code)]
fn array(v: Value, what: &str) -> CoreResult<Vec<Value>> {
    array_for(v, what, crate::i18n::AppLocale::ZhCn)
}
fn array_for(v: Value, what: &str, locale: crate::i18n::AppLocale) -> CoreResult<Vec<Value>> {
    match v {
        Value::Array(items) => Ok(items),
        _ => Err(CoreError::Conflict(match locale {
            crate::i18n::AppLocale::ZhCn => format!("音源返回的{what}无效"),
            crate::i18n::AppLocale::EnUs => format!("Provider returned invalid {what}"),
        })),
    }
}
impl TwilightRuntime {
    pub async fn discovery_context(
        &self,
        kind: DiscoveryKind,
        preferred: Option<String>,
        cancel: Arc<AtomicBool>,
    ) -> CoreResult<DiscoveryContext> {
        self.discovery_context_for(preferred,cancel,kind==DiscoveryKind::Home,|p|match kind {
            DiscoveryKind::Home=>sections(p).next().is_some(),DiscoveryKind::Discover=>has(p,"fetchDiscoveryPlaylists"),
        }).await
    }
    async fn discovery_context_for(&self, preferred:Option<String>, cancel:Arc<AtomicBool>, show_login_warning:bool,
            eligible:impl Fn(&Provider)->bool+Send)->CoreResult<DiscoveryContext> {
        let (p,warnings)=self.collection_sources(cancel.clone()).await?;
        let options:Vec<_>=p.into_iter().filter(eligible).collect();
        let requested =
            preferred.unwrap_or_else(|| self.app.settings().snapshot().streaming_active_provider);
        let active = options
            .iter()
            .find(|p| p.id == requested)
            .or(options.first())
            .cloned();
        let mut ctx = DiscoveryContext {
            options,
            active,
            stamp: String::new(),
            principal: Value::Null,
            logged_in: false,
            warning: None,
        };
        let locale = self.app.resolved_locale();
        if let Some(p) = &ctx.active {
            let (reg, stamp) = self
                .plugin_manager
                .browse_identity(&p.id)
                .await?
                .ok_or_else(|| {
                    CoreError::NotFound(
                        crate::i18n::pick(locale, "音源不可用", "Audio source is unavailable")
                            .into(),
                    )
                })?;
            if reg.plugin_id != p.plugin_id {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "音源已更换，请重试",
                        "Audio source changed; please retry",
                    )
                    .into(),
                ));
            }
            ctx.stamp = stamp;
            if !p.capabilities.contains(&Cap::Login) {
                ctx.logged_in = true
            } else if has(p, "checkLogin") {
                // Public discovery must remain available when the login endpoint is offline.
                match self.discovery_read(&ctx, "checkLogin", &[], &cancel).await {
                    Ok(v) => {
                        ctx.logged_in = v["loggedIn"] == true;
                        ctx.principal = v["profile"]["userId"].clone();
                    }
                    Err(e) if show_login_warning => ctx.warning = Some(e.to_string()),
                    Err(_) => {}
                }
            }
        } else {
            ctx.warning = warnings.into_iter().next();
        }
        Ok(ctx)
    }
    async fn discovery_read(
        &self,
        ctx: &DiscoveryContext,
        method: &str,
        args: &[Value],
        cancel: &AtomicBool,
    ) -> CoreResult<Value> {
        let locale = self.app.resolved_locale();
        let p = ctx.provider_for(locale)?;
        self.check_discovery_identity(ctx, p).await?;
        // A section's UI descriptor may choose a read method, not elevate a provider's
        // declared capabilities or dispatch a write while opening the home page.
        let need = match method {
            "checkLogin" => Some(Cap::Login),
            "fetchPlaylistCategories"
            | "fetchDiscoveryPlaylists"
            | "fetchHighQualityPlaylists"
            | "fetchToplists"
            | "fetchPlaylistTracks"
            | "fetchPlaylistTracksPage"
            | "fetchAlbumTracks"
            | "fetchAlbumIdentity"
            | "fetchAlbumMetadata"
            | "fetchIntelligenceList" => Some(Cap::Playlist),
            m if m.starts_with("fetch") => Some(Cap::Library),
            m if m.starts_with("search") => Some(Cap::Search),
            _ => None,
        };
        if !has(p, method) || !need.is_some_and(|c| p.capabilities.contains(&c)) {
            return Err(CoreError::NotFound(match locale {
                crate::i18n::AppLocale::ZhCn => format!("{} 暂不支持此操作", p.name),
                crate::i18n::AppLocale::EnUs => {
                    format!("{} does not support this operation yet", p.name)
                }
            }));
        }
        let v = tokio::select! {biased;_=cancellation(cancel)=>return Err(CoreError::Conflict(crate::i18n::pick(locale, "浏览操作已取消", "Browse operation cancelled").into())),res=self.plugin_manager.invoke_provider(&p.plugin_id,&p.id,method,args,None)=>res?};
        self.check_discovery_identity(ctx, p).await?;
        Ok(v)
    }

    async fn check_discovery_identity(&self, ctx: &DiscoveryContext, p: &Provider) -> CoreResult<()> {
        if self
            .plugin_manager
            .browse_identity(&p.id)
            .await?
            .is_some_and(|(reg, stamp)| stamp == ctx.stamp && reg.plugin_id == p.plugin_id)
        {
            return Ok(());
        }
        Err(CoreError::Conflict(
            crate::i18n::pick(
                self.app.resolved_locale(),
                "账号或音源已变化，请重新打开页面",
                "Account or audio source changed; please reopen the page",
            )
            .into(),
        ))
    }

    pub async fn discovery_catalogue(
        &self,
        ctx: &DiscoveryContext,
        cancel: &AtomicBool,
    ) -> CoreResult<Value> {
        if ctx.supports("fetchPlaylistCategories") {
            self.discovery_read(ctx, "fetchPlaylistCategories", &[], cancel)
                .await
        } else {
            Ok(json!({"hotTags":[],"groups":[]}))
        }
    }
    /// Read the Discover tab's default first page. Explicit refresh always fetches a new page.
    pub async fn discovery_landing(
        &self,
        ctx: &DiscoveryContext,
        force: bool,
        cancel: &AtomicBool,
    ) -> CoreResult<DiscoveryListing> {
        let locale = self.app.resolved_locale();
        let provider = ctx.provider_for(locale)?;
        self.check_discovery_identity(ctx, provider).await?;
        if cancel.load(Ordering::Acquire) {
            return Err(CoreError::Conflict(
                crate::i18n::pick(locale, "浏览操作已取消", "Browse operation cancelled").into(),
            ));
        }
        if !force {
            let cached = self.discovery_landing.lock();
            if let Some(entry) = cached.as_ref().filter(|entry| {
                entry.provider == provider.id
                    && entry.stamp == ctx.stamp
                    && entry.fetched_at.elapsed() < DISCOVERY_LANDING_TTL
            }) {
                return Ok(entry.listing.clone());
            }
        }
        let fetched_at = Instant::now();
        let listing = self.discovery_page(ctx, "全部", false, false, 0, cancel).await?;
        if !cancel.load(Ordering::Acquire) {
            let mut cached = self.discovery_landing.lock();
            if cached.as_ref().is_none_or(|entry| entry.fetched_at <= fetched_at) {
                *cached = Some(DiscoveryLanding {
                    stamp: ctx.stamp.clone(),
                    provider: provider.id.clone(),
                    fetched_at,
                    listing: listing.clone(),
                });
            }
        }
        Ok(listing)
    }

    pub async fn discovery_page(
        &self,
        ctx: &DiscoveryContext,
        tag: &str,
        newest: bool,
        hq: bool,
        cursor: usize,
        cancel: &AtomicBool,
    ) -> CoreResult<DiscoveryListing> {
        let mut data = if hq {
            self.discovery_read(
                ctx,
                "fetchHighQualityPlaylists",
                &[json!(tag), json!(30), json!(cursor)],
                cancel,
            )
            .await?
        } else {
            self.discovery_read(
                ctx,
                "fetchDiscoveryPlaylists",
                &[
                    json!(tag),
                    json!(if newest { "new" } else { "hot" }),
                    json!(30),
                    json!(cursor),
                ],
                cancel,
            )
            .await?
        };
        let locale = self.app.resolved_locale();
        let items = array_for(
            data["items"].take(),
            crate::i18n::pick(locale, "歌单列表", "playlist list"),
            locale,
        )?;
        let before = data["lasttime"].as_i64().unwrap_or_default();
        let more = data["hasMore"].as_bool().unwrap_or(false);
        if hq && more && (before <= 0 || cursor > 0 && before as usize >= cursor) {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "精品歌单分页未前进",
                    "Featured playlist pagination did not advance",
                )
                .into(),
            ));
        }
        Ok(DiscoveryListing {
            items,
            total: data["total"].as_u64().unwrap_or_default() as usize,
            offset: data["offset"].as_u64().unwrap_or(cursor as u64) as usize,
            has_more: more,
            before,
        })
    }
    pub async fn discovery_home(
        self: &Arc<Self>,
        ctx: &DiscoveryContext,
        force: bool,
        cancel: Arc<AtomicBool>,
    ) -> CoreResult<HomeFeed> {
        let locale = self.app.resolved_locale();
        let p = ctx.provider_for(locale)?;
        let locked = ctx.home_locked();
        let mut tasks = tokio::task::JoinSet::new();
        for (i, def) in sections(p).filter(|_| !locked).cloned().enumerate() {
            let (rt, c, f) = (self.clone(), ctx.clone(), cancel.clone());
            tasks.spawn(async move {
                let tracks = if def.requires_login == Some(true) && !c.logged_in {
                    Ok(Vec::new())
                } else {
                    rt.discovery_read(&c, &def.method, def.args.as_deref().unwrap_or_default(), &f)
                        .await
                        .and_then(|v| {
                            array_for(
                                v,
                                crate::i18n::pick(locale, "推荐歌曲", "recommended tracks"),
                                locale,
                            )
                        })
                };
                let (tracks, error) = match tracks {
                    Ok(v) => (v, None),
                    Err(e) => (vec![], Some(e.to_string())),
                };
                (
                    i,
                    HomeSection {
                        definition: def,
                        tracks: tracks.into(),
                        error,
                    },
                )
            });
        }
        let play = async {
            if !locked && has(p, "fetchRecommendPlaylists") {
                self.discovery_read(ctx, "fetchRecommendPlaylists", &[], &cancel)
                    .await
                    .and_then(|v| {
                        array_for(
                            v,
                            crate::i18n::pick(locale, "推荐歌单", "recommended playlists"),
                            locale,
                        )
                    })
            } else {
                Ok(vec![])
            }
        };
        let charts = async {
            if p.id == "ncm" && has(p, "fetchToplists") {
                self.discovery_read(ctx, "fetchToplists", &[json!(force)], &cancel)
                    .await
                    .and_then(|v| {
                        array_for(
                            v,
                            crate::i18n::pick(locale, "排行榜", "charts"),
                            locale,
                        )
                    })
            } else {
                Ok(vec![])
            }
        };
        let (play, charts) = tokio::join!(play, charts);
        let mut ordered = Vec::new();
        while let Some(r) = tasks.join_next().await {
            ordered.push(r.map_err(|e| CoreError::Conflict(e.to_string()))?)
        }
        ordered.sort_by_key(|v| v.0);
        let mut feed = HomeFeed {
            sections: ordered.into_iter().map(|v| v.1).collect(),
            ..Default::default()
        };
        match play {
            Ok(v) => feed.playlists = v,
            Err(e) => feed.error = Some(e.to_string()),
        }
        match charts {
            Ok(v) => feed.charts = v,
            Err(e) => feed.chart_error = Some(e.to_string()),
        }
        if feed.error.is_none()
            && feed.sections.iter().all(|s| s.tracks.is_empty())
            && feed.playlists.is_empty()
        {
            feed.error = feed.sections.iter().find_map(|s| s.error.clone());
        }
        Ok(feed)
    }
    pub async fn discovery_charts(
        &self,
        ctx: &DiscoveryContext,
        force: bool,
        cancel: &AtomicBool,
    ) -> CoreResult<Vec<Value>> {
        let locale = self.app.resolved_locale();
        array_for(
            self.discovery_read(ctx, "fetchToplists", &[json!(force)], cancel)
                .await?,
            crate::i18n::pick(locale, "排行榜", "charts"),
            locale,
        )
    }
    pub async fn discovery_chart_tracks(
        &self,
        ctx: &DiscoveryContext,
        id: Value,
        cancel: &AtomicBool,
    ) -> CoreResult<Vec<Value>> {
        let locale = self.app.resolved_locale();
        array_for(
            self.discovery_read(ctx, "fetchPlaylistTracks", &[id, Value::Bool(true)], cancel)
                .await?,
            crate::i18n::pick(locale, "榜单歌曲", "chart tracks"),
            locale,
        )
    }
    pub async fn discovery_chart_can_play(
        &self,
        ctx: &DiscoveryContext,
        cancel: &AtomicBool,
    ) -> CoreResult<bool> {
        Ok(self.discovery_read(ctx, "checkLogin", &[], cancel).await?["loggedIn"] == true)
    }
    pub async fn open_discovery_card(
        &self,
        ctx: &DiscoveryContext,
        card: &Value,
        force: bool,
        cancel: &AtomicBool,
    ) -> CoreResult<ProviderBrowseWindow> {
        let locale = self.app.resolved_locale();
        let id = &card["id"];
        if !id.is_string() && !id.is_number() {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "歌单标识无效",
                "Invalid playlist ID",
            )));
        }
        let source = collection_source_for(ctx.provider_for(locale)?, "playlists", id, force, locale)?;
        self.open_browse_for(source, Some(&ctx.stamp), cancel).await
    }
    pub async fn open_discovery_section(
        &self,
        ctx: &DiscoveryContext,
        tracks: &[Value],
        cancel: &AtomicBool,
    ) -> CoreResult<ProviderBrowseWindow> {
        self.seed_discovery(&ctx.provider()?.id, &ctx.stamp, tracks, cancel)
            .await
    }
}

#[path = "discovery_stations.rs"]
mod stations;

#[path="online_dashboard.rs"] mod online_dashboard;
pub use online_dashboard::DashboardFeed;

#[path = "discovery_entities.rs"]
mod entities;
