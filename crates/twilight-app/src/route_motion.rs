//! Keep live destination input separate from the painted-only departing page.
use super::{RenderSharedState, ShellViewModel, TitleBarTool};
use gpui::{prelude::*, *};
use std::sync::{Arc, Mutex};
use std::{cell::Cell, rc::Rc};
use twilight_pages::local_pages::{LibraryDetailSection, LocalPageRoute, LocalPagesView};
use twilight_ui::content_switch::{Direction, Page, Transition};

fn between(a: &Page, b: &Page, history: Option<bool>) -> Direction {
    if let Some(forward) = history {
        return if forward {
            Direction::Forward
        } else {
            Direction::Back
        };
    }
    if b.detail.is_some() {
        Direction::Forward
    } else if a.detail.is_some() && (a.id == b.id || (a.id == "aggregate" && b.id == "playlists")) {
        Direction::Back
    } else if a.order.zip(b.order).is_some_and(|(a, b)| b < a) {
        Direction::Up
    } else {
        Direction::Down
    }
}
fn song_list_root(page: &Page) -> bool {
    matches!(page.id.as_str(), "albums" | "artists" | "genres" | "allSongs" | "folders")
}

#[cfg(test)]
mod tests {
    use super::{Page,song_list_root};
    #[test]
    fn album_departure_gutter_follows_the_removed_root_not_history_direction() {
        let page = |id: &str| Page { id:id.into(), detail:None, order:None };
        assert!(song_list_root(&page("albums")));
        for id in ["artists", "genres", "allSongs", "folders"] {
            assert!(song_list_root(&page(id)), "same SongList root: {id}");
        }
        for id in ["search", "home", "playlists", "aggregate", "@settings", "@appearance"] {
            assert!(!song_list_root(&page(id)), "different component: {id}");
        }
    }
}
pub(super) fn wrap(
    shared: &Arc<Mutex<RenderSharedState>>,
    shell: &ShellViewModel,
    child: AnyElement,
) -> AnyElement {
    let Ok(s) = shared.lock() else { return child };
    if s.playing_page_open
        || matches!(s.active_tool, Some(TitleBarTool::Dsp | TitleBarTool::Zones))
        || (s.active_tool == Some(TitleBarTool::Appearance)
            && s.appearance_workspace.full_window_preview)
        || shell.appearance_reference_preview
        || (s.active_page_id.starts_with("plugin-page:") && s.command_page.is_none())
        || matches!(
            s.active_page_id.as_str(),
            "rhine-archive" | "dsp-rack" | "equalizer"
        )
    {
        return child;
    }
    let surface = if s.accounts_open || s.active_page_id == "login" {
        Some("@login")
    } else {
        match s.active_tool {
            Some(TitleBarTool::Settings) => Some("@settings"),
            Some(TitleBarTool::Appearance) => Some("@appearance"),
            Some(TitleBarTool::Plugins) => Some("@plugins"),
            _ => None,
        }
    };
    Host {
        id: surface.unwrap_or(&s.active_page_id).into(),
        order: shell
            .pages
            .iter()
            .filter(|p| p.visible)
            .position(|p| p.id == s.active_page_id),
        local: s.local_pages_entity.clone(),
        imported: if surface.is_none() {
            s.imported_id.clone()
        } else {
            None
        },
        history: s.history_motion,
        mode: shell.bar_motion_ms,
        child,
    }
    .into_any_element()
}
#[derive(IntoElement)]
struct Host {
    id: String,
    order: Option<usize>,
    local: Entity<LocalPagesView>,
    imported: Option<String>,
    history: (u64, bool),
    mode: u32,
    child: AnyElement,
}
impl RenderOnce for Host {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let m = &self.local.read(cx).model;
        let detail = self.imported.or_else(|| {
            if m.route != LocalPageRoute::SongList
                || !matches!(
                    self.id.as_str(),
                    "albums"
                        | "artists"
                        | "playlists"
                        | "genres"
                        | "allSongs"
                        | "aggregate"
                        | "folders"
                )
            {
                return None;
            }
            match m.detail_section {
                LibraryDetailSection::AlbumDetail => {
                    m.selected_album.as_ref().map(|v| v.id.clone())
                }
                LibraryDetailSection::ArtistDetail | LibraryDetailSection::ArtistIdentity => {
                    m.selected_artist.as_ref().map(|v| v.id.clone())
                }
                LibraryDetailSection::PlaylistDetail => {
                    m.selected_playlist.as_ref().map(|v| v.id.clone())
                }
                LibraryDetailSection::GenreBrowse => m.active_genre.clone(),
                _ => None,
            }
        });
        let page = Page {
            id: self.id,
            detail,
            order: self.order,
        };
        // Tool overlays own their motion independently from the last sidebar/history direction.
        // Going back from a tool reveals that same page, not a synthetic history-forward route.
        let last = w
            .use_keyed_state("last-content-direction", cx, |_, _| {
                Rc::new(Cell::new(Direction::Down))
            })
            .read(cx)
            .clone();
        let departure = self.local.read(cx).album_departure_presentation(
            !page.id.starts_with('@') && page.detail.is_some(), w, cx,
        );
        twilight_ui::content_switch::present_with_departure(
            "main-route-motion",
            page,
            self.history,
            self.mode,
            true,
            self.child,
            departure,
            move |a, b, history| {
                if !a.id.starts_with('@') && !b.id.starts_with('@') {
                    let d = between(a, b, history);
                    last.set(d);
                    let mut effect = Transition::standard(d);
                    effect.departure_root_removed = !(song_list_root(a) && song_list_root(b));
                    return effect;
                }
                let mut effect = Transition::standard(last.get());
                if b.id.starts_with('@') {
                    effect.enter = if b.id == "@login" {
                        [0., 10.]
                    } else {
                        [0., 0.]
                    };
                }
                if a.id.starts_with('@') {
                    effect.leave = if a.id == "@login" { [0., 6.] } else { [0., 0.] };
                    effect.incoming_on_top = b.id.starts_with('@');
                }
                effect
            },
            w,
            cx,
        )
    }
}
