//! Compiled Workshop CSS for native semantic elements.
//!
//! Lightning CSS parses declarations/selectors. Cascade keeps raw custom properties
//! until the winning declarations are known, then computes variables at each element.
//! GPUI consumes the typed paint/geometry patch without a second CSS interpretation.

#[path = "native_style/background.rs"]
mod background;
mod gradient_interpolation;
pub use gradient_interpolation::{
    GradientInterpolation, Hue as GradientHue, Space as GradientColorSpace,
};
#[path = "native_style/container.rs"]
mod container;
#[path = "native_style/keyframes.rs"]
pub mod keyframes;
#[path = "native_style/logical.rs"]
mod logical;
#[path = "native_style/media.rs"]
mod media;
mod nesting;
mod ordinal;
#[path = "native_style/properties.rs"]
mod properties;
#[path = "native_style/selector.rs"]
mod selector;
mod supports;
mod typography;
#[cfg(test)]
mod text_flow_tests;
pub use typography::FontFamilyEntry;
#[cfg(test)]
mod interaction_tests;
pub use supports::native_backdrop_channels;
#[path = "native_style/value.rs"]
mod value;

pub use background::{
    AngularStop, BackgroundAttachment, BackgroundImage, BackgroundLayer, BackgroundRepeat,
    BackgroundSize, GradientDirection, GradientPosition, GradientStop, RadialExtent, RadialSize,
};
pub use container::{ContainerDescriptor, ContainerSize};
use indexmap::IndexMap;
use lightningcss::{
    properties::{Property, PropertyId, custom::CustomPropertyName},
    rules::CssRule,
    stylesheet::{ParserFlags, ParserOptions, PrinterOptions, StyleSheet},
    visit_types,
    visitor::{Visit, VisitTypes, Visitor},
};
pub use media::MediaEnvironment;
pub use properties::{Color, LayoutPatch, Length, StylePatch};
use selector::{CandidateKey, Selector};
pub use selector::{Element, ElementState, ElementTree, PseudoElement};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use value::{Expression, Variables};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NativeStylesheet {
    inline_images: InlineImages,
    rules: Vec<Rule>,
    rule_index: RuleIndex,
    replay_conditions: Vec<Condition>,
    capabilities: SheetCapabilities,
    keyframes: BTreeMap<String, Vec<keyframes::Definition>>,
    prefix_sensitive: Vec<Selector>,
    /// Features outside the native mapping remain visible to the author.
    pub unsupported: BTreeSet<String>,
}

// A copied custom-property map must not duplicate megabytes of artwork per node.
// Visit parsed URLs only. The authored CSS used for export stays unchanged.
#[derive(Clone, Debug, Default, PartialEq)]
struct InlineImages(Vec<String>);

impl<'i> Visitor<'i> for InlineImages {
    type Error = std::convert::Infallible;

    fn visit_types(&self) -> VisitTypes {
        visit_types!(URLS)
    }

    fn visit_url(&mut self, url: &mut lightningcss::values::url::Url<'i>) -> Result<(), Self::Error> {
        let source = url.url.trim();
        if source.len() >= 32 * 1024 && source.starts_with("data:image/")
            && crate::assets::is_theme_image_source(source)
        {
            let index = self.0.len();
            self.0.push(source.to_owned());
            url.url = format!("te-inline:{index}").into();
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
struct RuleIndex {
    ids: BTreeMap<String, Vec<usize>>,
    classes: BTreeMap<String, Vec<usize>>,
    tags: BTreeMap<String, Vec<usize>>,
    pseudos: BTreeMap<PseudoElement, Vec<usize>>,
    fallback: Vec<usize>,
}

impl RuleIndex {
    fn build(rules: &[Rule]) -> Self {
        let mut index = Self::default();
        for (rule_id, rule) in rules.iter().enumerate() {
            for selector in &rule.selectors {
                let bucket = match selector.candidate_key() {
                    Some(CandidateKey::Id(id)) => index.ids.entry(id.into()).or_default(),
                    Some(CandidateKey::Class(class)) => index.classes.entry(class.into()).or_default(),
                    Some(CandidateKey::Tag(tag)) => index.tags.entry(tag.to_ascii_lowercase()).or_default(),
                    Some(CandidateKey::Pseudo(pseudo)) => index.pseudos.entry(pseudo).or_default(),
                    None => &mut index.fallback,
                };
                if bucket.last() != Some(&rule_id) {
                    bucket.push(rule_id);
                }
            }
        }
        index
    }

    fn candidates(&self, element: &Element) -> Vec<usize> {
        let mut rules = self.fallback.clone();
        if let Some(pseudo) = element.pseudo {
            rules.extend(self.pseudos.get(&pseudo).into_iter().flatten().copied());
        }
        rules.extend(self.ids.get(&element.id).into_iter().flatten().copied());
        for class in &element.classes {
            rules.extend(self.classes.get(class).into_iter().flatten().copied());
        }
        // Match the selector's ASCII-insensitive comparison without allocating
        // for the lowercase tag names used by most native elements.
        let tag = if element.tag.bytes().any(|byte| byte.is_ascii_uppercase()) {
            std::borrow::Cow::Owned(element.tag.to_ascii_lowercase())
        } else {
            std::borrow::Cow::Borrowed(element.tag.as_str())
        };
        rules.extend(self.tags.get(tag.as_ref()).into_iter().flatten().copied());
        // A rule can arrive from multiple selector arms. Preserve its position
        // and let the matcher choose the highest specificity among all arms.
        rules.sort_unstable();
        rules.dedup();
        rules
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
struct SheetCapabilities {
    stacking: bool,
    display: bool,
    complete_tree: bool,
    authored_media: bool,
    container: bool,
}

impl SheetCapabilities {
    fn inspect(rules: &[Rule]) -> Self {
        let mut caps = Self::default();
        for rule in rules {
            caps.container |= rule.conditions.iter().any(|c| matches!(c, Condition::Container(_)));
            if rule.baseline == Baseline::None {
                caps.complete_tree |= rule.selectors.iter().any(Selector::requires_complete_tree);
                caps.authored_media |= rule.conditions.iter().any(|c| matches!(c, Condition::Media(_)));
                for declaration in &rule.declarations {
                    match declaration.property.as_str() {
                        "z-index" | "isolation" => caps.stacking = true,
                        "display" => caps.display = true,
                        _ => {}
                    }
                }
            }
        }
        caps
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Rule {
    selectors: Vec<Selector>,
    declarations: Vec<Declaration>,
    layer: Vec<u32>,
    baseline: Baseline,
    conditions: Vec<Condition>,
}

#[derive(Clone, Debug, PartialEq)]
enum Condition {
    Media(media::Condition),
    Container(container::Condition),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Baseline {
    None,
    Global,
    Settings,
    Shell,
    Library,
    Home,
    Archive,
    Streaming,
    Playing,
}

#[derive(Clone, Debug, PartialEq)]
struct Declaration {
    property: String,
    targets: Vec<DeclarationTarget>,
    value: Expression,
    has_variables: bool,
    important: bool,
    order: usize,
    baseline: Baseline,
}

#[derive(Clone, Debug)]
struct DeclarationTarget {
    name: String,
    literal: std::sync::OnceLock<Option<String>>,
}

impl PartialEq for DeclarationTarget {
    fn eq(&self, other: &Self) -> bool {
        // Warming a declaration must not change stylesheet equality.
        self.name == other.name
    }
}

impl Declaration {
    fn longhand(&self, target: &str, variables: &mut Variables<'_>) -> Option<String> {
        let mut parse = || {
            let value = variables.resolve(&self.value)?;
            computed_longhand(&self.property, target, &value)
        };
        // Inheritance, flow and relative lengths still resolve at the element.
        // Cache only the parser result for this exact shorthand expansion.
        if !self.has_variables
            && let Some(entry) = self.targets.iter().find(|t| t.name == target)
        {
            return entry.literal.get_or_init(parse).clone();
        }
        parse()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Priority<'a> {
    important: bool,
    layer: &'a [u32],
    specificity: u32,
    order: usize,
}
impl Ord for Priority<'_> {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        let importance = self.important.cmp(&other.important);
        if importance.is_ne() {
            return importance;
        }
        // Unlayered declarations beat named layers for normal declarations; layer
        // order is reversed for !important, including nested layer declarations.
        for i in 0..self.layer.len().max(other.layer.len()) {
            let a = self.layer.get(i).copied().unwrap_or(u32::MAX);
            let b = other.layer.get(i).copied().unwrap_or(u32::MAX);
            let cmp = if self.important { b.cmp(&a) } else { a.cmp(&b) };
            if cmp.is_ne() {
                return cmp;
            }
        }
        self.specificity
            .cmp(&other.specificity)
            .then(self.order.cmp(&other.order))
    }
}
impl PartialOrd for Priority<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ComputedStyle {
    /// Resolved values are inherited as values, never re-evaluated in descendants.
    pub variables: std::sync::Arc<IndexMap<String, String>>,
    pub patch: StylePatch,
    /// Named effects from the same cascade as this node. Empty for non-animated nodes.
    pub animations: Vec<keyframes::Effect>,
    /// Computed longhands retained for evidence and inheritance.
    pub properties: IndexMap<String, String>,
    pub container: ContainerDescriptor,
    pub font_px: f32,
    pub root_font_px: f32,
    // Font size is baked into the cascade; box lengths resolve at layout/paint.
    requires_same_viewport: bool,
    /// Measured layout content box for acceptance and descendant queries.
    pub content_size: Option<ContainerSize>,
    authored: IndexMap<String, String>,
    /// Only local authored winners may update the native palette. Inherited
    /// defaults include aliases and must not overwrite an authored canonical token.
    authored_variables: BTreeSet<String>,
    /// Computed custom values whose source includes an authored declaration.
    /// Unlike authored_variables, this includes inherited aliases and is only
    /// used to repaint component declarations that consume those values.
    affected_variables: BTreeSet<String>,
}

/// A cache belongs to one immutable semantic prefix, stylesheet and viewport.
pub type ComputedStyleCache = BTreeMap<usize, std::sync::Arc<ComputedStyle>>;

#[derive(Clone, Copy)]
struct ActiveBaselines(u16);

impl ActiveBaselines {
    fn components(nodes: &[Element]) -> Self {
        let mut active = Self(0);
        for node in nodes {
            for (key, value) in &node.attributes {
                let component = match key.as_str() {
                    "data-settings-layout" if value == "categories" => Baseline::Settings,
                    "data-v-te-side-menu" | "data-v-te-player-bar" | "data-v-te-title-bar" => Baseline::Shell,
                    "data-v-te-local-dashboard" => Baseline::Home,
                    "data-v-te-archive-home" | "data-v-te-archive-artwork" => Baseline::Archive,
                    "data-v-te-playing-music" => Baseline::Playing,
                    "data-v-te-streaming-home"
                    | "data-v-te-streaming-loading-stage"
                    | "data-v-te-streaming-page"
                    | "data-v-te-streaming-search"
                    | "data-v-te-provider-music-home"
                    | "data-v-te-streaming-detail-stage"
                    | "data-v-te-streaming-track-toolbar" => Baseline::Streaming,
                    // Library components can also appear outside library pages.
                    "data-v-te-song-list"
                    | "data-v-te-album-artwork"
                    | "data-v-te-album-card"
                    | "data-v-te-album-header"
                    | "data-v-te-entity-metadata"
                    | "data-v-te-artist-detail"
                    | "data-v-te-artist-identity"
                    | "data-v-te-artist-manager"
                    | "data-v-te-artist-image-credit"
                    | "data-v-te-metadata-attribution"
                    | "data-v-te-identity-review"
                    | "data-v-te-identity-references"
                    | "data-v-te-identity-history"
                    | "data-v-te-introduction-editor"
                    | "data-v-te-personal-metadata"
                    | "data-v-te-personal-preferences"
                    | "data-v-te-identity-preference-impact"
                    | "data-v-te-identity-rating-impact"
                    | "data-v-te-application-playlists"
                    | "data-v-te-playlist-library"
                    | "data-v-te-playlist-lifecycle"
                    | "data-v-te-exploration-search"
                    | "data-v-te-music-exploration"
                    | "data-v-te-genre-browse"
                    | "data-v-te-genre-workspace" => Baseline::Library,
                    _ => continue,
                };
                active.insert(component);
            }
        }
        active
    }

    fn insert(&mut self, baseline: Baseline) {
        self.0 |= 1 << baseline as u8;
    }

    fn has(self, baseline: Baseline) -> bool {
        self.0 & (1 << baseline as u8) != 0
    }
}

// Retained for component-specific native consumers. Generic paint still reports
// these as unsupported until the owning component applies their layout/paint.
fn playing_property(name: &str) -> bool {
    if keyframes::longhand(name) {
        return true;
    }
    matches!(
        name,
        "top"
            | "right"
            | "bottom"
            | "left"
            | "box-shadow"
            | "outline-color"
            | "outline-width"
            | "outline-style"
            | "outline-offset"
            | "text-decoration-line"
            | "transform"
            | "max-width"
            | "min-width"
            | "max-height"
            | "min-height"
            | "font-family"
            | "font-style"
            | "text-align"
            | "content"
            | "display"
            | "position"
            | "transition-property"
            | "transition-duration"
            | "transition-delay"
            | "transition-timing-function"
            | "grid-template-columns"
            | "grid-template-rows"
            | "grid-auto-rows"
            | "grid-auto-flow"
            | "aspect-ratio"
            | "flex-direction"
            | "flex-wrap"
            | "align-items"
            | "justify-content"
            | "align-self"
            | "flex-grow"
            | "flex-shrink"
            | "flex-basis"
            | "overflow"
            | "overflow-x"
            | "overflow-y"
            | "object-fit"
            | "white-space"
            | "-webkit-line-clamp"
            | "line-clamp"
    )
}

impl NativeStylesheet {
    pub fn has_stacking_rules(&self) -> bool {
        self.capabilities.stacking
    }
    pub fn has_display_rules(&self) -> bool {
        self.capabilities.display
    }
    pub fn requires_complete_tree(&self) -> bool {
        self.capabilities.complete_tree
    }
    pub fn has_authored_media_rules(&self) -> bool {
        self.capabilities.authored_media
    }
    pub fn has_container_rules(&self) -> bool {
        self.capabilities.container
    }

    /// Only for replay of the same semantic path, sheet and document variables.
    /// Check every ancestor, including fonts supplied through custom properties.
    pub fn can_replay_at_size(
        &self,
        cache: &ComputedStyleCache,
        before: MediaEnvironment,
        after: MediaEnvironment,
    ) -> bool {
        cache.values().all(|s| !s.requires_same_viewport)
            && self.replay_conditions.iter().all(|condition| match condition {
                Condition::Media(query) => query.matches(Some(before)) == query.matches(Some(after)),
                Condition::Container(_) => false,
            })
    }
    pub fn inline_image(&self, handle: &str) -> Option<&str> {
        let index = handle.strip_prefix("te-inline:")?.parse::<usize>().ok()?;
        self.inline_images.0.get(index).map(String::as_str)
    }

    pub fn parse_cached(css: &str) -> Result<std::sync::Arc<Self>, String> {
        static LAST: std::sync::Mutex<Option<(String, std::sync::Arc<NativeStylesheet>)>> =
            std::sync::Mutex::new(None);
        if let Ok(last) = LAST.lock() {
            if let Some((previous, sheet)) = last.as_ref().filter(|(previous, _)| previous == css) {
                let _ = previous;
                return Ok(sheet.clone());
            }
        }
        let sheet = std::sync::Arc::new(Self::parse(css)?);
        if let Ok(mut last) = LAST.lock() {
            *last = Some((css.into(), sheet.clone()));
        }
        Ok(sheet)
    }
    /// Resolve root tokens from the complete compiled stylesheet. All helper
    /// properties participate in substitution, even when they are not theme tokens.
    pub fn root_style(
        &self,
        tone: crate::ThemeTone,
        defaults: &IndexMap<String, String>,
        attributes: &IndexMap<String, String>,
    ) -> ComputedStyle {
        self.root_style_with_environment(tone, defaults, attributes, None)
    }
    pub fn root_style_with_environment(
        &self,
        tone: crate::ThemeTone,
        defaults: &IndexMap<String, String>,
        attributes: &IndexMap<String, String>,
        environment: Option<MediaEnvironment>,
    ) -> ComputedStyle {
        let mut tree = ElementTree::default();
        let mut root = Element::new("html", &[]).attribute(
            "data-theme",
            if tone == crate::ThemeTone::Dark {
                "dark"
            } else {
                "pureWhite"
            },
        );
        root.attributes
            .extend(attributes.iter().map(|(k, v)| (k.clone(), v.clone())));
        let root = tree.push(root, None);
        self.compute_with_environment(&tree, root, defaults, environment)
    }
    /// Pass `compile_workshop_theme(project).css`, including generated controls.
    pub fn parse(css: &str) -> Result<Self, String> {
        super::css::on_parser_worker(|| Self::parse_on_worker(css, false)).map_err(|e| e.to_string())?
    }

    /// A standalone native caption has no page components or Workshop rules.
    pub fn shell_baseline() -> Result<Self, String> {
        super::css::on_parser_worker(|| Self::parse_on_worker("", true)).map_err(|e| e.to_string())?
    }

    fn parse_on_worker(css: &str, shell_only: bool) -> Result<Self, String> {
        if let Some((_, message)) = super::css::container_syntax::entry_errors(css).first() {
            return Err((*message).into());
        }
        let lowered;
        let options = || ParserOptions {
            flags: ParserFlags::NESTING,
            error_recovery: true,
            ..Default::default()
        };
        let sheet = StyleSheet::parse(css, options()).map_err(|e| e.to_string())?;
        lowered = nesting::lower(&sheet)?;
        let mut sheet = match lowered.as_deref() {
            Some(flat) => StyleSheet::parse(flat, options()).map_err(|e| e.to_string())?,
            None => sheet,
        };
        let mut out = Self::default();
        if css.len() >= 32 * 1024 {
            let _ = sheet.visit(&mut out.inline_images);
        }
        let mut layers = LayerOrder::default();
        let mut order = 0;
        for (baseline, source) in [
            (Baseline::Global, include_str!("native_style/global_base.css")),
            (Baseline::Settings, include_str!("native_style/settings_base.css")),
            (Baseline::Shell, include_str!("native_style/shell_base.css")),
            (Baseline::Library, include_str!("native_style/library_base.css")),
            (Baseline::Home, include_str!("native_style/home_base.css")),
            (Baseline::Archive, include_str!("native_style/archive_base.css")),
            (Baseline::Streaming, include_str!("native_style/streaming_base.css")),
            (Baseline::Playing, include_str!("native_style/playing_base.css")),
        ] {
            if shell_only && !matches!(baseline, Baseline::Global | Baseline::Shell) {
                continue;
            }
            let base = StyleSheet::parse(
                source,
                ParserOptions { error_recovery: true, ..Default::default() },
            ).map_err(|e| e.to_string())?;
            out.collect(&base.rules.0, &[], &mut layers, &mut order, baseline, &[]);
        }
        out.unsupported.clear();
        out.collect(
            &sheet.rules.0,
            &[],
            &mut layers,
            &mut order,
            Baseline::None,
            &[],
        );
        out.prefix_sensitive = out
            .rules
            .iter()
            .flat_map(|rule| rule.selectors.iter())
            .filter(|selector| selector.depends_on_later_nodes())
            .cloned()
            .collect();
        out.rule_index = RuleIndex::build(&out.rules);
        out.capabilities = SheetCapabilities::inspect(&out.rules);
        Ok(out)
    }

    /// Appending a semantic descendant normally preserves computed ancestors.
    /// Component baselines, :has and :focus-within can change that premise.
    pub fn preserves_computed_prefix(&self, before: &ElementTree, after: &ElementTree) -> bool {
        if !after.nodes.starts_with(&before.nodes) {
            return false;
        }
        let appended = ActiveBaselines::components(&after.nodes[before.nodes.len()..]);
        (appended.0 == 0 || appended.0 & !ActiveBaselines::components(&before.nodes).0 == 0)
            && (0..before.nodes.len()).all(|node| {
                self.prefix_sensitive
                    .iter()
                    .all(|selector| selector.matches(before, node) == selector.matches(after, node))
            })
    }

    fn collect(
        &mut self,
        rules: &[CssRule<'_>],
        path: &[String],
        layers: &mut LayerOrder,
        order: &mut usize,
        baseline: Baseline,
        conditions: &[Condition],
    ) {
        // Include conditional keyframes as well as style rules. One check per
        // distinct query instead of visiting every selector on each resize.
        for condition in conditions {
            if !self.replay_conditions.contains(condition) {
                self.replay_conditions.push(condition.clone());
            }
        }
        for rule in rules {
            match rule {
                CssRule::LayerStatement(statement) => {
                    for name in &statement.names {
                        let mut key = path.to_vec();
                        key.extend(name.0.iter().map(|v| v.to_string()));
                        layers.register(&key);
                    }
                }
                CssRule::LayerBlock(layer) => {
                    let mut key = path.to_vec();
                    match &layer.name {
                        Some(name) => key.extend(name.0.iter().map(|v| v.to_string())),
                        None => key.push(format!("@anonymous-{}", layers.anonymous)),
                    }
                    layers.anonymous += 1;
                    layers.register(&key);
                    self.collect(&layer.rules.0, &key, layers, order, baseline, conditions);
                }
                CssRule::Supports(rule) => {
                    if supports::matches(&rule.condition) {
                        self.collect(&rule.rules.0, path, layers, order, baseline, conditions);
                    }
                }
                CssRule::Media(media) => {
                    let mut nested = conditions.to_vec();
                    nested.push(Condition::Media(media::Condition::from_list(
                        &media.query,
                        &mut self.unsupported,
                    )));
                    self.collect(&media.rules.0, path, layers, order, baseline, &nested);
                }
                CssRule::Container(container) => {
                    let mut nested = conditions.to_vec();
                    nested.push(Condition::Container(container::Condition::from_rule(
                        container,
                        &mut self.unsupported,
                    )));
                    self.collect(&container.rules.0, path, layers, order, baseline, &nested);
                }
                CssRule::Style(style) => {
                    let selectors = style
                        .selectors
                        .0
                        .iter()
                        .filter_map(|selector| {
                            Selector::from_css(selector)
                                .map_err(|why| {
                                    self.unsupported.insert(why);
                                })
                                .ok()
                        })
                        .collect::<Vec<_>>();
                    if selectors.is_empty() {
                        continue;
                    }
                    let mut declarations = Vec::new();
                    for (important, list) in [
                        (false, &style.declarations.declarations),
                        (true, &style.declarations.important_declarations),
                    ] {
                        for property in list {
                            *order += 1;
                            let id = property.property_id();
                            let name = id.name().to_owned();
                            let custom = matches!(property, Property::Custom(c) if matches!(&c.name, CustomPropertyName::Custom(_)));
                            let targets = if custom {
                                vec![name.clone()]
                            } else if let Some(ids) = id.longhands() {
                                ids.into_iter()
                                    .filter(|id| {
                                        properties::supported(id.name())
                                            || playing_property(id.name())
                                    })
                                    .map(|id| id.name().to_owned())
                                    .collect()
                            } else if properties::supported(&name) || playing_property(&name) {
                                vec![name.clone()]
                            } else {
                                Vec::new()
                            };
                            if targets.is_empty() {
                                self.unsupported.insert(format!("property:{name}"));
                                continue;
                            }
                            let value = Expression::from_property(property);
                            let has_variables = value.has_variables();
                            // Invalid specified values are ignored by CSS. Values
                            // containing var() instead participate in cascade and
                            // may only become invalid after substitution.
                            if (matches!(property, Property::Unparsed(_))
                                || line_clamp_property(&name)
                                || matches!(name.as_str(), "font-kerning" | "font-variant-numeric" | "font-feature-settings" | "caret-color"))
                                && !has_variables
                                && !matches!(
                                    property
                                        .value_to_css_string(PrinterOptions::default())
                                        .unwrap_or_default()
                                        .as_str(),
                                    "inherit" | "initial" | "unset"
                                )
                                && computed_longhand(
                                    &name,
                                    &name,
                                    &property
                                        .value_to_css_string(PrinterOptions::default())
                                        .unwrap_or_default(),
                                )
                                .is_none()
                            {
                                continue;
                            }
                            declarations.push(Declaration {
                                property: name,
                                targets: targets.into_iter().map(|name| DeclarationTarget {
                                    name,
                                    literal: Default::default(),
                                }).collect(),
                                value,
                                has_variables,
                                important,
                                order: *order,
                                baseline,
                            });
                        }
                    }
                    self.rules.push(Rule {
                        selectors,
                        declarations,
                        layer: layers.register(path),
                        baseline,
                        conditions: conditions.to_vec(),
                    });
                    if !style.rules.0.is_empty() {
                        self.unsupported.insert("nested-style-rule".into());
                    }
                }
                // @font-face and layer decorations are consumed by their existing
                // native font/decoration owners. Do not paint them a second time.
                CssRule::Keyframes(rule) => {
                    let (name, def) =
                        keyframes::Definition::read(rule, layers.register(path), conditions);
                    self.keyframes.entry(name).or_default().push(def);
                }
                CssRule::FontFace(_) => {}
                _ => {
                    self.unsupported
                        .insert("conditional-or-unknown-at-rule".into());
                }
            }
        }
    }

    /// Computes one semantic path including its actual ancestors. Seed variables
    /// are the resolved built-in/profile defaults before the authored stylesheet.
    pub fn compute(
        &self,
        tree: &ElementTree,
        element: usize,
        defaults: &IndexMap<String, String>,
    ) -> ComputedStyle {
        self.compute_with_environment(tree, element, defaults, None)
    }

    /// A shared stylesheet has no window state. Each computation supplies its
    /// document viewport so previews and concurrently open windows stay isolated.
    pub fn compute_with_environment(
        &self,
        tree: &ElementTree,
        element: usize,
        defaults: &IndexMap<String, String>,
        environment: Option<MediaEnvironment>,
    ) -> ComputedStyle {
        // The temporary cache drops before we take ownership of the leaf.
        let style = self.compute_shared_with_cache(
            tree,
            element,
            defaults,
            environment,
            &mut ComputedStyleCache::new(),
        );
        std::sync::Arc::unwrap_or_clone(style)
    }

    pub fn compute_with_cache(
        &self,
        tree: &ElementTree,
        element: usize,
        defaults: &IndexMap<String, String>,
        environment: Option<MediaEnvironment>,
        cache: &mut ComputedStyleCache,
    ) -> ComputedStyle {
        self.compute_shared_with_cache(tree, element, defaults, environment, cache)
            .as_ref()
            .clone()
    }

    /// Share the cached result, including on the first lookup. As with
    /// `compute_with_cache`, reuse entries only for an unchanged cascade.
    pub fn compute_shared_with_cache(
        &self,
        tree: &ElementTree,
        element: usize,
        defaults: &IndexMap<String, String>,
        environment: Option<MediaEnvironment>,
        cache: &mut ComputedStyleCache,
    ) -> std::sync::Arc<ComputedStyle> {
        if let Some(style) = cache.get(&element) {
            return style.clone();
        }
        let mut baselines = ActiveBaselines::components(&tree.nodes);
        // The active native theme supplies this token for a production document.
        if defaults.contains_key("--te-font-size-body") {
            baselines.insert(Baseline::Global);
        }
        self.compute_element(tree, element, defaults, environment, cache, baselines)
    }

    fn compute_element(
        &self,
        tree: &ElementTree,
        element: usize,
        defaults: &IndexMap<String, String>,
        environment: Option<MediaEnvironment>,
        cache: &mut ComputedStyleCache,
        baselines: ActiveBaselines,
    ) -> std::sync::Arc<ComputedStyle> {
        if let Some(style) = cache.get(&element) {
            return style.clone();
        }
        let parent = tree.nodes[element]
            .parent
            .map(|p| self.compute_element(tree, p, defaults, environment, cache, baselines));
        let inherited = parent.as_ref().map(|s| s.variables.as_ref()).unwrap_or(defaults);
        // Borrow the stylesheet's names and layers for this cascade. Only
        // flow-relative properties need a distinct physical name.
        type Winners<'a> = IndexMap<Cow<'a, str>, (Priority<'a>, &'a Declaration, &'a str)>;
        let mut winners = Winners::new();
        for rule_id in self.rule_index.candidates(&tree.nodes[element]) {
            let rule = &self.rules[rule_id];
            if rule.baseline != Baseline::None && !baselines.has(rule.baseline) {
                continue;
            }
            if !rule.conditions.iter().all(|c| match c {
                Condition::Media(c) => c.matches(environment),
                Condition::Container(c) => c.matches(tree, element, cache, environment),
            }) {
                continue;
            }
            let Some(specificity) = rule
                .selectors
                .iter()
                .filter(|s| s.matches(tree, element))
                .map(|s| s.specificity)
                .max()
            else {
                continue;
            };
            for declaration in &rule.declarations {
                if declaration.baseline != Baseline::None
                    && tree.nodes[element].parent.is_none()
                    && defaults.contains_key(&declaration.property)
                {
                    continue;
                }
                let priority = Priority {
                    important: declaration.important,
                    layer: &rule.layer,
                    specificity,
                    order: declaration.order,
                };
                for target in &declaration.targets {
                    let target = target.name.as_str();
                    if winners
                        .get(target)
                        .is_none_or(|(prev, _, _)| prev <= &priority)
                    {
                        winners.insert(Cow::Borrowed(target), (priority, declaration, target));
                    }
                }
            }
        }
        let mut custom: IndexMap<String, Expression> = winners
            .iter()
            .filter(|(name, _)| name.starts_with("--"))
            .map(|(_, (_, d, name))| (name.to_string(), d.value.clone()))
            .collect();
        // Component settings use inline custom properties in the original DOM.
        // Resolve them at this element before any var() consumer or inherited
        // alias; normal author rules lose, while author !important still wins.
        let mut inline_custom = BTreeSet::new();
        for (name, value) in tree.nodes[element]
            .inline
            .iter()
            .filter(|(name, _)| name.starts_with("--"))
        {
            if winners
                .get(name.as_str())
                .is_some_and(|(priority, _, _)| priority.important)
            {
                continue;
            }
            if let Ok(property) = Property::parse_string(
                PropertyId::from(name.as_str()),
                value,
                ParserOptions::default(),
            ) {
                custom.insert(name.clone(), Expression::from_property(&property));
                inline_custom.insert(name.clone());
            }
        }
        let inherited_affected = parent.as_ref().map(|style| &style.affected_variables);
        let mut affected_variables = inherited_affected.cloned().unwrap_or_default();
        // A local declaration replaces the inherited computed value. Aliases
        // inherited from a parent remain frozen at that parent's computation.
        for (name, expression) in &custom {
            affected_variables.remove(name);
            let authored = !inline_custom.contains(name)
                && winners
                    .get(name.as_str())
                    .is_some_and(|(_, declaration, _)| declaration.baseline == Baseline::None);
            if authored
                || (expression.inherits_value()
                    && inherited_affected.is_some_and(|set| set.contains(name)))
            {
                affected_variables.insert(name.clone());
            }
        }
        loop {
            let before = affected_variables.len();
            for (name, expression) in &custom {
                if expression.references_any(&affected_variables) {
                    affected_variables.insert(name.clone());
                }
            }
            if before == affected_variables.len() {
                break;
            }
        }
        // Root tokens already flow through ActiveThemeState into the native
        // baseline. Component-local values need a patch when the original
        // component CSS consumes them; don't repaint every unchanged root token.
        if tree.nodes[element].parent.is_none() {
            affected_variables.retain(|name| !defaults.contains_key(name));
        }
        // Nodes without local custom properties inherit the entire resolved table.
        let inherits_all = custom.is_empty();
        let mut variables = Variables::new(inherited, custom);
        let computed_variables = match &parent {
            Some(parent) if inherits_all => parent.variables.clone(),
            _ => std::sync::Arc::new(variables.all()),
        };
        let mut properties = tree.nodes[element].baseline.clone();
        // Flow-relative and physical declarations share one cascade. Compute
        // the element's flow first, including variables, inline and inheritance.
        for name in ["writing-mode", "direction", "text-orientation"] {
            let inherited_value = || {
                parent
                    .as_ref()
                    .and_then(|p| p.properties.get(name))
                    .cloned()
                    .unwrap_or_else(|| properties::initial(name).into())
            };
            let mut value = winners
                .get(name)
                .and_then(|(_, declaration, _)| declaration.longhand(name, &mut variables));
            if winners
                .get(name)
                .is_none_or(|(priority, _, _)| !priority.important)
            {
                if let Some(inline) = tree.nodes[element].inline.get(name) {
                    if let Some(inline) = computed_longhand(name, name, inline) {
                        value = Some(inline);
                    }
                }
            }
            let value = match value.as_deref() {
                Some("initial") => properties::initial(name).into(),
                Some("inherit" | "unset") => inherited_value(),
                Some(_) => value.unwrap(),
                None => properties
                    .get(name)
                    .cloned()
                    .unwrap_or_else(inherited_value),
            };
            properties.insert(name.into(), value);
        }
        let flow = logical::Flow::from_properties(&properties);
        let inherited_property = |name: &str| {
            parent
                .as_ref()
                .and_then(|p| {
                    p.properties.get(name).or_else(|| {
                        logical::Flow::from_properties(&p.properties)
                            .physical(name)
                            .and_then(|physical| p.properties.get(&physical))
                    })
                })
                .cloned()
        };
        let mut mapped = Winners::new();
        let physical_winners = if winners.keys().any(|name| logical::supported(name)) {
            for (name, &winner) in &winners {
                if name.starts_with("--") {
                    continue;
                }
                let physical = flow.physical(name).map(Cow::Owned).unwrap_or_else(|| name.clone());
                if mapped.get(&physical).is_none_or(|previous| previous.0 <= winner.0) {
                    mapped.insert(physical, winner);
                }
            }
            &mapped
        } else {
            &winners
        };
        let mut authored = IndexMap::new();
        for (name, (_, declaration, source_name)) in physical_winners {
            let name = name.as_ref();
            if name.starts_with("--") {
                continue;
            }
            let value = declaration.longhand(source_name, &mut variables);
            let value = match value.as_deref() {
                Some("inherit") => inherited_property(source_name)
                    .or_else(|| Some(properties::initial(name).into())),
                Some("initial") => Some(properties::initial(name).into()),
                Some("unset") | None => {
                    if properties::inherited(name) {
                        parent
                            .as_ref()
                            .and_then(|p| p.properties.get(name))
                            .cloned()
                            .or_else(|| Some(properties::initial(name).into()))
                    } else {
                        Some(properties::initial(name).into())
                    }
                }
                _ => value,
            };
            if let Some(value) = value {
                let value = if name.starts_with("border-") && name.ends_with("-width") {
                    match value.as_str() {
                        "thin" => "1px".into(),
                        "medium" => "3px".into(),
                        "thick" => "5px".into(),
                        _ => value,
                    }
                } else {
                    value
                };
                if declaration.baseline == Baseline::None
                    || (matches!(
                        declaration.baseline,
                        Baseline::Library
                            | Baseline::Home
                            | Baseline::Archive
                            | Baseline::Streaming
                            | Baseline::Playing
                    ) && declaration.value.references_any(&affected_variables))
                {
                    authored.insert(name.to_owned(), value.clone());
                }
                properties.insert(name.to_owned(), value);
            }
        }
        // Text inheritance is distinct from inheritance of custom properties.
        let mut inline_targets = Vec::new();
        for (name, value) in tree.nodes[element]
            .inline
            .iter()
            .filter(|(name, _)| !name.starts_with("--"))
        {
            let id = PropertyId::from(name.as_str());
            let targets = id
                .longhands()
                .map(|ids| {
                    ids.into_iter()
                        .map(|id| id.name().to_owned())
                        .collect::<Vec<_>>()
                })
                .unwrap_or_else(|| vec![name.clone()]);
            for target in targets {
                let physical = flow.physical(&target).unwrap_or_else(|| target.clone());
                inline_targets.push(target.clone());
                if physical_winners
                    .get(physical.as_str())
                    .is_none_or(|(priority, _, _)| !priority.important)
                {
                    if let Some(computed) = computed_longhand(name, &target, value) {
                        let computed = match computed.as_str() {
                            "inherit" => inherited_property(&target)
                                .unwrap_or_else(|| properties::initial(&physical).into()),
                            "initial" => properties::initial(&physical).into(),
                            "unset" if properties::inherited(&physical) => {
                                inherited_property(&target)
                                    .unwrap_or_else(|| properties::initial(&physical).into())
                            }
                            "unset" => properties::initial(&physical).into(),
                            _ => computed,
                        };
                        properties.insert(physical.clone(), computed);
                        authored.shift_remove(&physical);
                    }
                }
            }
        }
        if let Some(parent) = &parent {
            for (name, value) in &parent.properties {
                if properties::inherited(name) && !properties.contains_key(name) {
                    properties.insert(name.clone(), value.clone());
                    if let Some(value) = parent.authored.get(name) {
                        authored.insert(name.clone(), value.clone());
                    }
                }
            }
            // Baseline declarations on a child can reset inherited native
            // state. Carry that winning value through unwrapped descendants.
            for name in ["pointer-events","visibility","font-family","font-style","font-kerning","font-variant-numeric","font-feature-settings","text-align"] {
                if parent.authored.contains_key(name) && let Some(value) = properties.get(name) {
                    authored.insert(name.into(), value.clone());
                }
            }
            // Text overflow applies to this box, not descendant block boxes.
            if parent.authored.contains_key("text-overflow") && !authored.contains_key("text-overflow") {
                authored.insert("text-overflow".into(),properties.get("text-overflow").cloned().unwrap_or_else(||"clip".into()));
            }
        }
        // Retain the logical aliases for audit and explicit logical inheritance;
        // paint consumes their physical counterparts exactly once.
        for name in winners
            .keys()
            .map(|name| name.as_ref())
            .chain(inline_targets.iter().map(String::as_str))
            .filter(|name| logical::supported(name))
        {
            if let Some(value) = flow
                .physical(name)
                .and_then(|physical| properties.get(&physical))
                .cloned()
            {
                properties.insert(name.to_owned(), value);
            }
        }
        let parent_font = parent.as_ref().map(|p| p.font_px).unwrap_or(16.);
        let inherited_root_font = parent.as_ref().map(|p| p.root_font_px).unwrap_or(16.);
        // Compute relative font sizes where they are declared; descendants inherit
        // the computed pixel value rather than multiplying an inherited em again.
        let requires_same_viewport = properties.get("font-size").is_some_and(|size| {
            size.strip_suffix("px").and_then(|n| n.parse::<f32>().ok()).is_none()
        });
        let font_px = properties
            .get("font-size")
            .and_then(|v| {
                container::font_pixels(
                    v,
                    parent_font,
                    inherited_root_font,
                    environment,
                    Some(container::font_units(tree, element, cache, environment)),
                )
            })
            .unwrap_or(parent_font);
        if properties.contains_key("font-size") {
            properties.insert("font-size".into(), format!("{font_px}px"));
        }
        if authored.contains_key("font-size") {
            authored.insert("font-size".into(), format!("{font_px}px"));
            if let Some(height) = properties.get("line-height") {
                authored
                    .entry("line-height".into())
                    .or_insert_with(|| height.clone());
            }
        }
        let root_font_px = if parent.is_none() {
            font_px
        } else {
            inherited_root_font
        };
        let container = ContainerDescriptor::from_properties(&properties);
        let mut patch = StylePatch::from_properties(&authored);
        patch.resolve_text_flow(&properties);
        if patch.font_features.is_some() {
            patch.font_features = typography::features(&properties);
        }
        if patch.background_image.is_some() {
            // An authored image participates in the same background as winning
            // baseline longhands. A new URL must retain the component's cover,
            // alignment and repeat unless the author also overrides those values.
            // Baseline-only elements still keep their established native painter.
            let mut diagnostics = Vec::new();
            patch.background_layers = background::layers(&properties, &mut diagnostics);
            for diagnostic in diagnostics {
                if !patch.unsupported_values.contains(&diagnostic) {
                    patch.unsupported_values.push(diagnostic);
                }
            }
        }
        let animations =
            keyframes::resolve(&self.keyframes, &properties, &mut variables, |conditions| {
                conditions.iter().all(|c| match c {
                    Condition::Media(c) => c.matches(environment),
                    Condition::Container(c) => c.matches(tree, element, cache, environment),
                })
            });
        let result = ComputedStyle {
            requires_same_viewport,
            animations,
            variables: computed_variables,
            patch,
            properties,
            container,
            font_px,
            root_font_px,
            content_size: tree.nodes[element].content_size,
            authored,
            authored_variables: winners
                .iter()
                .filter(|(name, (_, declaration, _))| {
                    name.starts_with("--")
                        && declaration.baseline == Baseline::None
                        && !inline_custom.contains(name.as_ref())
                })
                .map(|(name, _)| name.to_string())
                .collect(),
            affected_variables,
        };
        let result = std::sync::Arc::new(result);
        cache.insert(element, result.clone());
        result
    }
}

impl ComputedStyle {
    /// A generated native paint box has no pre-existing component painter, so
    /// it applies every winning declaration rather than authored overrides only.
    pub fn generated_paint_patch(&self) -> StylePatch {
        let mut patch = StylePatch::from_properties(&self.properties);
        patch.resolve_text_flow(&self.properties);
        // Composite/native controls use this for baseline paint. Their layout is
        // already translated by their owner; only authored layout may replace it.
        patch.layout = self.patch.layout.clone();
        patch
    }
    /// Descendants inherit a transitioning parent's presented color. Their own
    /// declarations still participate in the normal cascade and can override it.
    pub fn with_presentation_color(mut self, color: Color) -> Self {
        self.set_presentation_color(color);
        self
    }

    pub fn set_presentation_color(&mut self, color: Color) {
        if let Color::Rgba([r, g, b, a]) = color {
            let value = format!("#{r:02x}{g:02x}{b:02x}{a:02x}");
            self.properties.insert("color".into(), value.clone());
            self.authored.insert("color".into(), value);
            self.patch.color = Some(color);
        }
    }
    /// Authored winning value, including component declarations affected by an
    /// authored local variable. Specialized consumers keep baseline paint intact.
    pub fn authored_property(&self, name: &str) -> Option<&str> {
        self.authored.get(name).map(String::as_str)
    }

    /// Resolve a boxed component's CSS length against a measured horizontal
    /// inline-size container. A block-axis container unit uses the viewport
    /// because an inline-only container cannot answer block queries.
    pub fn inline_container_length(
        &self,
        name: &str,
        width: f32,
        viewport: MediaEnvironment,
    ) -> Option<f32> {
        let value = self.properties.get(name)?;
        if value.ends_with('%') {
            return None;
        }
        container::font_pixels(
            value,
            self.font_px,
            self.root_font_px,
            Some(viewport),
            Some(media::ContainerUnits {
                width,
                inline: width,
                height: viewport.height,
                block: viewport.height,
            }),
        )
    }
    /// A native component can describe its original image independently from
    /// its color. Color-only overrides keep that image; `background` and
    /// `background-image:none` explicitly replace it through the normal patch.
    pub fn with_background_image(mut self, baseline: BackgroundLayer) -> Self {
        self.set_background_image(baseline);
        self
    }

    pub fn set_background_image(&mut self, baseline: BackgroundLayer) {
        if self.patch.background_image.is_none() {
            let mut layers = vec![baseline];
            background::apply_geometry(
                &mut layers,
                &self.properties,
                &mut self.patch.unsupported_values,
            );
            self.patch.background_layers = Some(layers);
        }
    }

    pub fn theme_tokens(&self) -> IndexMap<String, String> {
        self.variables
            .iter()
            .filter(|(name, _)| self.authored_variables.contains(*name))
            .filter_map(|(name, value)| {
                let id = crate::tokens::find_theme_token_by_css_var(name)
                    .map(|definition| definition.id)
                    .or_else(|| match name.as_str() {
                        "--te-accent" => Some("color.primary.500"),
                        "--te-accent-soft" => Some("surface.active"),
                        "--te-player-bar-progress-track" => Some("playback.progress.track"),
                        "--te-player-bar-progress-fill" => Some("playback.progress.fill"),
                        "--te-player-bar-play-surface" => Some("playback.control.surface"),
                        "--te-player-bar-play-hover-surface" => {
                            Some("playback.control.hoverSurface")
                        }
                        "--te-player-bar-play-text" => Some("playback.control.text"),
                        "--te-player-bar-play-hover-text" => Some("playback.control.hoverText"),
                        _ => None,
                    })?;
                // A custom-property serializer preserves these comments. Replace
                // boundaries with whitespace so `var(--n)px` remains `10 px`, while
                // a nested color reference can pass native token validation.
                let normalized = value::without_substitution_boundaries(value);
                crate::tokens::normalize_theme_token_value(id, &normalized)
                    .map(|value| (id.into(), value))
            })
            .collect()
    }
}

fn line_clamp_property(name: &str) -> bool {
    matches!(name, "-webkit-line-clamp" | "line-clamp")
}

fn computed_longhand(property: &str, target: &str, value: &str) -> Option<String> {
    let trimmed = value.trim();
    if matches!(trimmed, "inherit" | "initial" | "unset") {
        return Some(trimmed.into());
    }
    if property == "pointer-events" && target == property {
        let keyword = trimmed.to_ascii_lowercase();
        return matches!(keyword.as_str(), "auto" | "none" | "all" | "visible" | "visiblepainted" | "visiblefill" | "visiblestroke" | "painted" | "fill" | "stroke" | "bounding-box").then_some(keyword);
    }
    if property == "font-kerning" && target == property {
        let keyword = trimmed.to_ascii_lowercase();
        return matches!(keyword.as_str(), "auto" | "normal" | "none").then_some(keyword);
    }
    if property == target {
        let valid = match property {
            "isolation" => Some(matches!(trimmed,"auto"|"isolate")),
            "vertical-align" => Some(matches!(trimmed,"baseline"|"top"|"bottom"|"middle"|"text-top"|"text-bottom")),
            "font-variant-numeric" => Some(typography::numeric(trimmed).is_some()),
            "font-feature-settings" => Some(typography::settings(trimmed).is_some()),
            "caret-color" => Some(trimmed.eq_ignore_ascii_case("auto") || Color::parse(trimmed).is_some()),
            _ => None,
        };
        if let Some(valid) = valid { return valid.then(|| trimmed.into()); }
    }
    // Lightning CSS parses a shadow list but leaves its valid empty-list
    // keyword untyped. Keep `none` in cascade so it clears an earlier shadow.
    if property == "box-shadow" && target == property && trimmed.eq_ignore_ascii_case("none") {
        return Some("none".into());
    }
    // Lightning CSS currently keeps `content` as an unknown property. The
    // native generated-box consumer supports empty paint boxes only; preserve
    // their exact value and the two keywords that suppress generated content.
    if property == "content" && target == "content" {
        return matches!(trimmed, "\"\"" | "''" | "none" | "normal").then(|| trimmed.into());
    }
    // This Lightning CSS version leaves object-fit untyped as well. Keep only
    // the valid replacement-image modes for the component's actual image node.
    if property == "object-fit" && target == property {
        let keyword = trimmed.to_ascii_lowercase();
        return matches!(
            keyword.as_str(),
            "fill" | "contain" | "cover" | "none" | "scale-down"
        )
        .then_some(keyword);
    }
    // This parser version types flex-basis as length/percentage/auto only.
    // Preserve the intrinsic keyword so the layout mapper can report its real
    // unsupported value instead of silently discarding the declaration.
    if property == "flex-basis" && target == property && trimmed.eq_ignore_ascii_case("content") {
        return Some("content".into());
    }
    // This parser version also keeps these flow properties untyped. They still
    // govern the target of every logical length and must retain valid keywords.
    if property == "writing-mode" && target == property {
        let keyword = trimmed.to_ascii_lowercase();
        return matches!(
            keyword.as_str(),
            "horizontal-tb" | "vertical-rl" | "vertical-lr" | "sideways-rl" | "sideways-lr"
        )
        .then_some(keyword);
    }
    if property == "text-orientation" && target == property {
        let keyword = trimmed.to_ascii_lowercase();
        return matches!(keyword.as_str(), "mixed" | "upright" | "sideways").then_some(keyword);
    }
    // Lightning CSS leaves line-clamp untyped. Tracked native text consumes
    // the single positive line count used by the source component styles.
    if line_clamp_property(property) && target == property {
        let normalized = value::without_substitution_boundaries(trimmed);
        let trimmed = normalized.trim();
        return if trimmed.eq_ignore_ascii_case("none") {
            Some("none".into())
        } else {
            trimmed
                .parse::<u32>()
                .ok()
                .filter(|count| *count > 0)
                .map(|count| count.to_string())
        };
    }
    // Lightning CSS leaves outline-offset untyped. It is a length (including
    // negative offsets), not the initial zero used for an invalid declaration.
    if property == "outline-offset" && target == property {
        use lightningcss::traits::{Parse, ToCss};
        return lightningcss::values::length::Length::parse_string(trimmed)
            .ok()?
            .to_css_string(PrinterOptions::default())
            .ok();
    }
    let normalized;
    let parsed = Property::parse_string(
        PropertyId::from(property),
        trimmed,
        ParserOptions::default(),
    )
    .ok()?;
    if let Some(x) = gradient_interpolation::explicit(&parsed) {
        let v = computed_longhand(property, target, &x.clean)?;
        if target == property && target == "background" {
            return Some(trimmed.into());
        }
        return if target == "background-image" {
            x.restore(&v)
        } else {
            Some(v)
        };
    }
    normalized = background::angular_zeros(&parsed);
    let parsed = if let Some(css) = normalized.as_deref() {
        Property::parse_string(PropertyId::from(property), css, ParserOptions::default()).ok()?
    } else {
        parsed
    };
    if matches!(parsed, Property::Unparsed(_) | Property::Custom(_)) {
        return None;
    }
    let value = if property == target {
        parsed
    } else {
        parsed.longhand(&PropertyId::from(target))?
    };
    value.value_to_css_string(PrinterOptions::default()).ok()
}

#[derive(Default)]
struct LayerOrder {
    names: BTreeMap<Vec<String>, Vec<String>>,
    anonymous: usize,
}
impl LayerOrder {
    fn register(&mut self, path: &[String]) -> Vec<u32> {
        let mut key = Vec::new();
        let mut indices = Vec::new();
        for part in path {
            let names = self.names.entry(key.clone()).or_default();
            let index = names.iter().position(|n| n == part).unwrap_or_else(|| {
                names.push(part.clone());
                names.len() - 1
            });
            indices.push(index as u32);
            key.push(part.clone());
        }
        indices
    }
}

#[cfg(test)]
#[path = "native_style/archive_tests.rs"]
mod archive_tests;
#[cfg(test)]
#[path = "native_style/component_layout_tests.rs"]
mod component_layout_tests;
#[cfg(test)]
#[path = "native_style/container_tests.rs"]
mod container_tests;
#[cfg(test)]
#[path = "native_style/home_tests.rs"]
mod home_tests;
#[cfg(test)]
#[path = "native_style/inline_tests.rs"]
mod inline_tests;
#[cfg(test)]
#[path = "native_style/library_tests.rs"]
mod library_tests;
#[cfg(test)]
#[path = "native_style/logical_tests.rs"]
mod logical_tests;
#[cfg(test)]
#[path = "native_style/media_tests.rs"]
mod media_tests;
#[cfg(test)]
#[path = "native_style/playing_tests.rs"]
mod playing_tests;
#[cfg(test)]
#[path = "native_style/streaming_tests.rs"]
mod streaming_tests;
#[cfg(test)]
#[path = "native_style/tests.rs"]
mod tests;
