//! Provider-backed local-home dashboard. The streaming tab is a separate surface: it can show
//! all sections. The dashboard requests only the first eligible song rail and one playlist rail.
use super::*;
#[derive(Clone, Debug)]
pub struct DashboardFeed {
    pub songs: Result<(String, Vec<Value>), String>,
    pub playlists: Result<(String, Vec<Value>), String>,
    pub warning: Option<String>,
    pub from_library: bool,
}
impl DiscoveryContext {
    pub fn dashboard_uses_favorites(&self) -> bool {
        self.active
            .as_ref()
            .is_some_and(|p| p.id == "bili" && p.plugin_id == "com.twilightecho.provider.bilibili")
    }

    pub fn dashboard_library_available(&self) -> bool {
        self.active.as_ref().is_some_and(|p| {
            p.capabilities.contains(&Cap::Library)
                && has(p, "fetchUserLibrary")
                && p.ui.as_ref().and_then(|ui| ui.streaming_library_tab) != Some(false)
        })
    }

    pub fn dashboard_has_recommendations(&self) -> bool {
        self.active.as_ref().is_some_and(|p| {
            sections(p).next().is_some()
                || has(p, "fetchDiscoveryPlaylists")
                // The pinned Bilibili provider's recommendation methods are empty stubs.
                || (!self.dashboard_uses_favorites() && has(p, "fetchRecommendPlaylists"))
        })
    }

    pub fn same_dashboard_owner(&self, other: &Self) -> bool {
        self.active.as_ref().map(|p| &p.id) == other.active.as_ref().map(|p| &p.id)
            && self.stamp == other.stamp
            && self.principal == other.principal
            && self.logged_in == other.logged_in
    }
}

// Providers may include the liked playlist both as a separate card and in the
// ordinary list. Preserve the provider order, including pinned favorite folders.
fn library_cards(data: &Value) -> Vec<&Value> {
    let mut seen = std::collections::HashSet::new();
    let mut cards = Vec::new();
    let lists = data["playlists"].as_array().into_iter().flatten();
    let liked = data["likedPlaylists"].as_array().into_iter().flatten();
    for card in lists.chain(liked).chain([&data["likedPlaylist"]]) {
        let key = match &card["id"] {
            Value::String(s) if !s.trim().is_empty() => s.clone(),
            Value::Number(n) => n.to_string(),
            _ => continue,
        };
        if card["name"].as_str().is_some_and(|s| !s.trim().is_empty()) && seen.insert(key) {
            cards.push(card);
        }
    }
    cards
}

impl TwilightRuntime {
    pub async fn online_dashboard_context(
        &self,
        preferred: Option<String>,
        cancel: Arc<AtomicBool>,
    ) -> CoreResult<DiscoveryContext> {
        self.discovery_context_for(preferred, cancel, true, |p| {
            p.capabilities.iter().any(|c| {
                matches!(
                    c,
                    Cap::PlaybackUrl | Cap::Search | Cap::Library | Cap::Playlist
                )
            })
        })
        .await
    }
    pub async fn online_dashboard_changed(&self, c: &DiscoveryContext) -> bool {
        let current = self
            .plugin_manager
            .list_providers_in_registration_order()
            .await;
        let eligible = |p: &Provider| {
            p.capabilities.iter().any(|k| {
                matches!(
                    k,
                    Cap::PlaybackUrl | Cap::Search | Cap::Library | Cap::Playlist
                )
            })
        };
        // Match the fallback provider and picker order used by LocalHome. Health counters do
        // not describe content; replacing them should not refetch private recommendations.
        let mut live = current.iter().filter(|p| eligible(p));
        for prior in &c.options {
            let Some(now) = live.next() else { return true };
            if now.id != prior.id
                || now.name != prior.name
                || now.plugin_id != prior.plugin_id
                || now.capabilities != prior.capabilities
                || now.supported_methods != prior.supported_methods
                || now.ui != prior.ui
            {
                return true;
            }
        }
        if live.next().is_some() {
            return true;
        }
        if let Some(p) = &c.active {
            return !matches!(self.plugin_manager.browse_identity(&p.id).await,Ok(Some((reg,stamp))) if reg.plugin_id==p.plugin_id && stamp==c.stamp);
        }
        false
    }
    pub async fn online_dashboard_needs_login(
        &self,
        source: &str,
        cancel: &AtomicBool,
    ) -> CoreResult<bool> {
        let registration = self.plugin_manager.browse_identity(source).await?;
        let Some((p, stamp)) = registration else {
            if matches!(source, "local" | "network" | "podcast" | "radio") {
                return Ok(false);
            }
            return Err(CoreError::NotFound(
                crate::i18n::pick(
                    self.app.resolved_locale(),
                    "此歌曲的音源尚未启用，请先在插件中心接入",
                    "Audio source for this track is not enabled; please enable it in Plugin Center",
                )
                .into(),
            ));
        };
        if !p.capabilities.contains(&Cap::Login) {
            return Ok(false);
        }
        // A provider may expose a public home rail while still using login for
        // private library features. Public home tracks must remain playable.
        if p.ui
            .as_ref()
            .and_then(|ui| ui.streaming_home.as_ref())
            .and_then(|home| home.requires_login)
            == Some(false)
        {
            return Ok(false);
        }
        let temp = DiscoveryContext {
            active: Some(p),
            options: vec![],
            logged_in: false,
            warning: None,
            stamp,
            principal: Value::Null,
        };
        Ok(self
            .discovery_read(&temp, "checkLogin", &[], cancel)
            .await?["loggedIn"]
            != true)
    }
    pub async fn online_dashboard_feed(
        &self,
        c: &DiscoveryContext,
        cancel: &AtomicBool,
    ) -> CoreResult<DashboardFeed> {
        let locale = self.app.resolved_locale();
        let p = c.provider()?;
        let home = !c.home_locked();
        let section = home
            .then(|| {
                p.ui.as_ref()?
                    .streaming_sections
                    .as_ref()?
                    .iter()
                    .find(|s| has(p, &s.method) && (c.logged_in || s.requires_login != Some(true)))
            })
            .flatten();
        let songs = async {
            if let Some(s) = section {
                let raw = self
                    .discovery_read(c, &s.method, s.args.as_deref().unwrap_or_default(), cancel)
                    .await?;
                let mut items = array_for(
                    raw,
                    crate::i18n::pick(locale, "推荐歌曲", "recommended tracks"),
                    locale,
                )?;
                items.truncate(12);
                Ok::<_, CoreError>((s.title.clone(), items))
            } else {
                Ok((
                    crate::i18n::pick(locale, "为你推荐", "For You").into(),
                    vec![],
                ))
            }
        };
        let collections = async {
            let mut warning = None;
            if home && !c.dashboard_uses_favorites() && has(p, "fetchRecommendPlaylists") {
                let result = self
                    .discovery_read(c, "fetchRecommendPlaylists", &[], cancel)
                    .await
                    .and_then(|v| {
                        array_for(
                            v,
                            crate::i18n::pick(locale, "推荐歌单", "recommended playlists"),
                            locale,
                        )
                    });
                match result {
                    Ok(mut v) if !v.is_empty() || !has(p, "fetchDiscoveryPlaylists") => {
                        v.truncate(6);
                        return Ok::<_, CoreError>((
                            crate::i18n::pick(locale, "精选歌单", "Featured Playlists").into(),
                            v,
                            warning,
                        ));
                    }
                    Err(e) if !has(p, "fetchDiscoveryPlaylists") => return Err(e),
                    Err(e) => warning = Some(e.to_string()),
                    _ => (),
                }
            }
            if has(p, "fetchDiscoveryPlaylists") {
                let page = self
                    .discovery_read(
                        c,
                        "fetchDiscoveryPlaylists",
                        &[json!("全部"), json!("hot"), json!(6), json!(0)],
                        cancel,
                    )
                    .await?;
                let mut v = array_for(
                    page.get("items").cloned().unwrap_or(Value::Null),
                    crate::i18n::pick(locale, "发现歌单", "discover playlists"),
                    locale,
                )?;
                v.truncate(6);
                Ok((
                    crate::i18n::pick(locale, "发现歌单", "Discover Playlists").into(),
                    v,
                    warning,
                ))
            } else {
                Ok((
                    crate::i18n::pick(locale, "精选歌单", "Featured Playlists").into(),
                    vec![],
                    warning,
                ))
            }
        };
        let (mut songs, lists) = tokio::join!(songs, collections);
        let mut warning = c.warning.clone();
        let mut playlists = lists
            .map(|(title, items, w)| {
                if warning.is_none() {
                    warning = w
                }
                (title, items)
            })
            .map_err(|e| e.to_string());
        // Never fetch private collections for a signed-out account, even if its
        // provider allows anonymous home recommendations. Use the same identity
        // and cancellation guard as the primary rails, not a fresh provider pick.
        let mut from_library = false;
        if c.logged_in
            && c.dashboard_library_available()
            && p.capabilities.contains(&Cap::Playlist)
            && (has(p, "fetchPlaylistTracksPage") || has(p, "fetchPlaylistTracks"))
            && !songs.as_ref().is_ok_and(|(_, items)| !items.is_empty())
            && !playlists.as_ref().is_ok_and(|(_, items)| !items.is_empty())
        {
            let result = self
                .discovery_read(c, "fetchUserLibrary", &[], cancel)
                .await;
            match result {
                Ok(data) => {
                    from_library = true;
                    let cards = library_cards(&data);
                    let bili = c.dashboard_uses_favorites();
                    if bili
                        && has(p, "fetchPlaylistTracksPage")
                        && let Some(folder) = cards.iter().find(|v| {
                            v["trackCount"].as_u64().is_some_and(|count| count > 0)
                                || v["trackCount"]
                                    .as_str()
                                    .and_then(|count| count.parse::<u64>().ok())
                                    .is_some_and(|count| count > 0)
                        })
                    {
                        let page = self
                            .discovery_read(
                                c,
                                "fetchPlaylistTracksPage",
                                &[folder["id"].clone(), json!(0), json!(12), json!(false)],
                                cancel,
                            )
                            .await;
                        songs = page.and_then(|mut page| {
                            let label = crate::i18n::pick(locale, "收藏视频", "Saved videos");
                            let raw = page.get_mut("tracks").map(Value::take).unwrap_or_default();
                            let mut tracks = array_for(raw, label, locale)?;
                            tracks.truncate(12);
                            Ok((label.to_owned(), tracks))
                        });
                    }
                    let title = if bili {
                        crate::i18n::pick(locale, "我的收藏夹", "My favorites")
                    } else {
                        crate::i18n::pick(locale, "我的歌单", "My playlists")
                    };
                    warning = warning.or_else(|| playlists.err());
                    playlists = Ok((title.into(), cards.into_iter().take(6).cloned().collect()));
                }
                Err(error) => playlists = Err(error.to_string()),
            }
        }
        Ok(DashboardFeed {
            songs: songs.map_err(|e| e.to_string()),
            playlists,
            warning,
            from_library,
        })
    }
}
