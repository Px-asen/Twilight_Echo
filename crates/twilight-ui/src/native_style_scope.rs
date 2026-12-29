//! Semantic CSS ancestry follows GPUI's lazy render/layout traversal.
//!
//! A scoped wrapper preserves the child's layout box and accessibility identity.
//! It restores the parent path after each phase, so a preview, sibling card, or
//! separate window cannot inherit another component's local CSS variables.
use crate::ActiveThemeState;
use gpui::{
    AnyElement, App, Bounds, BoxShadow, Corners, Element as GpuiElement, ElementId, Global, GlobalElementId,
    InspectorElementId, LayoutId, ParentElement, Pixels, StyleRefinement, Styled, Window, WindowId, px,
};
use indexmap::IndexMap;
use std::{
    cell::RefCell,
    collections::HashMap,
    panic::Location,
    sync::{Arc, Weak},
};
use twilight_theme::native_style::{
    BackgroundLayer, ComputedStyle, ContainerSize, Element, ElementTree, MediaEnvironment,
    NativeStylesheet, StylePatch,
};
#[path = "native_style_profile.rs"]
pub mod profile;
#[path="native_style_tree.rs"] mod semantic_tree;

fn clone_style(style: &ComputedStyle) -> ComputedStyle {
    profile::deep_clone();
    style.clone()
}

fn style_mut(style: &mut Arc<ComputedStyle>) -> &mut ComputedStyle {
    if Arc::strong_count(style) > 1 {
        profile::deep_clone();
    }
    Arc::make_mut(style)
}

/// Enabled only by isolated acceptance probes; records the patch actually used
/// by the real component renderer, rather than re-evaluating a duplicate tree.
#[derive(Default)]
pub struct NativeStyleAudit(
    pub parking_lot::Mutex<std::collections::BTreeMap<String, Arc<ComputedStyle>>>,
);
/// Desktop accessibility preference supplied by the host; per-window color scheme comes from its theme.
#[derive(Clone,Copy,Default)]
pub struct NativeMediaPreferences { pub reduced_motion: bool }
impl Global for NativeMediaPreferences {}
impl Global for NativeStyleAudit {}
impl NativeStyleAudit {
    pub fn record(&self, window: &Window, key: String, value: &ComputedStyle) {
        self.record_shared(window, key, Arc::new(clone_style(value)));
    }
    pub fn record_shared(&self, window: &Window, key: String, value: Arc<ComputedStyle>) {
        let mut records = self.0.lock();
        records.insert(
            format!("window:{:?}:{key}", window.window_handle().window_id()),
            value.clone(),
        );
        records.insert(key, value);
    }
    pub fn for_window(&self, window: &Window, key: &str) -> Option<ComputedStyle> {
        self.0
            .lock()
            .get(&format!(
                "window:{:?}:{key}",
                window.window_handle().window_id()
            ))
            .map(|value| clone_style(value))
    }
}

// Traversal order is only a lookup hint. Insertions and state changes must
// still pass the complete cascade comparison before reusing a computed path.
#[derive(Default)]
struct StyleReplay {
    cursor: usize,
    paths: Vec<ReplaySlot>,
    // Move the unconsumed suffix only on a mismatch. Adding a back button
    // should not overwrite the next button's slot before we reach it.
    pending: std::collections::VecDeque<ReplaySlot>,
}

impl StyleReplay {
    fn next_path(&self) -> Option<&StyleContext> {
        self.paths.get(self.cursor).or_else(|| self.pending.front()).map(|s| &s.path)
    }

    fn previous_path(&self) -> Option<&StyleContext> {
        self.paths.get(self.cursor.checked_sub(1)?).map(|s| &s.path)
    }

    fn reuse(&mut self, context: &StyleContext) -> bool {
        if let Some(entry) = self.paths.get(self.cursor) {
            if context.can_replay(&entry.path) {
                return true;
            }
            self.pending.extend(self.paths.drain(self.cursor..));
        }
        // Skip a small removed subtree, but keep misses bounded on theme changes.
        let Some(index) = self.pending.iter().take(16)
            .position(|entry| context.can_replay(&entry.path))
        else {
            return false;
        };
        self.pending.drain(..index);
        self.paths.push(self.pending.pop_front().unwrap());
        true
    }
}

// Derived styles have the same lifetime as their validated base. Keep only
// the last presented color, even for a continuously animating control.
struct ReplaySlot {
    path: StyleContext,
    generated: Option<Arc<ComputedStyle>>,
    presented: Option<(twilight_theme::native_style::Color, Arc<ComputedStyle>)>,
}

type SharedReplay = Arc<parking_lot::Mutex<StyleReplay>>;

pub struct StyleContext {
    sheet: Arc<NativeStylesheet>,
    defaults: Arc<IndexMap<String, String>>,
    tree: Arc<ElementTree>,
    parent: usize,
    transformed: bool,
    environment: Option<MediaEnvironment>,
    layout_path: String,
    semantic_document: Option<String>,
    semantic_root: bool,
    computed: RefCell<twilight_theme::native_style::ComputedStyleCache>,
    presented_colors: std::collections::BTreeMap<usize, twilight_theme::native_style::Color>,
    native_color_inheritance: bool,
    replay: Option<SharedReplay>,
}
impl Clone for StyleContext {
    fn clone(&self) -> Self {
        let _timing = profile::measure(profile::Phase::ContextClone);
        Self {
            sheet: self.sheet.clone(), defaults: self.defaults.clone(), tree: self.tree.clone(),
            parent: self.parent, transformed: self.transformed, environment: self.environment,
            layout_path: self.layout_path.clone(), computed: self.computed.clone(),
            semantic_document:self.semantic_document.clone(),semantic_root:self.semantic_root,
            presented_colors: self.presented_colors.clone(),
            native_color_inheritance: self.native_color_inheritance,
            replay: self.replay.clone(),
        }
    }
}
impl StyleContext {
    pub fn from_theme(theme: &crate::ActiveThemeState) -> Option<Self> {
        let workshop = theme.workshop_runtime.as_ref()?;
        let mut attributes = theme.runtime.data_attributes.clone();
        attributes.insert(
            "data-theme".into(),
            if theme.tone == twilight_theme::ThemeTone::Dark {
                "dark"
            } else {
                "pureWhite"
            }
            .into(),
        );
        let mut document = Self::document(
            workshop.native_stylesheet.clone(),
            theme.runtime.css_variables.clone(),
            &attributes,
        );
        Arc::make_mut(&mut document.tree).nodes[0].baseline.insert(
            "font-size".into(),
            format!("{}px", theme.palette.font_size_body.as_f32()),
        );
        Some(document)
    }
    pub fn document(
        sheet: Arc<NativeStylesheet>,
        defaults: IndexMap<String, String>,
        attributes: &IndexMap<String, String>,
    ) -> Self {
        let mut tree = ElementTree::default();
        let mut root = Element::new("html", &[]);
        root.attributes
            .extend(attributes.iter().map(|(k, v)| (k.clone(), v.clone())));
        let html = tree.push(root, None);
        // Original base.css sets a unitless body line-height. Descendant font
        // overrides scale it; explicit `normal` remains a distinct CSS value.
        let parent = tree.push(Element::new("body", &[]).baseline("line-height", "1.65"), Some(html));
        Self {
            sheet,
            defaults: Arc::new(defaults),
            tree: Arc::new(tree),
            parent,
            transformed: false,
            environment: None,
            layout_path: String::new(),
            semantic_document:None,semantic_root:false,
            computed: RefCell::new(Default::default()),
            presented_colors: Default::default(),
            native_color_inheritance: false,
            replay: None,
        }
    }
    /// For built-in documents whose foregrounds read the live GPUI text style.
    /// Leave this off when CSS descendants consume the presented color.
    pub fn with_native_color_inheritance(mut self) -> Self {
        self.native_color_inheritance = true;
        self
    }

    /// Reuse a small, self-contained component document across animation frames.
    /// The keyed state belongs to this element in this window, not the stylesheet.
    pub fn reuse_component_styles(self, immersive: bool, window: &mut Window, cx: &mut App) -> Self {
        // Switching between regular and immersive chrome replaces the root
        // class, invalidating every descendant. Retain one traversal of each.
        let state = window.use_keyed_state("component-style-replay", cx, |_, _| {
            <[SharedReplay; 2]>::default()
        });
        self.start_replay(state.read(cx)[usize::from(immersive)].clone())
    }

    fn start_replay(mut self, replay: SharedReplay) -> Self {
        {
            let mut slots = replay.lock();
            slots.pending.clear();
            slots.cursor = 0;
            if let Some(first) = slots.paths.first().map(|slot| &slot.path) {
                if Arc::ptr_eq(&first.sheet, &self.sheet) && first.defaults == self.defaults {
                    self.defaults = first.defaults.clone();
                } else {
                    slots.paths.clear();
                }
            }
        }
        self.replay = Some(replay);
        self
    }
    pub fn with_viewport(mut self, width: f32, height: f32) -> Self {
        // The desktop host exposes a mouse pointer to these native documents.
        let mut next=MediaEnvironment::viewport(width,height).with_pointer(true,true);
        if let Some(previous)=self.environment {next.reduced_motion=previous.reduced_motion;next.dark_scheme=previous.dark_scheme;}
        let environment = Some(next);
        if self.environment != environment { self.computed.get_mut().clear(); }
        self.environment = environment;
        self
    }
    fn with_preferences(mut self, reduced_motion:bool, dark_scheme:bool)->Self {
        let next=self.environment.map(|e|e.with_preferences(reduced_motion,dark_scheme));
        if next!=self.environment {self.computed.get_mut().clear();self.environment=next;}
        self
    }
    fn child(&self, element: Element) -> Self {
        self.clone().into_child(element)
    }
    fn into_child(mut self, mut element: Element) -> Self {
        let before = (!self.computed.get_mut().is_empty()).then(|| self.tree.clone());
        // Look ahead without consuming a style slot: constructing a descendant
        // does not guarantee its style will be requested next (or at all).
        element.parent = Some(self.parent);
        let tree = self.replay.as_ref().and_then(|replay| {
            let slots = replay.lock();
            let matching_tree = |path: &StyleContext| {
                let (leaf, ancestors) = path.tree.nodes.split_last()?;
                (*leaf == element && ancestors == self.tree.nodes).then(|| path.tree.clone())
            };
            slots.next_path().and_then(matching_tree)
                .or_else(|| slots.previous_path().and_then(matching_tree))
        });
        if let Some(tree) = tree {
            self.parent = self.tree.nodes.len();
            self.tree = tree;
        } else {
            self.parent = Arc::make_mut(&mut self.tree).push(element, Some(self.parent));
        }
        if before.is_some_and(|tree| !self.sheet.preserves_computed_prefix(&tree, &self.tree)) {
            self.computed.get_mut().clear();
        }
        self
    }
    /// Derive a native component's semantic path while preparing geometry. This
    /// does not consume traversal identities or mutate the measurement cache.
    pub fn descendant(&self, element: Element) -> Self {
        self.child(element)
    }
    /// Add the real preceding siblings for a decorative compositor measuring nth-child styles.
    pub fn with_preceding_siblings(&self, elements: &[Element]) -> Self {
        let mut next = self.clone();
        for element in elements {
            Arc::make_mut(&mut next.tree).push(element.clone(), Some(next.parent));
        }
        if !next.computed.get_mut().is_empty() && !self.sheet.preserves_computed_prefix(&self.tree, &next.tree) {
            next.computed.get_mut().clear();
        }
        next
    }
    fn layout_child(
        self,
        mut element: Element,
        native_id: Option<ElementId>,
        window: &Window,
        cx: &mut App,
    ) -> Self {
        if self.sheet.requires_complete_tree() {
            return semantic_tree::register(self, element, native_id, window, cx);
        }
        if !self.sheet.has_container_rules() {
            return self.into_child(element);
        }
        if cx.try_global::<ContainerLayouts>().is_none() {
            cx.set_global(ContainerLayouts::default());
        }
        let key = format!(
            "{}/{}:{}#{}.{}:{native_id:?}",
            self.layout_path,
            window.current_element_path(),
            element.tag,
            element.id,
            element.classes.join(".")
        );
        let cache = cx
            .global_mut::<ContainerLayouts>()
            .0
            .entry(window.window_handle().window_id())
            .or_default();
        let (path, size) = cache.path_and_size(&self.sheet, key, window.layout_pass());
        element.content_size = size;
        let mut child = self.into_child(element);
        child.layout_path = path;
        child
    }
    /// Whether the same semantic child will see precisely the same cascade.
    /// The measurement cache is derived from these inputs and is not part of their identity.
    pub fn same_cascade(&self, other: &Self) -> bool {
        self.environment == other.environment && self.same_document_path(other)
    }

    fn same_document_path(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.sheet,&other.sheet)
            && self.parent==other.parent
            && self.layout_path==other.layout_path && self.transformed==other.transformed
            && self.presented_colors==other.presented_colors
            && (Arc::ptr_eq(&self.defaults,&other.defaults)||self.defaults==other.defaults)
            && (Arc::ptr_eq(&self.tree,&other.tree)||self.tree==other.tree)
    }
    fn can_replay(&self, path: &Self) -> bool {
        self.same_document_path(path)
            && (self.environment == path.environment
                || path.environment.zip(self.environment).is_some_and(|(before, after)| {
                    self.sheet.can_replay_at_size(&path.computed.borrow(), before, after)
                }))
    }
    pub fn compute(&self, element: Element) -> ComputedStyle {
        // The temporary child has dropped its cache, so its leaf is unique.
        Arc::unwrap_or_clone(self.compute_shared(element))
    }
    pub fn compute_shared(&self, element: Element) -> Arc<ComputedStyle> {
        self.child(element).current_style_shared()
    }
    /// The already established semantic parent, for native baseline decorations
    /// and leaf glyphs that share that element's computed style.
    pub fn current_style(&self) -> ComputedStyle {
        clone_style(&self.current_style_shared())
    }
    pub fn current_style_shared(&self) -> Arc<ComputedStyle> {
        self.style_at(self.parent)
    }
    fn layout_style(&mut self) -> &mut Arc<ComputedStyle> {
        self.current_style_shared();
        self.computed.get_mut().get_mut(&self.parent).unwrap()
    }

    fn replay_variant(
        &self,
        resolve: impl FnOnce(&mut ReplaySlot, &ComputedStyle) -> Arc<ComputedStyle>,
    ) -> Option<Arc<ComputedStyle>> {
        let mut replay = self.replay.as_ref()?.lock();
        let index = replay.cursor.checked_sub(1)?;
        let slot = replay.paths.get_mut(index)?;
        let cache = self.computed.borrow();
        let base = cache.get(&self.parent)?;
        // A callback may already have visited another node.
        if slot.path.parent != self.parent
            || !Arc::ptr_eq(base, slot.path.computed.borrow().get(&self.parent)?)
        {
            return None;
        }
        Some(resolve(slot, base))
    }

    fn generated_style(&self) -> Option<Arc<ComputedStyle>> {
        self.replay.as_ref()?;
        self.current_style_shared();
        self.replay_variant(|slot, base| {
            slot.generated.get_or_insert_with(|| {
                let mut style = clone_style(base);
                style.patch = base.generated_paint_patch();
                Arc::new(style)
            }).clone()
        })
    }

    fn style_at(&self, target: usize) -> Arc<ComputedStyle> {
        let Some(replay) = &self.replay else {
            return self.compute_style(target);
        };
        if target == self.parent && !self.computed.borrow().contains_key(&target) {
            let mut slots = replay.lock();
            // A geometry query can be followed immediately by layout of the
            // same node. Keep its slot current for generated/presented paint.
            if let Some(path) = slots.previous_path()
                && self.can_replay(path)
            {
                self.computed.replace(path.computed.borrow().clone());
                return self.compute_style(target);
            }
            let slot = slots.cursor;
            if slot < 128 {
                let hit = slots.reuse(self);
                slots.cursor += 1;
                if hit {
                    let path = &slots.paths[slot].path;
                    self.computed.replace(path.computed.borrow().clone());
                    return self.compute_style(target);
                }
                let style = self.compute_style(target);
                let mut path = self.clone();
                path.replay = None; // Stored paths must not retain the replay itself.
                let entry = ReplaySlot { path, generated: None, presented: None };
                slots.paths.push(entry);
                return style;
            }
        }
        self.compute_style(target)
    }

    fn compute_style(&self, target: usize) -> Arc<ComputedStyle> {
        let mut cache = self.computed.borrow_mut();
        let cached = cache.get(&target);
        let _timing = profile::measure(profile::Phase::Compute { cache_hit: cached.is_some() });
        if let Some(style) = cached {
            return style.clone();
        }
        // Reapply animated colors in ancestor order only after prefix invalidation.
        for (&node, &color) in self.presented_colors.range(..=target) {
            if !cache.contains_key(&node) {
                self.sheet.compute_shared_with_cache(
                    &self.tree, node, &self.defaults, self.environment, &mut cache,
                );
                style_mut(cache.get_mut(&node).unwrap()).set_presentation_color(color);
            }
        }
        self.sheet.compute_shared_with_cache(
            &self.tree,
            target,
            &self.defaults,
            self.environment,
            &mut cache,
        )
    }
    /// Geometry owners can consume a real ancestor's computed declarations
    /// without rebuilding a duplicate selector tree or advancing layout IDs.
    pub fn ancestor_style(&self, class: &str) -> Option<ComputedStyle> {
        self.ancestor_style_shared(class).map(|style| clone_style(&style))
    }
    pub fn ancestor_style_shared(&self, class: &str) -> Option<Arc<ComputedStyle>> {
        let mut index = self.parent;
        loop {
            let node = &self.tree.nodes[index];
            if node.classes.iter().any(|value| value == class) {
                return Some(self.style_at(index));
            }
            index = node.parent?;
        }
    }
    fn present_color(&mut self, color: gpui::Hsla) {
        let rgba:gpui::Rgba=color.into();
        let channel=|v:f32|(v.clamp(0.,1.)*255.).round() as u8;
        let color = twilight_theme::native_style::Color::Rgba([
            channel(rgba.r), channel(rgba.g), channel(rgba.b), channel(rgba.a),
        ]);
        self.presented_colors.insert(self.parent, color);
        let presented = self.replay_variant(|slot, base| {
            if let Some((previous, style)) = &slot.presented
                && *previous == color
            {
                return style.clone();
            }
            let style = Arc::new(clone_style(base).with_presentation_color(color));
            slot.presented = Some((color, style.clone()));
            style
        });
        if let Some(style) = self.computed.get_mut().get_mut(&self.parent) {
            if let Some(presented) = presented {
                *style = presented;
            } else {
                style_mut(style).set_presentation_color(color);
            }
        }
    }
}

/// The resolved-style callback sees the generated patch, but descendants must
/// inherit the original cascade. A fresh layout node owns its cache entry.
struct PaintStyle<'a> {
    style: &'a mut Arc<ComputedStyle>,
    original: Option<StylePatch>,
}
impl<'a> PaintStyle<'a> {
    fn new(style: &'a mut Arc<ComputedStyle>, generated: bool, image: Option<BackgroundLayer>) -> Self {
        let original = if generated || (image.is_some() && style.patch.background_image.is_none()) {
            let style = style_mut(style);
            let patch = if generated { style.generated_paint_patch() } else { style.patch.clone() };
            let original = std::mem::replace(&mut style.patch, patch);
            if let Some(image) = image {
                style.set_background_image(image);
            }
            Some(original)
        } else {
            None
        };
        Self { style, original }
    }
}
impl Drop for PaintStyle<'_> {
    fn drop(&mut self) {
        if let Some(original) = self.original.take() {
            style_mut(self.style).patch = original;
        }
    }
}

#[derive(Default)]
struct ActiveScopes(HashMap<WindowId, StyleContext>);
impl Global for ActiveScopes {}

#[derive(Default)]
struct WindowContainerLayouts {
    pass: u64,
    ordinals: HashMap<(usize, String), usize>,
    sheets: HashMap<usize, SheetContainerLayouts>,
}
struct SheetContainerLayouts {
    sheet: Weak<NativeStylesheet>,
    sizes: HashMap<String, ContainerSize>,
}
impl WindowContainerLayouts {
    fn sizes(&mut self, sheet: &Arc<NativeStylesheet>) -> &mut HashMap<String, ContainerSize> {
        &mut self
            .sheets
            .entry(Arc::as_ptr(sheet) as usize)
            .or_insert_with(|| SheetContainerLayouts {
                sheet: Arc::downgrade(sheet),
                sizes: HashMap::new(),
            })
            .sizes
    }
    fn path_and_size(
        &mut self,
        sheet: &Arc<NativeStylesheet>,
        key: String,
        pass: u64,
    ) -> (String, Option<ContainerSize>) {
        if self.pass != pass {
            self.pass = pass;
            self.ordinals.clear();
            self.sheets
                .retain(|_, entry| entry.sheet.strong_count() > 0);
        }
        let ordinal = self
            .ordinals
            .entry((Arc::as_ptr(sheet) as usize, key.clone()))
            .or_default();
        let path = format!("{key}[{ordinal}]");
        *ordinal += 1;
        let size = self.sizes(sheet).get(&path).copied();
        (path, size)
    }
}
#[derive(Default)]
struct ContainerLayouts(HashMap<WindowId, WindowContainerLayouts>);
impl Global for ContainerLayouts {}

/// A detached retained presentation has its own container measurements and
/// audit records; its layout passes must not advance the live document's IDs.
pub fn with_isolated_layout<R>(
    context: Option<StyleContext>, window: &mut Window, cx: &mut App,
    draw: impl FnOnce(&mut Window, &mut App) -> R,
) -> R {
    let id = window.window_handle().window_id();
    let previous = cx.default_global::<ActiveScopes>().0.remove(&id);
    if let Some(context) = context { cx.default_global::<ActiveScopes>().0.insert(id, context); }
    let layouts = cx.default_global::<ContainerLayouts>().0.remove(&id);
    let semantics=semantic_tree::take(id,cx);
    let audit = cx.try_global::<NativeStyleAudit>().map(|_| ()).map(|_| cx.remove_global::<NativeStyleAudit>());
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| draw(window, cx)));
    cx.default_global::<ActiveScopes>().0.remove(&id);
    if let Some(previous) = previous { cx.default_global::<ActiveScopes>().0.insert(id, previous); }
    cx.default_global::<ContainerLayouts>().0.remove(&id);
    if let Some(layouts) = layouts { cx.default_global::<ContainerLayouts>().0.insert(id, layouts); }
    semantic_tree::restore(id,semantics,cx);
    if let Some(audit) = audit { cx.set_global(audit); }
    match result { Ok(value) => value, Err(panic) => std::panic::resume_unwind(panic) }
}

fn current_ref<'a>(window: &Window, cx: &'a App) -> Option<&'a StyleContext> {
    cx.try_global::<ActiveScopes>()?
        .0
        .get(&window.window_handle().window_id())
}

pub fn current(window: &Window, cx: &App) -> Option<StyleContext> {
    current_ref(window, cx).cloned()
}

#[derive(Clone)]
pub struct ControlStyle {
    context: Option<StyleContext>,
    semantic: Element,
    full_style: bool,
    metrics: crate::native_style_paint::StyleMetrics,
}
impl ControlStyle {
    /// Composite native controls retain the source wrapper and its inner editor.
    pub(crate) fn descendant(&self, semantic: Element) -> Self {
        Self {
            context: self.context.as_ref().map(|context| context.descendant(self.semantic.clone())),
            semantic,
            full_style: self.full_style,
            metrics: self.metrics,
        }
    }
    pub(crate) fn input_text_style(&self, foreground: gpui::Hsla, placeholder: gpui::Hsla, selection: gpui::Hsla) -> crate::settings_text_input::InputTextStyle {
        use twilight_theme::native_style::{Color, PseudoElement};
        let mut result = crate::settings_text_input::InputTextStyle { placeholder, selection, selected_foreground: foreground, caret: foreground };
        let Some(context) = &self.context else { return result; };
        let parent = context.descendant(self.semantic.clone());
        let style = parent.current_style_shared();
        let foreground = style.properties.get("color").and_then(|v| Color::parse(v))
            .map_or(foreground, |v| crate::native_style_paint::color(v, foreground));
        result.caret = style.properties.get("caret-color").and_then(|v| Color::parse(v))
            .map_or(foreground, |v| crate::native_style_paint::color(v, foreground));
        let css_color = |color: gpui::Hsla| { let rgba=gpui::Rgba::from(color); format!("rgba({},{},{},{})", rgba.r*255.,rgba.g*255.,rgba.b*255.,rgba.a) };
        let paint = |kind, color| parent.compute_shared(Element::pseudo(kind).baseline("color", &css_color(color)));
        let hint = paint(PseudoElement::Placeholder, placeholder);
        let selected = parent.compute_shared(Element::pseudo(PseudoElement::Selection)
            .baseline("color", &css_color(foreground)).baseline("background-color", &css_color(selection)));
        let read = |style: &ComputedStyle, name: &str, base| style.properties.get(name).and_then(|v| Color::parse(v)).map_or(base, |v| crate::native_style_paint::color(v,foreground));
        result.placeholder = read(&hint,"color",placeholder);
        result.selection = read(&selected,"background-color",selection);
        result.selected_foreground = read(&selected,"color",foreground);
        result
    }
    pub fn new(semantic: Element, window: &Window, cx: &App) -> Self {
        let text = window.text_style();
        let context = current(window, cx);
        if let Some(context) = &context {
            if let Some(audit) = cx.try_global::<NativeStyleAudit>() {
                let key = format!("{}.{}", semantic.tag, semantic.classes.join("."));
                audit.record_shared(window, key, context.compute_shared(semantic.clone()));
            }
        }
        Self {
            context,
            semantic,
            full_style: false,
            metrics: crate::native_style_paint::StyleMetrics {
                viewport: [
                    window.viewport_size().width.as_f32(),
                    window.viewport_size().height.as_f32(),
                ],
                font_px: text.font_size.to_pixels(window.rem_size()).as_f32(),
                root_font_px: window.rem_size().as_f32(),
                current_color: text.color,
            },
        }
    }
    pub fn apply<T: Styled>(&self, element: T) -> T {
        self.apply_state(element, self.semantic.state)
    }
    pub fn full_style(mut self, enabled: bool) -> Self {
        self.full_style = enabled;
        self
    }
    pub fn apply_state<T: Styled>(
        &self,
        element: T,
        state: twilight_theme::native_style::ElementState,
    ) -> T {
        let Some(context) = &self.context else {
            return element;
        };
        let mut semantic = self.semantic.clone();
        semantic.state = state;
        let style = context.compute_shared(semantic);
        let generated;
        let patch = if self.full_style {
            generated = style.generated_paint_patch();
            &generated
        } else {
            &style.patch
        };
        crate::native_style_paint::apply(element, patch, self.metrics)
    }
    pub fn hover<T: Styled>(&self, element: T) -> T {
        let mut s = self.semantic.state;
        s.hover = true;
        self.apply_state(element, s)
    }
    pub fn active<T: Styled>(&self, element: T) -> T {
        let mut s = self.semantic.state;
        s.hover = true;
        s.active = true;
        self.apply_state(element, s)
    }
    pub fn focus<T: Styled>(&self, element: T) -> T {
        let mut s = self.semantic.state;
        s.focus = true;
        self.apply_state(element, s)
    }
    pub fn focus_visible<T: Styled>(&self, element: T) -> T {
        let mut s = self.semantic.state;
        s.focus = true;
        s.focus_visible = true;
        self.apply_state(element, s)
    }
    pub fn solid_outline(&self) -> Option<(Pixels, Pixels, gpui::Hsla, Pixels)> {
        use twilight_theme::native_style::{Color, Length};
        let style = self.context.as_ref()?.compute_shared(self.semantic.clone());
        let properties = &style.properties;
        if properties.get("outline-style")?.as_str() != "solid" {
            return None;
        }
        let pixels = |key: &str| match Length::parse(properties.get(key)?)? {
            Length::Px(value) => Some(px(value)),
            Length::Em(value) => Some(px(value * style.font_px)),
            Length::Rem(value) => Some(px(value * style.root_font_px)),
            _ => None,
        };
        let width = pixels("outline-width")?;
        if width <= px(0.) { return None; }
        let offset = pixels("outline-offset").unwrap_or(px(0.));
        let color = properties.get("outline-color").and_then(|value| Color::parse(value)).unwrap_or(Color::Current);
        let current = style.properties.get("color").and_then(|value| Color::parse(value))
            .map(|color| crate::native_style_paint::color(color, self.metrics.current_color))
            .unwrap_or(self.metrics.current_color);
        let radius = pixels("border-top-left-radius").unwrap_or(px(0.));
        Some((width, offset, crate::native_style_paint::color(color, current), radius))
    }
    pub fn patch(&self) -> Option<twilight_theme::native_style::StylePatch> {
        self.context
            .as_ref()
            .map(|c| {
                let style = c.compute(self.semantic.clone());
                if self.full_style { style.generated_paint_patch() } else { style.patch }
            })
    }
    pub fn font_size(&self, default: f32) -> f32 {
        use twilight_theme::native_style::Length;
        self.patch()
            .and_then(|p| p.font_size)
            .map(|length| match length {
                Length::Px(n) => n,
                Length::Em(n) => n * self.metrics.font_px,
                Length::Rem(n) => n * self.metrics.root_font_px,
                Length::Percent(n) => n * self.metrics.font_px / 100.,
                Length::Vw(n) => n * self.metrics.viewport[0] / 100.,
                Length::Vh(n) => n * self.metrics.viewport[1] / 100.,
                Length::Auto => default,
            })
            .unwrap_or(default)
    }
    /// Replaced textarea height, wrapping, selection and IME share CSS leading.
    /// Opt-in full-style controls do not change any existing native input contract.
    pub fn textarea_metrics(&self, default: (f32, f32)) -> (f32, f32) {
        if !self.full_style { return default; }
        self.context.as_ref().map(|c| textarea_metrics(&c.compute_shared(self.semantic.clone()), self.metrics, default)).unwrap_or(default)
    }
}

fn textarea_metrics(style: &ComputedStyle, metrics: crate::native_style_paint::StyleMetrics, default: (f32, f32)) -> (f32, f32) {
    use twilight_theme::native_style::Length;
    let number = |property: &str, default: f32| {
        style.properties.get(property).and_then(|v| Length::parse(v)).map(|v| match v {
            Length::Px(v) => v, Length::Em(v) => v * style.font_px, Length::Rem(v) => v * style.root_font_px,
            Length::Vw(v) => v * metrics.viewport[0] / 100., Length::Vh(v) => v * metrics.viewport[1] / 100.,
            _ => default,
        }).unwrap_or(default)
    };
    let line = style.properties.get("line-height").and_then(|v| v.parse::<f32>().ok())
        .map(|v| v * style.font_px).unwrap_or_else(|| number("line-height", default.0));
    let padding = number("padding-top", default.1) + number("padding-bottom", default.1);
    let border = number("border-top-width", 1.) + number("border-bottom-width", 1.);
    (line, (padding + border - 2.) / 2.)
}

/// Preserve the exact parent path while marking an existing production surface.
pub trait NativeStyleElement: GpuiElement + Styled + Sized {
    fn css_scope(self, tag: &str, classes: &[&str]) -> NativeStyleScope<Self> {
        scope(self, Element::new(tag, classes))
    }
}
impl<E: GpuiElement + Styled> NativeStyleElement for E {}

fn with_scope<R>(
    slot: &mut Option<StyleContext>,
    window: &mut Window,
    cx: &mut App,
    run: impl FnOnce(&mut Window, &mut App) -> R,
) -> R {
    // Only this traversal owns the context. Move its cache into the active
    // window and back instead of cloning it for layout, prepaint and paint.
    let Some(context) = slot.take() else {
        return run(window, cx);
    };
    if cx.try_global::<ActiveScopes>().is_none() {
        cx.set_global(ActiveScopes::default());
    }
    let id = window.window_handle().window_id();
    let complete=context.sheet.requires_complete_tree()||context.sheet.has_stacking_rules()||context.sheet.has_display_rules();
    let inline=context.sheet.has_display_rules();
    let previous = cx.global_mut::<ActiveScopes>().0.insert(id, context);
    let result = window.with_css_inline_layout(inline,|window|if complete {window.with_uncached_layout(|window|run(window,cx))}else{run(window,cx)});
    let active = &mut cx.global_mut::<ActiveScopes>().0;
    *slot = if let Some(previous) = previous {
        active.insert(id, previous)
    } else {
        active.remove(&id)
    };
    result
}

/// Root scopes carry the active compiled stylesheet. Child scopes inherit only
/// from their real parent during traversal, rather than a mutable render flag.
pub struct NativeStyleScope<E> {
    element: Option<E>,
    prepare: Option<Box<dyn FnOnce(E, &mut Element, &mut Window, &mut App) -> E>>,
    state_styles: Option<Box<dyn FnOnce(E, ControlStyle) -> E>>,
    resolved_style: Option<Box<dyn FnOnce(E, Option<&twilight_theme::native_style::ComputedStyle>, &mut Window, &mut App) -> E>>,
    inherit_presented_color: bool,
    generated_paint: bool,
    drawn: Option<AnyElement>,
    displayed: bool,
    css_visibility: Option<gpui::Visibility>,
    css_stacking: Option<gpui::CssStackingStyle>,
    semantic: Element,
    preceding_siblings: Vec<Element>,
    root: Option<StyleContext>,
    context: Option<StyleContext>,
    background_plane: Option<AnyElement>,
    background_underlay: Option<AnyElement>,
    css_outset_shadow: Option<(Corners<Pixels>, Vec<BoxShadow>)>,
    separate_outset_shadow: bool,
    baseline_image: Option<twilight_theme::native_style::BackgroundLayer>,
    baseline_backdrop_filter: Option<crate::theme_cx::ResolvedFilter>,
    paint_self: bool,
    transformed_background: bool,
    layout_id: Option<LayoutId>,
    measure_container: bool,
    layout_observer: Option<Box<dyn Fn(ContainerSize, &mut Window, &mut App)>>,
    bounds_observer: Option<Box<dyn Fn(Bounds<Pixels>, &mut Window, &mut App)>>,
}
pub fn scope<E>(element: E, semantic: Element) -> NativeStyleScope<E> {
    NativeStyleScope {
        element: Some(element),
        prepare: None,
        state_styles: None,
        resolved_style: None,
        inherit_presented_color: false,
        generated_paint: false,
        drawn: None,
        displayed: true,
        css_visibility: None,
        css_stacking: None,
        semantic,
        preceding_siblings: Vec::new(),
        root: None,
        context: None,
        background_plane: None,
        background_underlay: None,
        css_outset_shadow: None,
        separate_outset_shadow: false,
        baseline_image: None,
        baseline_backdrop_filter: None,
        paint_self: true,
        transformed_background: false,
        layout_id: None,
        measure_container: false,
        layout_observer: None,
        bounds_observer: None,
    }
}
impl<E> NativeStyleScope<E> {
    /// Real siblings supplied by the owning builder, in DOM order. They are
    /// selector evidence only; their already-rendered boxes are not duplicated.
    pub fn preceding_siblings(mut self, elements: Vec<Element>) -> Self {
        self.preceding_siblings = elements;
        self
    }
    /// Paint a generated CSS box from its complete computed declarations. Native
    /// components with existing baseline paint keep the ordinary authored patch.
    pub fn generated_paint(mut self) -> Self {
        self.generated_paint=true;
        self
    }
    /// Let semantic descendants inherit the animated color returned by the
    /// resolved-style hook. Ordinary scopes retain their computed CSS colors.
    pub fn inherit_presented_color(mut self) -> Self {
        self.inherit_presented_color=true;
        self
    }
    /// Observe real layout for native geometry that consumes CSS container units.
    /// The observer may request a same-frame retry when its input changes.
    pub fn observe_layout(
        mut self,
        observe: impl Fn(ContainerSize, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.layout_observer = Some(Box::new(observe));
        self
    }
    /// Observe the actual logical border box for continuous pointer ratios.
    pub fn observe_bounds(mut self, observe: impl Fn(Bounds<Pixels>, &mut Window, &mut App) + 'static) -> Self {
        self.bounds_observer = Some(Box::new(observe));
        self
    }
    /// Explicit native background image, separate from the element's `.bg()`
    /// color. Authored color longhands retain it; image/shorthand rules replace it.
    pub fn background_image(
        mut self,
        image: Option<twilight_theme::native_style::BackgroundLayer>,
    ) -> Self {
        self.baseline_image = image;
        self
    }
    /// Native backdrop defaults share the CSS background plane, beneath its
    /// color and inside its resolved corners. An authored filter, including
    /// `none`, replaces this default rather than painting a second blur layer.
    pub fn baseline_backdrop_filter(mut self, filter: &str) -> Self {
        self.baseline_backdrop_filter = Some(crate::parse_css_filter(filter));
        self
    }
    /// Independent app wallpaper/lighting sits beneath this component's authored
    /// background. Standalone page decorations remain ordinary child elements.
    pub fn background_underlay(mut self, underlay: AnyElement) -> Self {
        self.background_underlay = Some(underlay);
        self
    }
    /// Paint resolved CSS outset shadows below the backdrop and background,
    /// clipping away the rounded interior. Inset shadows stay on the element.
    pub fn css_outset_shadow(mut self) -> Self {
        self.separate_outset_shadow = true;
        self
    }
    /// CSS Transforms makes fixed backgrounds on transformed elements and their
    /// descendants use the element positioning area, while computed stays fixed.
    pub fn transformed_background(mut self) -> Self {
        self.transformed_background = true;
        self
    }
    /// Read actual control state before constructing the semantic ancestry, so
    /// descendant selectors see the same state as their interactive parent.
    pub fn prepare(
        mut self,
        prepare: impl FnOnce(E, &mut Element, &mut Window, &mut App) -> E + 'static,
    ) -> Self {
        self.prepare = Some(Box::new(prepare));
        self
    }
    /// Resolve interactive styles during layout, when the element's complete
    /// semantic ancestry is available. Existing controls keep their own defaults.
    pub fn style_states(mut self, apply: impl FnOnce(E, ControlStyle) -> E + 'static) -> Self {
        self.state_styles = Some(Box::new(apply));
        self
    }
    /// Refine a control's resolved colors for a native transition after CSS wins
    /// the cascade, before constructing its image or backdrop layers.
    pub fn resolve_style(mut self, apply: impl FnOnce(E, Option<&twilight_theme::native_style::ComputedStyle>, &mut Window, &mut App) -> E + 'static) -> Self {
        self.resolved_style = Some(Box::new(apply));
        self
    }
    /// Split preview planes retain semantic ancestry while rendering only the
    /// foreground. The separate background plane owns its background CSS.
    pub fn paint_self(mut self, enabled: bool) -> Self {
        self.paint_self = enabled;
        self
    }
    pub fn css_id(mut self, id: &str) -> Self {
        self.semantic.id = id.into();
        self
    }
    pub fn css_attribute(mut self, key: &str, value: &str) -> Self {
        self.semantic.attributes.insert(key.into(), value.into());
        self
    }
    /// Native baseline declarations participate in CSS cascade without changing
    /// existing component paint. Useful for semantic containment and root fonts.
    pub fn css_baseline(mut self, property: &str, value: &str) -> Self {
        self.semantic.baseline.insert(property.into(), value.into());
        self
    }
    pub fn document(mut self, context: StyleContext) -> Self {
        self.root = Some(context);
        self
    }
    /// Classic already inherits the shell document. In Nova, recreate its
    /// ancestry locally without allowing selectors to match sibling pages.
    pub fn playback_document(self, theme: Option<&ActiveThemeState>) -> Self {
        match theme.and_then(|t| t.playback_override.as_deref()).and_then(StyleContext::from_theme) {
            Some(document) => self.document(document.descendant(Element::new("div", &["app-shell"]))),
            None => self,
        }
    }
}
impl<E: Styled> Styled for NativeStyleScope<E> {
    fn style(&mut self) -> &mut StyleRefinement {
        self.element
            .as_mut()
            .expect("scope is still being built")
            .style()
    }
}
impl<E: ParentElement> ParentElement for NativeStyleScope<E> {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.element
            .as_mut()
            .expect("scope is still being built")
            .extend(elements);
    }
}
impl<E: GpuiElement + Styled> GpuiElement for NativeStyleScope<E> {
    type RequestLayoutState = ();
    type PrepaintState = ();
    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut element = self.element.take().expect("scope layout runs once");
        if let Some(prepare) = self.prepare.take() {
            element = prepare(element, &mut self.semantic, window, cx);
        }
        if let Some(display)=element.style().display {
            self.semantic.baseline.entry("display".into()).or_insert_with(||match display {gpui::Display::Flex=>"flex",gpui::Display::Grid=>"grid",gpui::Display::None=>"none",_=>"block"}.into());
        }
        if let Some(font) = element.style().text.font_size {
            self.semantic
                .baseline
                .entry("font-size".into())
                .or_insert_with(|| format!("{}px", font.to_pixels(window.rem_size()).as_f32()));
        }
        let native_id = element.id();
        let is_root = self.root.is_some();
        self.context = self
            .root
            .take()
            .or_else(|| current(window, cx))
            .map(|parent| {
                let mut parent = parent.with_viewport(
                    window.viewport_size().width.as_f32(),
                    window.viewport_size().height.as_f32(),
                ).with_preferences(cx.try_global::<NativeMediaPreferences>().is_some_and(|p|p.reduced_motion),ActiveThemeState::for_window(window,cx).is_some_and(|t|t.palette.is_dark));
                if is_root && !parent.tree.nodes[0].baseline.contains_key("font-size") {
                    Arc::make_mut(&mut parent.tree).nodes[0]
                        .baseline
                        .insert("font-size".into(), format!("{}px", window.rem_size().as_f32()));
                    parent.computed.get_mut().clear();
                }
                if !self.preceding_siblings.is_empty() {
                    parent = parent.with_preceding_siblings(&self.preceding_siblings);
                }
                let mut child = parent.layout_child(self.semantic.clone(), native_id, window, cx);
                child.transformed |= self.transformed_background;
                child
            });
        if let Some(apply) = self.state_styles.take() {
            element = apply(
                element,
                ControlStyle::new(self.semantic.clone(), window, cx),
            );
        }
        if self.context.is_some()
            || self.baseline_image.is_some()
            || self.baseline_backdrop_filter.is_some()
        {
            let sheet = self.context.as_ref().map(|c| &c.sheet);
            let containers = sheet.is_some_and(|s| s.has_container_rules());
            let display = sheet.is_some_and(|s| s.has_display_rules());
            let stacking = sheet.is_some_and(|s| s.has_stacking_rules());
            let fixed_to_element = self.context.as_ref().is_some_and(|c| c.transformed);
            // A baseline image belongs to this element, not to the cascade.
            let mut generated = if self.generated_paint && self.baseline_image.is_none() {
                self.context.as_ref().and_then(StyleContext::generated_style)
            } else {
                None
            };
            let needs_patch = self.generated_paint && generated.is_none();
            let mut fallback;
            let cached = if let Some(style) = &mut generated {
                style
            } else if let Some(context) = &mut self.context {
                context.layout_style()
            } else {
                fallback = Arc::default();
                &mut fallback
            };
            let paint = PaintStyle::new(cached, needs_patch, self.baseline_image.take());
            let computed = &*paint.style;
            self.measure_container = containers && computed.container.inline_size;
            if display {
                let css=element.style().css_layout.get_or_insert_with(Default::default);
                css.font_px=computed.font_px;
                for key in ["text-align","white-space","vertical-align"] {
                    if let Some(value)=computed.properties.get(key){css.properties.insert(key.into(),value.clone());}
                }
            }
            if stacking {
                static IDENTITIES:std::sync::atomic::AtomicU64=std::sync::atomic::AtomicU64::new(1);
                let positioned=computed.properties.get("position").map_or(element.style().position.is_some(),|p|p!="static");
                let z_index = computed.patch.z_index.flatten().filter(|_| {
                    positioned || current_ref(window, cx).is_some_and(|parent| {
                        matches!(
                            parent.current_style_shared().properties.get("display").map(String::as_str),
                            Some("flex" | "grid" | "inline-flex" | "inline-grid")
                        )
                    })
                });
                let isolate=computed.patch.isolation==Some(true)||self.transformed_background
                    ||computed.properties.get("transform").is_some_and(|p|p!="none")
                    ||matches!(computed.properties.get("position").map(String::as_str),Some("fixed"|"sticky"))
                    ||computed.patch.opacity.or(element.style().opacity).is_some_and(|p|p<1.);
                self.css_stacking=Some(gpui::CssStackingStyle {
                    identity:IDENTITIES.fetch_add(1,std::sync::atomic::Ordering::Relaxed),
                    z_index, isolate,
                });
            }
            if cx.try_global::<NativeStyleAudit>().is_some() {
                let key = if self.semantic.id.is_empty() {
                    self.semantic.classes.join(".")
                } else {
                    format!("#{}", self.semantic.id)
                };
                cx.global::<NativeStyleAudit>()
                    .record_shared(window, key, computed.clone());
            }
            let text = window.text_style();
            let metrics = crate::native_style_paint::StyleMetrics {
                viewport: [
                    window.viewport_size().width.as_f32(),
                    window.viewport_size().height.as_f32(),
                ],
                font_px: text.font_size.to_pixels(window.rem_size()).as_f32(),
                root_font_px: window.rem_size().as_f32(),
                current_color: text.color,
            }
            .with_patch_color(&computed.patch);
            // Foreground-only scopes still own interaction and display. Their
            // separate background painter must not make hidden content clickable.
            if let Some(enabled)=computed.patch.pointer_events { element.style().pointer_events=Some(enabled); }
            if let Some(visible)=computed.patch.visibility { element.style().css_visibility=Some(if visible{gpui::Visibility::Visible}else{gpui::Visibility::Hidden}); }
            if let Some(display)=computed.patch.display.as_deref() {
                element.style().display=Some(match display {"none"=>gpui::Display::None,"flex"|"inline-flex"=>gpui::Display::Flex,"grid"|"inline-grid"=>gpui::Display::Grid,_=>gpui::Display::Block});
            }
            if self.paint_self {
                crate::native_style_paint::apply_scoped(element.style(), &computed.patch, metrics);
                if let Some(apply) = self.resolved_style.take() {
                    element = apply(element, Some(computed), window, cx);
                }
                let layers = computed.patch.background_layers.as_deref().unwrap_or_default();
                let filter = resolved_backdrop_filter(computed, self.baseline_backdrop_filter);
                if layers.iter().any(|layer| {
                    !matches!(
                        layer.image,
                        twilight_theme::native_style::BackgroundImage::None
                    )
                }) || filter.blur_px > 0.
                    || filter.saturate != 1.
                {
                    let style = element.style();
                    let background = style.background.take();
                    let border_px = |width: Option<gpui::AbsoluteLength>| {
                        width.map_or(px(0.), |width| width.to_pixels(window.rem_size()))
                    };
                    let spec = crate::native_style_surface::SurfaceSpec {
                        background,
                        radii: style.corner_radii.clone(),
                        border_widths: gpui::Edges {
                            top: border_px(style.border_widths.top),
                            right: border_px(style.border_widths.right),
                            bottom: border_px(style.border_widths.bottom),
                            left: border_px(style.border_widths.left),
                        },
                        layers: layers.to_vec(),
                        metrics,
                        blur: filter.blur_px,
                        saturation: filter.saturate,
                        opacity: style.opacity,
                        fixed_to_element,
                    };
                    self.background_plane =
                        Some(crate::native_style_surface::plane(spec, window, cx));
                }
            }
        }
        if let Some(apply) = self.resolved_style.take() {
            element = apply(element, None, window, cx);
        }
        if self.separate_outset_shadow {
            let style = element.style();
            let opacity = style.opacity.unwrap_or(1.);
            if let Some(shadows) = style.box_shadow.as_mut() {
                let mut outset = Vec::new();
                shadows.retain(|shadow| {
                    if shadow.inset {
                        true
                    } else {
                        let mut shadow = shadow.clone();
                        shadow.color = shadow.color.opacity(opacity);
                        outset.push(shadow);
                        false
                    }
                });
                if !outset.is_empty() {
                    let rem = window.rem_size();
                    let radius = |value: Option<gpui::AbsoluteLength>| {
                        value.map_or(px(0.), |r| r.to_pixels(rem))
                    };
                    let corners = &style.corner_radii;
                    let radii = Corners {
                        top_left: radius(corners.top_left),
                        top_right: radius(corners.top_right),
                        bottom_left: radius(corners.bottom_left),
                        bottom_right: radius(corners.bottom_right),
                    };
                    self.css_outset_shadow = Some((radii, outset));
                }
            }
        }
        if self.inherit_presented_color {
            if let (Some(context),Some(color))=(self.context.as_mut(),element.style().text.color)
                && !context.native_color_inheritance
            {
                context.present_color(color);
            }
        }
        self.displayed = element.style().display != Some(gpui::Display::None);
        element.style().css_stacking=self.css_stacking;
        self.css_visibility=element.style().css_visibility;
        let mut drawn = element.into_any();
        let layout = with_scope(&mut self.context, window, cx, |window, cx| {
            drawn.request_layout(window, cx)
        });
        self.drawn = Some(drawn);
        self.layout_id = Some(layout);
        (layout, ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        if !self.displayed { return; }
        if let Some(observe) = &self.bounds_observer {
            let bounds = window.unsnapped_layout_bounds(self.layout_id.expect("scope was laid out"));
            observe(bounds, window, cx);
        }
        if let Some(observe) = &self.layout_observer {
            let size = window.layout_content_size(self.layout_id.expect("scope was laid out"));
            observe(
                ContainerSize {
                    width: size.width.as_f32(),
                    height: size.height.as_f32(),
                },
                window,
                cx,
            );
        }
        if self.measure_container {
            let size = window.layout_content_size(self.layout_id.expect("scope was laid out"));
            let measured = ContainerSize {
                width: size.width.as_f32(),
                height: size.height.as_f32(),
            };
            let context = self.context.as_ref().expect("measured semantic scope");
            if context.semantic_document.is_some() {
                semantic_tree::measure(context,measured,window,cx);
            } else {
            let cache = cx
                .global_mut::<ContainerLayouts>()
                .0
                .get_mut(&window.window_handle().window_id())
                .expect("layout cache exists");
            let previous = cache
                .sizes(&context.sheet)
                .insert(context.layout_path.clone(), measured);
            if previous.is_none_or(|old| {
                (old.width - measured.width).abs() > 0.001
                    || (old.height - measured.height).abs() > 0.001
            }) {
                window.request_layout_retry();
            }
            }
        }
        let drawn = self.drawn.as_mut().expect("scope layout precedes prepaint");
        window.with_css_stacking(self.css_stacking,false,false,|window| window.with_css_visibility(self.css_visibility,|window| {
        if let Some(underlay) = self.background_underlay.as_mut() {
            underlay.prepaint_as_root(
                bounds.origin,
                bounds.size.map(gpui::AvailableSpace::Definite),
                window,
                cx,
            );
        }
        if let Some(plane) = self.background_plane.as_mut() {
            plane.prepaint_as_root(
                bounds.origin,
                bounds.size.map(gpui::AvailableSpace::Definite),
                window,
                cx,
            );
        }
        with_scope(&mut self.context, window, cx, |window, cx| {
            drawn.prepaint(window, cx);
        });
        }));
        if let Some(context)=&self.context {semantic_tree::finish(context,window,cx);}
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if !self.displayed { return; }
        let drawn = self.drawn.as_mut().expect("scope layout precedes paint");
        window.with_css_stacking(self.css_stacking,false,true,|window| window.with_css_visibility(self.css_visibility,|window| {
        if let Some(underlay) = self.background_underlay.as_mut() {
            underlay.paint(window, cx);
        }
        if let Some((radii, shadows)) = &self.css_outset_shadow {
            window.paint_css_outset_shadows(
                bounds,
                radii.clamp_radii_for_quad_size(bounds.size),
                shadows,
            );
        }
        if let Some(plane) = self.background_plane.as_mut() {
            plane.paint(window, cx);
        }
        with_scope(&mut self.context, window, cx, |window, cx| drawn.paint(window, cx));
        }));
    }
}

fn resolved_backdrop_filter(
    computed: &ComputedStyle,
    baseline: Option<crate::theme_cx::ResolvedFilter>,
) -> crate::theme_cx::ResolvedFilter {
    computed
        .patch
        .backdrop_filter
        .as_deref()
        .map(crate::parse_css_filter)
        .or(baseline)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use twilight_theme::native_style::Color;

    #[test]
    fn component_replay_checks_the_cascade_not_just_traversal_order() {
        let sheet = Arc::new(NativeStylesheet::parse(
            "button{color:var(--ink)}button:hover{color:#ff0000}@media(max-width:640px){button{opacity:.5}}",
        ).unwrap());
        let replay = SharedReplay::default();
        let render = |width, ink: &str, hover| {
            let defaults = IndexMap::from([("--ink".into(), ink.into())]);
            let mut button = Element::new("button", &[]);
            button.state.hover = hover;
            StyleContext::document(sheet.clone(), defaults, &IndexMap::new())
                .start_replay(replay.clone())
                .with_viewport(width, 600.)
                .compute_shared(button)
        };
        let initial = render(800., "#123456", false);
        assert!(Arc::ptr_eq(&initial, &render(800., "#123456", false)));
        assert_eq!(render(800., "#123456", true).patch.color, Color::parse("#ff0000"));
        assert_eq!(render(800., "#123456", false).patch.color, Color::parse("#123456"));
        assert_eq!(render(800., "#654321", false).patch.color, Color::parse("#654321"));
        assert_eq!(render(640., "#654321", false).patch.opacity, Some(0.5));
        assert_eq!(Arc::strong_count(&replay), 1);
    }

    #[test]
    fn component_tree_reuse_checks_ancestors_and_does_not_advance_replay() {
        let sheet = Arc::new(NativeStylesheet::parse(
            ".regular button{color:#123456}.changed button{color:#654321}",
        ).unwrap());
        let replay = SharedReplay::default();
        let render = |class| {
            let root = StyleContext::document(sheet.clone(), IndexMap::new(), &IndexMap::new())
                .start_replay(replay.clone())
                .descendant(Element::new("div", &[class]));
            let _unused = root.descendant(Element::new("span", &[]));
            let button = root.descendant(Element::new("button", &[]));
            assert_eq!(replay.lock().cursor, 0);
            let style = button.current_style_shared();
            (button.tree, style)
        };
        let first = render("regular");
        let same = render("regular");
        assert!(Arc::ptr_eq(&first.0, &same.0));
        assert!(Arc::ptr_eq(&first.1, &same.1));
        let changed = render("changed");
        assert!(!Arc::ptr_eq(&first.0, &changed.0));
        assert_eq!(changed.1.patch.color, Color::parse("#654321"));
    }

    #[test]
    fn adjacent_measurement_and_layout_share_one_replay_slot() {
        use twilight_theme::native_style::PseudoElement;

        let sheet = Arc::new(NativeStylesheet::parse(
            "button::before{content:'';color:#123456}button::after{content:'';color:#abcdef}",
        ).unwrap());
        let replay = SharedReplay::default();
        let render = || {
            let button = StyleContext::document(sheet.clone(), IndexMap::new(), &IndexMap::new())
                .start_replay(replay.clone())
                .descendant(Element::new("button", &[]));
            let before = Element::pseudo(PseudoElement::Before);
            let measured = button.compute_shared(before.clone());
            let layout = button.descendant(before);
            let paint = layout.generated_style().unwrap();
            assert!(Arc::ptr_eq(&measured, &layout.current_style_shared()));
            assert_eq!(paint.patch.color, Color::parse("#123456"));
            assert_eq!(replay.lock().cursor, 1);
            let next = button.compute_shared(Element::pseudo(PseudoElement::After));
            assert_eq!(next.patch.color, Color::parse("#abcdef"));
            assert_eq!(replay.lock().cursor, 2);
            (paint, next)
        };
        let first = render();
        let second = render();
        assert!(Arc::ptr_eq(&first.0, &second.0));
        assert!(Arc::ptr_eq(&first.1, &second.1));
    }

    #[test]
    fn adjacent_reads_recheck_baseline_media_and_presented_color() {
        let sheet = Arc::new(NativeStylesheet::parse(
            "button{color:#123456}@media(max-width:640px){span{opacity:.5}}",
        ).unwrap());
        let mut parent = StyleContext::document(sheet, IndexMap::new(), &IndexMap::new())
            .start_replay(SharedReplay::default()).with_viewport(800., 600.)
            .descendant(Element::new("button", &[]));
        parent.current_style_shared();
        let icon = Element::new("span", &[]);
        let measured = parent.compute_shared(icon.clone());
        let flex = icon.baseline("display", "flex");
        let layout = parent.compute_shared(flex.clone());
        assert!(!Arc::ptr_eq(&measured, &layout));
        assert_eq!(layout.properties["display"], "flex");
        parent.present_color(gpui::rgb(0xabcdef).into());
        let animated = parent.compute_shared(flex.clone());
        assert_eq!(animated.patch.color, Color::parse("#abcdef"));
        let narrow = parent.with_viewport(640., 600.).compute_shared(flex);
        assert_eq!(narrow.patch.opacity, Some(0.5));
    }

    #[test]
    fn caption_replay_matches_full_sheet_across_dock_breakpoints() {
        let full = Arc::new(NativeStylesheet::parse("").unwrap());
        let shell = Arc::new(NativeStylesheet::shell_baseline().unwrap());
        let defaults = IndexMap::from([("--te-font-size-body".into(), "14px".into())]);
        for classes in [&["title-bar"][..], &["title-bar", "title-bar-immersive"][..]] {
            let replay = SharedReplay::default();
            let render = |sheet, width, cached| {
                let mut doc = StyleContext::document(sheet, defaults.clone(), &IndexMap::new());
                if cached {
                    doc = doc.start_replay(replay.clone());
                }
                let root = doc.with_viewport(width, 760.).descendant(
                    Element::new("div", classes).attribute("data-v-te-title-bar", ""),
                );
                let root_style = root.current_style_shared();
                let dock = root.descendant(Element::new("div", &["page-dock"])
                    .attribute("data-v-te-page-dock", ""));
                let dock_style = dock.current_style_shared();
                let label = dock.compute_shared(Element::new("span", &["page-dock-action-label"])
                    .attribute("data-v-te-page-dock", ""));
                (root_style, dock_style, label)
            };
            let wide = render(shell.clone(), 1280., true);
            assert!(Arc::ptr_eq(&wide.2, &render(shell.clone(), 1040., true).2));
            for width in [1040., 1020., 641., 640., 1280.] {
                let actual = render(shell.clone(), width, true);
                assert_eq!(actual, render(full.clone(), width, false));
                assert_eq!(actual.2.properties.get("display").is_some_and(|v| v == "none"), width <= 1020.);
            }
        }
    }

    #[test]
    fn caption_replay_recomputes_viewport_dependent_ancestor_fonts() {
        let sheet = Arc::new(NativeStylesheet::shell_baseline().unwrap());
        for unit in ["vw", "cqw"] {
            let replay = SharedReplay::default();
            let render = |width| {
                let doc = StyleContext::document(sheet.clone(), IndexMap::new(), &IndexMap::new())
                    .start_replay(replay.clone()).with_viewport(width, 600.);
                let parent = doc.descendant(Element::new("div", &[])
                    .baseline("font-size", &format!("2{unit}")));
                parent.current_style_shared();
                parent.compute_shared(Element::new("span", &[]))
            };
            assert_eq!(render(800.).font_px, 16.);
            assert_eq!(render(1000.).font_px, 20.);
        }
    }

    #[test]
    fn replay_variants_follow_the_base_style_and_last_presented_color() {
        let sheet = Arc::new(NativeStylesheet::parse(
            "button{color:var(--ink)}button:hover{color:#ff0000}",
        ).unwrap());
        let replay = SharedReplay::default();
        let render = |hover, ink: &str, color| {
            let mut button = Element::new("button", &[]);
            button.state.hover = hover;
            let mut context = StyleContext::document(
                sheet.clone(), IndexMap::from([("--ink".into(), ink.into())]), &IndexMap::new(),
            ).start_replay(replay.clone()).descendant(button);
            let paint = context.generated_style().unwrap();
            let base = context.current_style_shared();
            assert_eq!(paint.patch, base.generated_paint_patch());
            context.present_color(gpui::rgb(color).into());
            (paint, context.current_style_shared())
        };
        let first = render(false, "#123456", 0x112233);
        profile::begin();
        let same = render(false, "#123456", 0x112233);
        assert_eq!(profile::finish().unwrap().deep_clones, 0);
        assert!(Arc::ptr_eq(&first.0, &same.0));
        assert!(Arc::ptr_eq(&first.1, &same.1));
        let changed = render(false, "#123456", 0x987654);
        assert!(Arc::ptr_eq(&first.0, &changed.0));
        assert_eq!(first.1.patch.color, Color::parse("#112233"));
        assert_eq!(changed.1.patch.color, Color::parse("#987654"));
        let hovered = render(true, "#123456", 0x987654);
        assert_eq!(hovered.0.patch.color, Color::parse("#ff0000"));
        assert!(!Arc::ptr_eq(&changed.1, &hovered.1));
        let themed = render(false, "#445566", 0x987654);
        assert_eq!(themed.0.patch.color, Color::parse("#445566"));
    }

    #[test]
    fn replay_does_not_store_a_parents_paint_in_the_last_child_slot() {
        let sheet = Arc::new(NativeStylesheet::parse(
            "button{color:#123456}span{color:#654321}",
        ).unwrap());
        let parent = StyleContext::document(sheet, IndexMap::new(), &IndexMap::new())
            .start_replay(SharedReplay::default())
            .descendant(Element::new("button", &[]));
        parent.current_style_shared();
        let child = parent.descendant(Element::new("span", &[]));
        child.current_style_shared();
        assert!(parent.generated_style().is_none());
        assert_eq!(child.generated_style().unwrap().patch.color, Color::parse("#654321"));
    }

    #[test]
    fn replayed_controls_inherit_the_current_animation_color() {
        let sheet = Arc::new(NativeStylesheet::parse("button{color:#112233}").unwrap());
        let replay = SharedReplay::default();
        let render = |color| {
            let mut parent = StyleContext::document(sheet.clone(), IndexMap::new(), &IndexMap::new())
                .start_replay(replay.clone())
                .descendant(Element::new("button", &[]));
            let base = parent.current_style_shared();
            parent.present_color(gpui::rgb(color).into());
            (base, parent.compute_shared(Element::new("span", &[])))
        };
        let (before, first) = render(0xabcdef);
        let (after, second) = render(0x998877);
        assert!(Arc::ptr_eq(&before, &after));
        assert_eq!(first.patch.color, Color::parse("#abcdef"));
        assert_eq!(second.patch.color, Color::parse("#998877"));
    }

    #[test]
    fn shared_reads_reuse_the_cached_cascade_and_owned_reads_are_independent() {
        let sheet = Arc::new(NativeStylesheet::parse(
            ".panel{--ink:#123456;display:grid}.caption{color:var(--ink)}",
        ).unwrap());
        let panel = StyleContext::document(sheet, IndexMap::new(), &IndexMap::new())
            .descendant(Element::new("section", &["panel"]));
        let caption = Element::new("span", &["caption"]);
        profile::begin();
        let first = panel.current_style_shared();
        let second = panel.current_style_shared();
        let child = panel.descendant(caption.clone());
        let leaf = child.current_style_shared();
        let ancestor = child.ancestor_style_shared("panel").unwrap();
        let shared = profile::finish().unwrap();
        assert!(Arc::ptr_eq(&first, &second));
        assert!(Arc::ptr_eq(&first, &ancestor));
        assert_eq!(shared.computations, 4);
        assert_eq!(shared.cache_hits, 2);
        assert_eq!(shared.deep_clones, 0);
        assert_eq!(first.properties["display"], "grid");
        assert_eq!(leaf.patch.color, Color::parse("#123456"));
        assert_eq!(*leaf, panel.compute(caption.clone()));
        assert_eq!(*leaf, *panel.compute_shared(caption));

        profile::begin();
        let mut owned = panel.current_style();
        assert_eq!(profile::finish().unwrap().deep_clones, 1);
        assert_eq!(owned, *first);
        Arc::make_mut(&mut owned.variables).clear();
        assert_eq!(panel.current_style_shared().variables["--ink"], "#123456");
    }

    #[test]
    fn generated_paint_and_baseline_image_are_local_to_the_paint_callback() {
        let image = StylePatch::background("linear-gradient(115deg,transparent,#2563eb17)")
            .unwrap().background_layers.unwrap().remove(0);
        let mut context = StyleContext::document(
            Arc::new(NativeStylesheet::parse(".card{background-size:contain}").unwrap()),
            IndexMap::new(), &IndexMap::new(),
        ).descendant(Element::new("div", &["card"]).baseline("color", "#123456"));
        let original = context.current_style();
        let mut expected = original.clone();
        expected.patch = expected.generated_paint_patch();
        let expected = expected.with_background_image(image.clone());
        profile::begin();
        {
            let paint = PaintStyle::new(context.layout_style(), true, Some(image.clone()));
            assert_eq!(**paint.style, expected);
            assert_ne!(paint.style.patch, original.patch);
        }
        assert_eq!(profile::finish().unwrap().deep_clones, 0);
        assert_eq!(*context.current_style_shared(), original);
        let audit_snapshot = {
            let paint = PaintStyle::new(context.layout_style(), true, Some(image));
            Arc::clone(paint.style)
        };
        assert_eq!(*audit_snapshot, expected);
        assert_eq!(*context.current_style_shared(), original);
    }
    #[test]
    fn css_textarea_rows_follow_font_leading_padding_and_border() {
        let root = StyleContext::document(Arc::new(NativeStylesheet::parse(".editor{font-size:18px;line-height:1.75}textarea{font:inherit;padding:12px 10px;border:3px solid black}").unwrap()), IndexMap::new(), &IndexMap::new());
        let style = root.descendant(Element::new("div", &["editor"])).compute(Element::new("textarea", &[]));
        let metrics = crate::native_style_paint::StyleMetrics { viewport:[1180.,800.], font_px:14., root_font_px:16., current_color:gpui::Hsla::white() };
        let (line, inset) = textarea_metrics(&style, metrics, (24.5, 10.));
        assert_eq!(line, 31.5);
        assert_eq!(inset, 14.);
        assert_eq!(line * 7. + inset * 2. + 2., 250.5);
    }
    #[test]
    fn geometry_reads_the_real_ancestor_without_changing_the_leaf_context() {
        let sheet = Arc::new(NativeStylesheet::parse(
            ".streaming-content-body{padding-bottom:34px}.streaming-page.has-player .streaming-content-body{padding-bottom:126px}.custom .streaming-content-body{padding-bottom:132px!important}.leaf{padding-bottom:7px}",
        ).unwrap());
        let document = StyleContext::document(sheet, IndexMap::new(), &IndexMap::new());
        for (classes, expected) in [
            (&["streaming-page"][..], "34px"),
            (&["streaming-page", "has-player"][..], "126px"),
            (&["streaming-page", "has-player", "custom"][..], "132px"),
        ] {
            let leaf = document.descendant(Element::new("div", classes))
                .descendant(Element::new("div", &["streaming-content-body"]))
                .descendant(Element::new("section", &["detail-stage"]))
                .descendant(Element::new("div", &["leaf"]));
            assert_eq!(leaf.ancestor_style("streaming-content-body").unwrap().properties["padding-bottom"], expected);
            assert_eq!(leaf.current_style().properties["padding-bottom"], "7px");
            assert!(leaf.ancestor_style("missing").is_none());
        }
    }
    #[test]
    fn backdrop_default_is_opt_in_and_works_without_a_css_context() {
        let plain = scope(gpui::div(), Element::new("span", &["badge"]));
        assert!(plain.baseline_backdrop_filter.is_none());
        assert_eq!(
            resolved_backdrop_filter(&ComputedStyle::default(), plain.baseline_backdrop_filter),
            crate::theme_cx::ResolvedFilter::default(),
        );
        let badge = plain.baseline_backdrop_filter("blur(8px)");
        assert_eq!(
            resolved_backdrop_filter(&ComputedStyle::default(), badge.baseline_backdrop_filter),
            crate::parse_css_filter("blur(8px)"),
        );
    }
    #[test]
    fn authored_backdrop_replaces_native_default_and_none_clears_it() {
        let sheet = Arc::new(NativeStylesheet::parse(
            ".solid{background:#2563eb;border-radius:3px}.authored{backdrop-filter:blur(16px) saturate(1.4)}.clear{backdrop-filter:none}",
        ).unwrap());
        let root = StyleContext::document(sheet, IndexMap::new(), &IndexMap::new());
        let baseline = Some(crate::parse_css_filter("blur(8px)"));
        assert_eq!(
            resolved_backdrop_filter(&root.compute(Element::new("span", &["solid"])), baseline),
            baseline.unwrap(),
        );
        assert_eq!(
            resolved_backdrop_filter(&root.compute(Element::new("span", &["authored"])), baseline),
            crate::parse_css_filter("blur(16px) saturate(1.4)"),
        );
        assert_eq!(
            resolved_backdrop_filter(&root.compute(Element::new("span", &["clear"])), baseline),
            crate::theme_cx::ResolvedFilter::default(),
        );
    }
    #[test]
    fn inherited_body_leading_scales_with_authored_font_without_redefining_normal() {
        let sheet = Arc::new(NativeStylesheet::parse(
            ".row{font:inherit}.subtitle{font-size:12px}.normal{font-size:12px;line-height:normal}"
        ).unwrap());
        let root = StyleContext::document(sheet, IndexMap::new(), &IndexMap::new());
        let row = root.descendant(Element::new("button", &["row"]));
        let subtitle = row.compute(Element::new("span", &["subtitle"]));
        assert_eq!(subtitle.properties["line-height"], "1.65");
        assert_eq!(subtitle.authored_property("line-height"), Some("1.65"));
        assert_eq!(row.compute(Element::new("span", &["normal"])).properties["line-height"], "normal");
        let cloned = row.clone();
        assert!(Arc::ptr_eq(&row.tree, &cloned.tree));
        let child = cloned.descendant(Element::new("span", &["child"]));
        assert_eq!(child.tree.nodes.len(), row.tree.nodes.len() + 1);
        assert_eq!(row.tree.nodes.len(), cloned.tree.nodes.len());
    }
    #[test]
    fn animated_parent_color_inherits_but_explicit_child_and_sibling_colors_do_not_change() {
        let sheet=Arc::new(NativeStylesheet::parse(".parent{color:#ff0000}.parent:has(.selected){color:#00ff00}.own{color:#123456}.inherit{color:inherit}").unwrap());
        let root=StyleContext::document(sheet,IndexMap::new(),&IndexMap::new());
        let mut parent=root.child(Element::new("button",&["parent"]));
        let before = parent.current_style_shared();
        let sibling = parent.clone();
        parent.present_color(gpui::rgb(0x998877).into());
        assert_eq!(before.patch.color,Color::parse("#ff0000"));
        assert!(Arc::ptr_eq(&before, &sibling.current_style_shared()));
        let presented = parent.current_style_shared();
        assert_eq!(*presented, before.as_ref().clone().with_presentation_color(Color::parse("#998877").unwrap()));
        assert!(Arc::ptr_eq(&presented, &parent.current_style_shared()));
        let child = parent.descendant(Element::new("span", &["label"]));
        assert!(Arc::ptr_eq(&presented, &child.ancestor_style_shared("parent").unwrap()));
        for classes in [&["label"][..],&["inherit"][..],&["selected"][..]] {
            assert_eq!(parent.compute(Element::new("span",classes)).patch.color,Color::parse("#998877"));
        }
        assert_eq!(parent.compute(Element::new("span",&["own"])).patch.color,Color::parse("#123456"));
        assert_eq!(root.compute(Element::new("button",&["parent"])).patch.color,Color::parse("#ff0000"));
    }
    #[test]
    fn computed_prefix_is_reused_without_leaking_child_state_or_relational_matches() {
        let sheet=Arc::new(NativeStylesheet::parse(".parent{--ink:#123456}.parent:has(.selected){--ink:#654321}.parent:focus-within{--ink:#456789}.leaf{color:var(--ink)}.leaf:hover{color:red}").unwrap());
        let parent=StyleContext::document(sheet,IndexMap::new(),&IndexMap::new())
            .with_viewport(1180.,760.).child(Element::new("div",&["parent"]));
        parent.current_style();
        let original=parent.computed.borrow()[&parent.parent].clone();
        let plain=parent.child(Element::new("span",&["leaf"]));
        assert_eq!(plain.current_style().patch.color,Color::parse("#123456"));
        assert!(Arc::ptr_eq(&original,&plain.computed.borrow()[&parent.parent]));
        let selected=parent.child(Element::new("span",&["leaf","selected"]));
        assert_eq!(selected.current_style().patch.color,Color::parse("#654321"));
        let mut focused=Element::new("span",&["leaf"]);focused.state.focus=true;
        assert_eq!(parent.compute(focused).patch.color,Color::parse("#456789"));
        let mut hovered=Element::new("span",&["leaf"]);hovered.state.hover=true;
        assert_eq!(parent.compute(hovered).patch.color,Color::parse("red"));
        assert_eq!(parent.compute(Element::new("span",&["leaf"])).patch.color,Color::parse("#123456"));
        assert!(Arc::ptr_eq(&original,&parent.computed.borrow()[&parent.parent]));
    }
    #[test]
    fn preceding_siblings_and_observed_child_focus_do_not_leak_between_builders() {
        let sheet = Arc::new(NativeStylesheet::parse(".group + .group{color:red}.group ~ .last{opacity:.5}label:focus-within{color:blue}label:focus{opacity:.1}").unwrap());
        let parent = StyleContext::document(sheet, IndexMap::new(), &IndexMap::new())
            .descendant(Element::new("div", &["toolbar"]));
        let group = Element::new("div", &["group"]);
        let siblings = parent.with_preceding_siblings(&[group.clone()]);
        assert_eq!(siblings.compute(group.clone()).patch.color, Color::parse("red"));
        assert_eq!(siblings.compute(Element::new("div", &["last"])).patch.opacity, Some(0.5));
        assert!(parent.compute(group.clone()).patch.color.is_none());
        let separated = parent.with_preceding_siblings(&[group, Element::new("span", &[])]);
        assert!(separated.compute(Element::new("div", &["group"])).patch.color.is_none());
        let mut label = Element::new("label", &[]);
        label.state.focus_within = true;
        let style = parent.compute(label);
        assert_eq!(style.patch.color, Color::parse("blue"));
        assert!(style.patch.opacity.is_none());
    }
    #[test]
    fn container_cache_keeps_multiple_documents_and_siblings_separate() {
        let a =
            Arc::new(NativeStylesheet::parse("@container(min-width:1px){.x{color:red}}").unwrap());
        let b =
            Arc::new(NativeStylesheet::parse("@container(min-width:2px){.x{color:blue}}").unwrap());
        let mut cache = WindowContainerLayouts::default();
        let (a0, _) = cache.path_and_size(&a, "root/card".into(), 1);
        let (a1, _) = cache.path_and_size(&a, "root/card".into(), 1);
        let (b0, _) = cache.path_and_size(&b, "root/card".into(), 1);
        assert_ne!(a0, a1);
        cache.sizes(&a).insert(
            a0.clone(),
            ContainerSize {
                width: 500.,
                height: 200.,
            },
        );
        cache.sizes(&a).insert(
            a1.clone(),
            ContainerSize {
                width: 900.,
                height: 200.,
            },
        );
        cache.sizes(&b).insert(
            b0.clone(),
            ContainerSize {
                width: 700.,
                height: 200.,
            },
        );
        assert_eq!(
            cache
                .path_and_size(&a, "root/card".into(), 2)
                .1
                .unwrap()
                .width,
            500.
        );
        assert_eq!(
            cache
                .path_and_size(&b, "root/card".into(), 2)
                .1
                .unwrap()
                .width,
            700.
        );
        assert_eq!(
            cache
                .path_and_size(&a, "root/card".into(), 2)
                .1
                .unwrap()
                .width,
            900.
        );
        drop(b);
        cache.path_and_size(&a, "root/card".into(), 3);
        assert_eq!(cache.sheets.len(), 1);
    }
    #[test]
    fn control_style_queries_never_consume_layout_sibling_identity() {
        let sheet = Arc::new(
            NativeStylesheet::parse("@container(min-width:1px){button{color:red}}").unwrap(),
        );
        let document = StyleContext::document(sheet.clone(), IndexMap::new(), &IndexMap::new());
        let mut cache = WindowContainerLayouts::default();
        let (first, _) = cache.path_and_size(&sheet, "root/card".into(), 1);
        for _ in 0..4 {
            document.compute(Element::new("button", &[]));
        }
        let (second, _) = cache.path_and_size(&sheet, "root/card".into(), 1);
        assert_eq!(first, "root/card[0]");
        assert_eq!(second, "root/card[1]");
        let mut other_window = WindowContainerLayouts::default();
        assert!(
            other_window
                .path_and_size(&sheet, "root/card".into(), 1)
                .1
                .is_none()
        );
    }
    #[test]
    fn preview_and_main_viewports_share_css_without_leaking_conditions() {
        let sheet=Arc::new(NativeStylesheet::parse(":root{--card:#edf5f5}@media (max-width:800px){:root{--card:#ee7187}}@media (min-width:1400px){:root{--card:#5ab5cb}}.feature-card{background-color:var(--card)}").unwrap());
        let document = StyleContext::document(sheet, IndexMap::new(), &IndexMap::new());
        let card = Element::new("div", &["feature-card"]);
        let narrow = document.clone().with_viewport(640., 760.);
        let main = document.clone().with_viewport(1180., 760.);
        let wide = document.clone().with_viewport(1600., 760.);
        assert_eq!(
            narrow.compute(card.clone()).patch.background,
            Some(Color::Rgba([238, 113, 135, 255]))
        );
        assert_eq!(
            main.compute(card.clone()).patch.background,
            Some(Color::Rgba([237, 245, 245, 255]))
        );
        assert_eq!(
            wide.compute(card.clone()).patch.background,
            Some(Color::Rgba([90, 181, 203, 255]))
        );
        assert_eq!(
            main.with_viewport(640., 760.).compute(card.clone()),
            narrow.compute(card)
        );
    }
    #[test]
    fn media_preferences_invalidate_only_the_document_that_changed() {
        let sheet = Arc::new(NativeStylesheet::parse(
            ":root{--ink:#112233}@media(prefers-color-scheme:dark){:root{--ink:#aabbcc}}@media(prefers-reduced-motion:reduce){button{opacity:.25}}button{color:var(--ink)}"
        ).unwrap());
        let document = StyleContext::document(sheet, IndexMap::new(), &IndexMap::new()).with_viewport(800.,600.).with_preferences(false,false);
        let button = Element::new("button", &[]);
        let original = document.compute(button.clone());
        let preview = document.clone().with_preferences(true,true);
        let changed = preview.compute(button.clone());
        assert_eq!(changed.patch.color, Some(Color::Rgba([170,187,204,255])));
        assert_eq!(changed.patch.opacity, Some(0.25));
        assert_eq!(document.compute(button.clone()), original);
        assert_eq!(preview.with_viewport(900.,600.).compute(button.clone()), changed);
        assert_eq!(document.with_preferences(true,true).with_preferences(false,false).compute(button), original);
    }
    #[test]
    fn settings_search_placeholder_keeps_original_specificity_and_focus() {
        let build = |css: &str| {
            let context = StyleContext::document(Arc::new(NativeStylesheet::parse(css).unwrap()), IndexMap::new(), &IndexMap::new())
                .descendant(Element::new("div", &["settings-preview-page"]).attribute("data-settings-layout", "categories"));
            ControlStyle {
                context: Some(context), semantic: Element::new("div", &["settings-search-box", "settings-nav-search"]), full_style: false,
                metrics: crate::native_style_paint::StyleMetrics { viewport:[1480.,850.], font_px:14., root_font_px:16., current_color:gpui::Hsla::black() },
            }
        };
        let mut input = Element::new("input", &["settings-search-input"]);
        input.id = "settings-search-input".into();
        let read = |control: &ControlStyle| control.input_text_style(gpui::Hsla::black(), gpui::Hsla::white(), gpui::Hsla::black()).placeholder;
        let default = read(&build("").descendant(input.clone()));
        assert_eq!(read(&build("input::placeholder{color:#ae1267}").descendant(input.clone())), default);
        let sheet = build("#settings-search-input::placeholder{color:#ae1267}#settings-search-input:focus::placeholder{color:#175c91}");
        assert_eq!(read(&sheet.descendant(input.clone())), gpui::rgb(0xae1267).into());
        input.state.focus = true;
        assert_eq!(read(&sheet.descendant(input)), gpui::rgb(0x175c91).into());
    }
    #[test]
    fn native_style_caret_inherits_and_auto_uses_the_input_foreground() {
        let read = |css: &str, classes: &[&str]| {
            let context = StyleContext::document(Arc::new(NativeStylesheet::parse(css).unwrap()), IndexMap::new(), &IndexMap::new())
                .descendant(Element::new("div", &["holder"]));
            ControlStyle { context:Some(context), semantic:Element::new("input", classes), full_style:false,
                metrics:crate::native_style_paint::StyleMetrics { viewport:[800.,600.], font_px:14., root_font_px:16., current_color:gpui::Hsla::black() },
            }.input_text_style(gpui::Hsla::black(),gpui::Hsla::white(),gpui::Hsla::black()).caret
        };
        let css = ".holder{caret-color:#ae1267}input{color:#175c91}.auto{caret-color:auto}.current{caret-color:currentColor}.hidden{caret-color:transparent}";
        assert_eq!(read(css,&[]),gpui::rgb(0xae1267).into());
        assert_eq!(read(css,&["auto"]),gpui::rgb(0x175c91).into());
        assert_eq!(read(css,&["current"]),gpui::rgb(0x175c91).into());
        assert_eq!(read(css,&["hidden"]).a,0.);
        assert_eq!(read("input{color:#175c91}",&[]),gpui::rgb(0x175c91).into());
    }
    #[test]
    fn shell_icon_keeps_its_own_color_and_reads_parent_hover() {
        let sheet =
            Arc::new(NativeStylesheet::parse(".menu-item{color:#e4edf7!important}").unwrap());
        let defaults = IndexMap::from([
            ("--te-navigation-icon".into(), "#64748b".into()),
            ("--te-navigation-hover-text".into(), "#0f172a".into()),
        ]);
        let document = StyleContext::document(sheet, defaults, &IndexMap::new());
        let mut button =
            Element::new("button", &["menu-item"]).attribute("data-v-te-side-menu", "");
        let icon = Element::new("span", &["item-icon"]).attribute("data-v-te-side-menu", "");
        let ordinary = document.child(button.clone()).compute(icon.clone());
        assert_eq!(ordinary.properties["color"], "#64748b");
        button.state.hover = true;
        let hovered = document.child(button.clone()).compute(icon.clone());
        assert_eq!(hovered.properties["color"], "#0f172a");
        button.classes.push("active".into());
        let active = document.child(button).compute(icon);
        assert_eq!(active.properties["color"], "#e4edf7");
    }

    #[test]
    fn background_shorthand_resets_image_but_color_longhand_preserves_it() {
        let element = Element::new("main", &["main-content"]);
        for (css, replaces) in [
            (".main-content{background-color:#e0d2b0}", false),
            (".main-content{background:#e0d2b0}", true),
            (".main-content{background-image:none}", true),
        ] {
            let document = StyleContext::document(
                Arc::new(NativeStylesheet::parse(css).unwrap()),
                IndexMap::new(),
                &IndexMap::new(),
            );
            assert_eq!(
                document
                    .child(element.clone())
                    .current_style()
                    .patch
                    .background_image
                    .is_some(),
                replaces,
                "{css}"
            );
        }
    }
    #[test]
    fn sibling_paths_keep_their_own_local_variable_values() {
        let sheet=Arc::new(NativeStylesheet::parse(":root{--panel:#112233}.settings-section{--panel:#445566}button{background:var(--panel)}").unwrap());
        let document = StyleContext::document(sheet, IndexMap::new(), &IndexMap::new());
        let shell = document.child(Element::new("div", &["app-shell"]));
        let card = shell.child(Element::new("div", &["settings-section"]));
        assert_eq!(
            card.compute(Element::new("button", &[])).patch.background,
            Some(Color::Rgba([68, 85, 102, 255]))
        );
        assert_eq!(
            shell.compute(Element::new("button", &[])).patch.background,
            Some(Color::Rgba([17, 34, 51, 255]))
        );
    }
}
