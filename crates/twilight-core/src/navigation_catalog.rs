use super::{
    AppLocale, NavigationPageDefinition, PluginPageContribution, build_navigation_pages_for,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use twilight_plugins::types::TwilightMediaProviderCapability;
use twilight_plugins::{
    TwilightMediaProviderRegistration, TwilightUiContribution, TwilightUiContributionKind,
};

/// The same preference IDs back the editor and sidebar. A native route ID is only
/// substituted when projecting a row for the shell's existing page dispatcher.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavigationCatalog {
    plugins: Vec<PluginPageContribution>,
    pub custom_icons: BTreeMap<String, String>,
    home: bool,
    discovery: bool,
    library: bool,
    ncm: bool,
}

impl NavigationCatalog {
    pub fn from_registry(
        contributions: &[TwilightUiContribution],
        providers: &[TwilightMediaProviderRegistration],
    ) -> Self {
        use TwilightUiContributionKind::{LocalSidebarItem, SidebarPage};
        let mut catalog = Self::default();
        let mut seen = HashSet::new();
        let sidebar = contributions.iter().filter(|c| {
            c.kind == SidebarPage && c.plugin_id != "com.twilightecho.tool.theme-workshop"
        });
        for c in sidebar.chain(contributions.iter().filter(|c| c.kind == LocalSidebarItem)) {
            let key = format!("plugin:{}:{}", c.plugin_id, c.id);
            if !seen.insert(key.clone()) {
                continue;
            }
            if let Some(icon) = &c.icon {
                catalog.custom_icons.insert(key, icon.clone());
            }
            catalog.plugins.push(PluginPageContribution {
                plugin_id: c.plugin_id.clone(),
                id: c.id.clone(),
                title: c.title.clone(),
                description: c.description.clone().unwrap_or_else(|| "插件页面".into()),
                command: c.command.clone().unwrap_or_default(),
                unavailable_reason: None,
            });
        }
        catalog.ncm = providers.iter().any(|p| {
            p.id == "ncm"
                && p.health
                    .as_ref()
                    .and_then(|v| v.get("available"))
                    .and_then(|v| v.as_bool())
                    != Some(false)
        });
        for p in providers.iter().filter(|p| p.id != "ncm" || catalog.ncm) {
            let has = |name: &str| p.supported_methods.iter().any(|m| m == name);
            catalog.home |=
                p.ui.as_ref()
                    .and_then(|u| u.streaming_sections.as_ref())
                    .is_some_and(|v| v.iter().any(|s| has(&s.method)));
            catalog.discovery |= has("fetchDiscoveryPlaylists");
            catalog.library |= p
                .capabilities
                .contains(&TwilightMediaProviderCapability::Library)
                && p.ui.as_ref().and_then(|u| u.streaming_library_tab) != Some(false)
                && (p.id == "ncm" || has("fetchUserLibrary"));
        }
        catalog
    }

    pub fn pages(&self, locale: AppLocale) -> Vec<NavigationPageDefinition> {
        let mut pages = build_navigation_pages_for(locale, &self.plugins);
        for p in &mut pages {
            let unavailable = match p.id.as_str() {
                "streaming-home" if !self.home => (
                    "尚未启用提供推荐主页的音源",
                    "No enabled source provides home recommendations",
                ),
                "discover" if !self.discovery => (
                    "尚未启用提供发现歌单的音源",
                    "No enabled source provides playlist discovery",
                ),
                "library" if !self.library => (
                    "尚未启用提供个人音乐库的音源",
                    "No enabled source provides a personal library",
                ),
                "cloud" if !self.ncm => (
                    "需要启用网易云音乐音源",
                    "Enable the NetEase Cloud Music source",
                ),
                _ => continue,
            };
            p.unavailable_reason = Some(
                match locale {
                    AppLocale::ZhCn => unavailable.0,
                    AppLocale::EnUs => unavailable.1,
                }
                .into(),
            );
        }
        pages
    }
}
