//! Shared sidebar/editor projection of the persisted original navigation contract.
use twilight_core::{AppCore, AppLocale};
use twilight_core::navigation::{
    NavigationCatalog, NavigationPageDefinition, NavigationPagePreferences, SidebarEntry, SidebarGroupId,
    build_sidebar_entries, is_navigation_page_visible,
    order_navigation_pages, sidebar_group_id,
};
use twilight_shell::view_model::NavigationPageEntry;

pub fn group(id: &str) -> Option<(&'static str, &'static str)> {
    group_for(id, AppLocale::ZhCn)
}

fn group_for(id: &str, locale: AppLocale) -> Option<(&'static str, &'static str)> {
    let group = match id {
        "personal-ratings" | "personal-preferences" | "music-versions" => SidebarGroupId::LocalLibrary,
        _ => sidebar_group_id(id)?,
    };
    let key = match group {
        SidebarGroupId::LocalLibrary => "local-library",
        SidebarGroupId::Streaming => "streaming",
    };
    Some((key, group.label(locale)))
}

pub fn icon(id: &str) -> &'static str {
    match id {
        "local-home" => "navigation.home",
        "search" => "navigation.search",
        "allSongs" => "navigation.songs",
        "albums" | "music-versions" => "navigation.albums",
        "artists" => "navigation.artists",
        "playlists" | "discover" => "navigation.playlists",
        "folders" => "navigation.folders",
        "genres" => "navigation.genres",
        "recent" => "navigation.recent",
        "analytics" => "navigation.analytics",
        "personal-ratings" | "personal-preferences" => "navigation.favorite",
        "streaming-home" => "navigation.streaming",
        "library" => "navigation.favorite",
        "cloud" => "navigation.cloud",
        "radio" => "navigation.radio",
        "network" => "navigation.network",
        _ => "navigation.plugin",
    }
}

/// Sidebar roots follow saved order with search adjacent to home; hidden entries stay in the
/// editor and do not determine where a group first appears in the sidebar.
pub fn project(preferences: &NavigationPagePreferences) -> Vec<NavigationPageEntry> {
    project_catalog(preferences,&NavigationCatalog::default(),twilight_core::AppLocale::ZhCn)
}

pub fn project_catalog(preferences:&NavigationPagePreferences,catalog:&NavigationCatalog,locale:twilight_core::AppLocale)->Vec<NavigationPageEntry>{
    let ordered = order_navigation_pages(&catalog.pages(locale), preferences);
    let visible: Vec<_> = ordered
        .iter()
        .filter(|page| is_navigation_page_visible(page, preferences))
        .cloned()
        .collect();
    let mut result = Vec::new();
    for entry in build_sidebar_entries(&visible) {
        match entry {
            SidebarEntry::Page(page) => result.push(entry_for(&page, true, catalog, locale)),
            SidebarEntry::Group { pages, .. } => {
                result.extend(pages.iter().map(|page| entry_for(page, true, catalog, locale)));
            }
        }
    }
    result.extend(
        ordered
            .iter()
            .filter(|page| !is_navigation_page_visible(page, preferences))
            .map(|page| entry_for(page, false, catalog, locale)),
    );
    result
}

fn entry_for(page: &NavigationPageDefinition, visible: bool, catalog: &NavigationCatalog, locale: AppLocale) -> NavigationPageEntry {
    let group = group_for(&page.id, locale);
    NavigationPageEntry {
        id: page.id.strip_prefix("plugin:").map(|key|format!("plugin-page:{key}")).unwrap_or_else(||page.id.clone()),
        title: page.title.clone(),
        icon: icon(&page.id).into(),
        group_id: group.map(|(id, _)| id.into()),
        group_title: group.map(|(_, title)| title.into()),
        custom_icon: catalog.custom_icons.get(&page.id).cloned(),
        visible,
    }
}

pub fn save(
    core: &AppCore,
    draft: NavigationPagePreferences,
) -> anyhow::Result<NavigationPagePreferences> {
    core.update_settings(|settings| settings.navigation_pages = draft)?;
    Ok(core.settings().snapshot().navigation_pages)
}
