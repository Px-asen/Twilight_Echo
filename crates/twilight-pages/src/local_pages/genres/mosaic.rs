//! Native mosaic layout uses the measured SongList container, not the window.
use super::*;
use crate::local_pages::home_shelves_css::{Painted, Pose, transform};
use std::time::{Duration, Instant};
use twilight_ui::icons::resolve_image_source;

#[derive(IntoElement)]
pub(super) struct Mosaic {
    pub tiles: Vec<Tile>,
    pub actions: LocalPagesActions,
    pub locale: UiLocale,
    pub width: f32,
    pub busy: bool,
}

fn baseline_span(index: usize, narrow: bool, single: bool, cols: usize) -> usize {
    if single { 1 }
    else if narrow { if index % 5 == 0 { cols } else { 1 } }
    else if matches!(index % 9, 0 | 4 | 8) { 2.min(cols) }
    else { 1 }
}

fn span_value(raw: &str, cols: usize) -> Option<usize> {
    let raw = raw.trim();
    if raw == "1 / -1" { return Some(cols); }
    if let Some((start, end)) = raw.split_once('/') {
        let (start, end) = (start.trim().parse::<usize>().ok()?, end.trim().parse::<usize>().ok()?);
        return (end > start).then_some((end - start).min(cols));
    }
    if let Some(span) = raw.strip_prefix("span ") { return span.trim().parse::<usize>().ok().map(|n| n.clamp(1, cols)); }
    if raw == "1" { return Some(1); }
    None
}

fn fraction_columns(raw: &str, width: f32, gap: f32) -> Option<usize> {
    match css::columns(raw) {
        Some(css::Columns::Fixed(n)) => Some(n),
        Some(css::Columns::Fill(min)) => Some(((width + gap) / (min + gap)).floor().max(1.) as usize),
        None if raw.trim().starts_with("minmax(") || raw.trim() == "1fr" => Some(1),
        _ => None,
    }
}

impl RenderOnce for Mosaic {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let mut grid = div().w_full().min_w_0().grid();
        let node = css::semantic("div", &["card-grid", "genre-mosaic-grid"]).attribute("data-reorder-group", "");
        let context = current(w, cx).map(|c| c.descendant(node.clone()));
        let style = context.as_ref().map(|c| c.current_style()).unwrap_or_default();
        let width = self.width;
        let narrow = width <= 820.;
        let single = width <= 440.;
        let fallback_cols = if single { 1 } else if narrow { 2 } else { 4 };
        let gap = if narrow { 14. } else { 20. };
        let col_gap = css::number(&style, "column-gap", gap, w).max(0.);
        let row_gap = css::number(&style, "row-gap", gap, w).max(0.);
        let cols = style.properties.get("grid-template-columns")
            .and_then(|v| fraction_columns(v, width, col_gap)).unwrap_or(fallback_cols).clamp(1, 128);
        // The overlay scrollbar's gutter affects track widths, but Chromium's
        // cqi size and row formula use the SongList content box before the gutter.
        let default_height = if narrow { (width - gap) * 0.5 } else { (width - gap * 3.) * 0.25 };
        let row_height = if style.properties.get("grid-auto-rows").is_some_and(|s| s == "auto")
            || (single && style.properties.get("grid-auto-rows").is_none()) { None }
            else { Some(css::number(&style, "grid-auto-rows", default_height, w).max(1.)) };
        let mut col = 0;
        let mut row = 1i16;
        for (index, item) in self.tiles.into_iter().enumerate() {
            let mut semantic = card_node(index, &item);
            // Source uses nth-child for the measured 2-column layout. Native
            // placement mirrors it without constructing a nested flex-row DOM.
            let mut span = baseline_span(index, narrow, single, cols);
            if let Some(style) = context.as_ref().map(|c| c.compute(semantic.clone())) {
                let authored = style.authored_property("grid-column")
                    .and_then(|value| span_value(value, cols))
                    .or_else(|| style.authored_property("grid-column-start")
                        .and_then(|v| span_value(v, cols)));
                if let Some(authored) = authored { span = authored; }
            }
            if col + span > cols { col = 0; row = row.saturating_add(1); }
            let x = col as i16 + 1;
            let end = x + span as i16;
            let y = row;
            col += span;
            semantic = semantic.attribute("data-collection-index", &index.to_string());
            grid = grid.child(card(item, index, semantic, (x,end,y), row_height, self.locale,
                &self.actions, self.busy, w, cx));
        }
        css::node(grid.grid_cols(cols as u16).gap_x(px(col_gap)).gap_y(px(row_gap)), node)
    }
}

fn card_node(i: usize, tile: &Tile) -> Node {
    let mut classes = vec!["genre-card",
        if matches!(i % 9, 0 | 4 | 8) { "genre-card--wide" } else { "genre-card--square" },
        ["genre-tone-0", "genre-tone-1", "genre-tone-2", "genre-tone-3"][i % 4]];
    if tile.cover_candidate { classes.push("has-cover"); }
    css::semantic("div", &classes).attribute("role", "button")
        .attribute("tabindex", "0").attribute("data-te-interactive", "")
}

#[allow(clippy::too_many_arguments)]
fn card(
    tile: Tile, index: usize, semantic: Node, placement: (i16, i16, i16), row_height: Option<f32>,
    locale: UiLocale, actions: &LocalPagesActions, busy: bool, w: &mut Window, cx: &mut App,
) -> AnyElement {
    let id = format!("genre-card-{}", tile.name);
    let focus = w.use_keyed_state(format!("genre-focus-{id}"), cx, |_, cx| cx.focus_handle()).read(cx).clone();
    let label = format!("{}, {} {}", tile.name, tile.count, l(locale, "首歌曲", "tracks"));
    let open = LocalPagesAction::SelectGenre(tile.name.clone());
    let mut element = catalog_table::control_raw(id, open, actions)
        .relative().min_w_0().size_full().overflow_hidden()
        .role(Role::Button).aria_label(label)
        .child(CardPlane { backdrop: true });
    if let Some(url) = tile.cover {
        element = element.child(Cover { name: tile.name.clone(), url });
    }
    element = element.child(CardPlane { backdrop: false })
        .child(css::surface(div().absolute().flex().flex_col().justify_center().items_center()
            .when(tile.count != 0, |e| e.child(css::text("span", &["genre-card-count"],
                format!("{} {}", tile.count, l(locale, "首", "tracks")))))
            .child(serif_text("div", "genre-card-title", tile.name.clone())),
            "div", &["genre-card-overlay"]));
    let mut semantic = semantic.attribute("data-collection-id", &tile.name);
    if tile.custom && tile.count == 0 {
        let label = if locale.is_en() { format!("Remove genre {}", tile.name) } else { format!("移除流派 {}", tile.name) };
        let remove_focus = w.use_keyed_state(format!("genre-remove-focus-{}",tile.name),cx,|_,cx|cx.focus_handle()).read(cx).clone();
        let remove = catalog_table::control(format!("genre-remove-{index}"),
            LocalPagesAction::Curation(CurationAction::GenreCustomRemove(tile.name)), actions)
            .flex().absolute().items_center().justify_center().role(Role::Button)
            .aria_label(label).child("×");
        let mut disabled = css::semantic("button", &["genre-card-remove"]);
        disabled.state.disabled = busy;
        semantic.state.focus_within = remove_focus.is_focused(w);
        let remove = if busy { div().id(format!("genre-remove-{index}")).child("×") } else { remove };
        element = element.child(css::interactive(remove, disabled, remove_focus));
    }
    // CSS height:100% fills the already-sized grid track. Putting the size on
    // the card itself would allow the CSS percentage to erase the implicit
    // row's size before Taffy has finished calculating the track.
    div().min_w_0().w_full()
        .col_start(placement.0).col_end(placement.1).row_start(placement.2)
        .when_some(row_height, |d,h| d.h(px(h)))
        .when(row_height.is_none(), |d| d.aspect_ratio(1.5))
        .child(css::interactive(element, semantic, focus))
        .into_any_element()
}

const CORNER_PROPERTIES: [&str; 4] = [
    "border-top-left-radius", "border-top-right-radius",
    "border-bottom-right-radius", "border-bottom-left-radius",
];

fn card_clip(w: &mut Window, cx: &mut App) -> Corners<Pixels> {
    let style = current(w, cx).map(|scope| scope.current_style()).unwrap_or_default();
    if style.properties.get("overflow-x").is_none_or(|value| value != "hidden") {
        return Corners::default();
    }
    let [top_left, top_right, bottom_right, bottom_left] =
        CORNER_PROPERTIES.map(|key| px(css::number(&style, key, 0., w)));
    Corners { top_left, top_right, bottom_right, bottom_left }
}

#[derive(IntoElement)]
struct CardPlane { backdrop: bool }
impl RenderOnce for CardPlane {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let clip = card_clip(w, cx);
        let layer = if self.backdrop { "genre-card-backdrop" } else { "genre-card-scrim" };
        css::surface(div().absolute().inset_0().when(self.backdrop, |plane|
            plane.flex().items_center().justify_center().child(Watermark)),
            "div", &[layer]).resolve_style(move |e, style, w, _| {
                // GPUI's overflow clip is rectangular. Each full-card layer
                // uses the same corner curve so none paints over the cutout.
                let mut e = css::extra(e, style, w);
                let radii = &mut e.style().corner_radii;
                if clip.top_left > px(0.) { radii.top_left = Some(clip.top_left.into()); }
                if clip.top_right > px(0.) { radii.top_right = Some(clip.top_right.into()); }
                if clip.bottom_right > px(0.) { radii.bottom_right = Some(clip.bottom_right.into()); }
                if clip.bottom_left > px(0.) { radii.bottom_left = Some(clip.bottom_left.into()); }
                e
            })
    }
}

#[derive(IntoElement)]
struct Watermark;
impl RenderOnce for Watermark {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let pose = Rc::new(Cell::new(Pose::default()));
        let resolved = pose.clone();
        let semantic = css::semantic("span", &["genre-card-watermark"]);
        let style = current(w, cx).map(|context| context.compute(semantic.clone())).unwrap_or_default();
        let glyph = px(style.font_px);
        let slot = px(css::number(&style, "width", 52., w));
        let element = css::node(div().size(slot).flex().items_center().justify_center()
            .child(ThemeIcon::new(ThemeIconSlot::LibraryGenre).size(slot).glyph_size(glyph).color(white())),
            semantic).resolve_style(move |e, style, w, _| {
                if let Some(s) = style && let Some(p) = s.properties.get("transform")
                    .and_then(|v| transform(v, s.font_px, w)) { resolved.set(p); }
                css::extra(e, style, w)
            });
        Painted { child: element.into_any_element(), pose }
    }
}

#[derive(IntoElement)]
struct Cover { name: String, url: String }

#[derive(Clone, Copy, Default)]
struct CoverPlayback {
    image: Option<ImageId>,
    frame: usize,
    since: Option<Instant>,
}

impl CoverPlayback {
    fn frame(
        &mut self, image: ImageId, count: usize, delay: impl Fn(usize) -> Duration,
        now: Instant, animate: bool,
    ) -> usize {
        if self.image != Some(image) {
            *self = Self { image: Some(image), ..Default::default() };
        }
        if animate {
            let since = self.since.get_or_insert(now);
            if now.duration_since(*since) >= delay(self.frame) {
                self.frame = (self.frame + 1) % count;
                *since = now;
            }
        } else {
            self.since = None;
        }
        self.frame
    }
}

impl RenderOnce for Cover {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let clip = card_clip(w, cx);
        let node = css::semantic("img", &["genre-card-bg"]);
        let style = current(w, cx).map(|scope| scope.compute(node.clone())).unwrap_or_default();
        let pose = style.properties.get("transform").and_then(|s| transform(s, style.font_px, w)).unwrap_or_default();
        let filter = style.properties.get("filter").map(String::as_str)
            .unwrap_or("grayscale(100%) contrast(1.06) brightness(0.88)");
        let dim = (1. - twilight_ui::parse_css_filter(filter).brightness).clamp(0., 1.);
        let grayscale = filter.contains("grayscale(")
            && !filter.contains("grayscale(0)") && !filter.contains("grayscale(0%)");
        let source = resolve_image_source(&self.url);
        let key = format!("genre-cover-animation:{}", self.name);
        let audited = cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some()
            .then(|| (format!("genre-cover-loaded:{}", self.name), self.url));
        let image = canvas(
            move |bounds, w, cx| {
                let image = source.use_data(None, w, cx)?.ok()?;
                let count = image.frame_count();
                if count == 0 { return None; }
                if let Some((key, url)) = &audited {
                    cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values
                        .insert(key.clone(), url.clone());
                }
                let frame = if count > 1 {
                    let animate = w.is_window_active() && !cx.reduce_motion()
                        && bounds.intersects(&w.content_mask().bounds);
                    let state = w.use_keyed_state(key, cx, |_, _| Cell::new(CoverPlayback::default()));
                    let state = state.read(cx);
                    let mut playback = state.get();
                    let frame = playback.frame(image.id, count, |i| Duration::from(image.delay(i)), Instant::now(), animate);
                    state.set(playback);
                    if animate { w.request_animation_frame(); }
                    frame
                } else { 0 };
                Some((image, frame))
            },
            move |bounds, prepared, w, _| {
                let Some((image, frame)) = prepared else { return };
                let fitted = ObjectFit::Cover.get_bounds(bounds, image.size(frame));
                // Transform the fitted pixels, not the clipping rectangle.
                // Hover now scales the image while the authored card edge stays fixed.
                let origin = point(fitted.origin.x, bounds.origin.y + (bounds.size.height - fitted.size.height) * 0.24);
                let fitted = Bounds::new(
                    bounds.center() + (origin - bounds.center()) * pose.scale + point(px(pose.x), px(pose.y)),
                    size(fitted.size.width * pose.scale, fitted.size.height * pose.scale),
                );
                let _ = w.paint_image(bounds, fitted, clip, image, frame, grayscale);
                if dim > 0. {
                    w.paint_quad(quad(bounds, clip, black().opacity(dim), px(0.), Hsla::transparent_black(), Default::default()));
                }
            },
        ).absolute().inset_0().size_full();
        css::node(div().absolute().inset_0().size_full().child(image), node)
    }
}

#[cfg(test)]
mod tests {
    use super::{CoverPlayback, Duration, ImageId, Instant, baseline_span, fraction_columns, span_value};

    #[test]
    fn genre_cover_animation_pauses_and_restarts_when_artwork_changes() {
        let mut playback = CoverPlayback::default();
        let start = Instant::now();
        let mut advance = |image, ms, active| {
            playback.frame(ImageId(image), 2, |_| Duration::from_millis(50),
                start + Duration::from_millis(ms), active)
        };
        assert_eq!(advance(1, 0, true), 0);
        assert_eq!(advance(1, 49, true), 0);
        assert_eq!(advance(1, 50, true), 1);
        assert_eq!(advance(1, 160, false), 1);
        assert_eq!(advance(1, 161, true), 1);
        assert_eq!(advance(1, 211, true), 0);
        assert_eq!(advance(1, 261, true), 1);
        assert_eq!(advance(2, 270, true), 0);
    }

    #[test]
    fn source_mosaic_span_patterns_distinguish_container_breakpoints() {
        assert_eq!((0..9).map(|i| baseline_span(i,false,false,4)).collect::<Vec<_>>(),
            [2,1,1,1,2,1,1,1,2]);
        assert_eq!((0..7).map(|i| baseline_span(i,true,false,2)).collect::<Vec<_>>(),
            [2,1,1,1,1,2,1]);
        assert_eq!(baseline_span(0,true,true,1), 1);
        assert_eq!(fraction_columns("repeat(3,minmax(0,1fr))", 1096., 18.), Some(3));
        assert_eq!(span_value("span 2", 3), Some(2));
        assert_eq!(span_value("1 / -1", 2), Some(2));
    }
}
