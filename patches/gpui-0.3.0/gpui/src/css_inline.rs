//! Inline formatting adapter over Taffy's public layout traits. Flex/grid/block
//! algorithms remain Taffy's; only a block's inline line boxes are placed here.
use gpui_util::collections::FxHashMap;
use taffy::{
    CacheTree, DetailedGridInfo,
    compute::*,
    geometry::{Line, Point, Rect},
    prelude::*,
    tree::*,
    util::{MaybeResolve, ResolveOrZero},
};
#[path = "css_inline_text_flow.rs"]
mod text_flow;

// Relative positioning moves the painted box after line breaking. It must not
// consume space or move following siblings. Match Taffy's block inset rules.
fn relative_offset(
    style: &Style,
    basis: Size<Option<f32>>,
    direction: taffy::Direction,
) -> Point<f32> {
    if style.position != taffy::Position::Relative {
        return Point::ZERO;
    }
    let inset = Rect {
        left: style.inset.left.maybe_resolve(basis.width, |_, _| 0.),
        right: style.inset.right.maybe_resolve(basis.width, |_, _| 0.),
        top: style.inset.top.maybe_resolve(basis.height, |_, _| 0.),
        bottom: style.inset.bottom.maybe_resolve(basis.height, |_, _| 0.),
    };
    Point {
        x: if direction.is_rtl() {
            inset.right.map(|x| -x).or(inset.left).unwrap_or(0.)
        } else {
            inset.left.or(inset.right.map(|x| -x)).unwrap_or(0.)
        },
        y: inset.top.or(inset.bottom.map(|y| -y)).unwrap_or(0.),
    }
}

fn inline_percentage_basis(style: &Style, input: LayoutInput, width: f32) -> Size<Option<f32>> {
    let padding = style
        .padding
        .map(|v| v.resolve_or_zero(input.parent_size.width, |_, _| 0.));
    let border = style
        .border
        .map(|v| v.resolve_or_zero(input.parent_size.width, |_, _| 0.));
    let vertical = padding.top + padding.bottom + border.top + border.bottom;
    let height = input
        .known_dimensions
        .height
        .map(|h| (h - vertical).max(0.))
        .or_else(|| {
            style
                .size
                .height
                .maybe_resolve(input.parent_size.height, |_, _| 0.)
                .map(|h| {
                    if style.box_sizing == taffy::BoxSizing::BorderBox {
                        (h - vertical).max(0.)
                    } else {
                        h
                    }
                })
        });
    Size {
        width: width.is_finite().then_some(width),
        height,
    }
}

fn collapses_trailing_margin(style: &Style, input: LayoutInput, inline: &InlineStyle) -> bool {
    input.vertical_margins_are_collapsible.end
        && !inline.display.starts_with("inline")
        && style.display == Display::Block
        && !style.position.is_out_of_flow()
        && !style.overflow.x.is_scroll_container()
        && !style.overflow.y.is_scroll_container()
        && !style.contain.establishes_independent_formatting_context()
        && input.known_dimensions.height.is_none()
        && style.size.height.is_auto()
        && style
            .min_size
            .height
            .resolve_or_zero(input.parent_size.height, |_, _| 0.)
            == 0.
        && style
            .padding
            .bottom
            .resolve_or_zero(input.parent_size.width, |_, _| 0.)
            == 0.
        && style
            .border
            .bottom
            .resolve_or_zero(input.parent_size.width, |_, _| 0.)
            == 0.
}

fn append_baselines(target: &mut Baselines, source: Baselines, offset: f32) {
    if target.first.is_none() {
        target.first = source.first.or(source.last).map(|value| value + offset);
    }
    if let Some(last) = source.last.or(source.first) {
        target.last = Some(last + offset);
    }
}

fn content_baselines(
    style: &Style,
    input: LayoutInput,
    width: f32,
    baselines: Baselines,
) -> Baselines {
    let basis = input.parent_size.width.or(Some(width));
    let top = style.padding.top.resolve_or_zero(basis, |_, _| 0.)
        + style.border.top.resolve_or_zero(basis, |_, _| 0.);
    Baselines {
        first: baselines.first.map(|value| value + top),
        last: baselines.last.map(|value| value + top),
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct InlineStyle {
    pub display: String,
    pub line_height: f32,
    pub baseline: f32,
    pub align: String,
    pub vertical_align: String,
    pub nowrap: bool,
}
pub(crate) struct InlineTree<'a, C, F> {
    pub tree: &'a mut TaffyTree<C>,
    pub layouts: &'a mut FxHashMap<NodeId, Layout>,
    pub fragments: &'a mut FxHashMap<NodeId, Vec<Layout>>,
    pub styles: &'a FxHashMap<NodeId, InlineStyle>,
    pub measure: F,
    pub text: &'a FxHashMap<NodeId, std::rc::Rc<crate::css_inline_text::InlineText>>,
    pub scale: f32,
    details: FxHashMap<NodeId, DetailedLayoutInfo>,
    computed_baselines: FxHashMap<NodeId, Baselines>,
}
impl<'a, C, F> InlineTree<'a, C, F>
where
    F: FnMut(LayoutInput, NodeId, Option<&mut C>, &Style) -> LayoutOutput,
{
    pub fn new(
        tree: &'a mut TaffyTree<C>,
        layouts: &'a mut FxHashMap<NodeId, Layout>,
        fragments: &'a mut FxHashMap<NodeId, Vec<Layout>>,
        styles: &'a FxHashMap<NodeId, InlineStyle>,
        text: &'a FxHashMap<NodeId, std::rc::Rc<crate::css_inline_text::InlineText>>,
        scale: f32,
        measure: F,
    ) -> Self {
        Self {
            tree,
            layouts,
            fragments,
            styles,
            text,
            scale,
            measure,
            details: Default::default(),
            computed_baselines: Default::default(),
        }
    }
    fn style(&self, id: NodeId) -> &Style {
        self.tree.style(id).unwrap()
    }
    fn inline(&self, id: NodeId) -> bool {
        self.styles
            .get(&id)
            .is_some_and(|s| s.display.starts_with("inline"))
    }
    fn atomic_baseline(&self, id: NodeId, output: &LayoutOutput, bottom_margin: f32) -> f32 {
        if self
            .styles
            .get(&id)
            .is_some_and(|s| s.display == "inline-block")
            && (self.style(id).overflow.x != taffy::Overflow::Visible
                || self.style(id).overflow.y != taffy::Overflow::Visible)
        {
            return output.size.height + bottom_margin;
        }
        let baselines = output.baselines;
        let baseline =
            if self.styles.get(&id).is_some_and(|style| {
                matches!(style.display.as_str(), "inline-flex" | "inline-grid")
            }) {
                baselines.first.or(baselines.last)
            } else {
                baselines.last.or(baselines.first)
            };
        baseline.unwrap_or(output.size.height + bottom_margin)
    }
    fn used_style(&self, id: NodeId) -> Style {
        let mut style = self.style(id).clone();
        if self.styles.get(&id).is_some_and(|s| s.display == "inline")
            && !style.position.is_out_of_flow()
            && self.tree.parent(id).is_some_and(|parent| {
                !matches!(self.style(parent).display, Display::Flex | Display::Grid)
            })
        {
            style.size = Size::auto();
        }
        style
    }
    fn flow(&self, id: NodeId) -> bool {
        self.style(id).display == Display::Block
            && (self.styles.get(&id).is_some_and(|s| s.display == "inline")
                || self.child_ids(id).any(|child| self.inline(child)))
    }
    fn fit_atomic_inline(
        &mut self,
        id: NodeId,
        input: LayoutInput,
        available: f32,
        measured: LayoutOutput,
    ) -> LayoutOutput {
        let style = self.style(id).clone();
        // Taffy's flex/grid algorithms do not implement the outer inline
        // shrink-to-fit constraint. Resolve its intrinsic interval here, then
        // let the existing algorithm lay out its children at the chosen width.
        if !self.inline(id)
            || !(style.size.width.is_auto() || style.size.width == taffy::Dimension::fit_content())
        {
            return measured;
        }
        let minimum = self
            .compute(
                id,
                LayoutInput {
                    known_dimensions: Size::NONE,
                    available_space: Size {
                        width: AvailableSpace::MinContent,
                        height: AvailableSpace::MaxContent,
                    },
                    run_mode: RunMode::ComputeSize,
                    ..input
                },
                None,
            )
            .size
            .width;
        let width = available.max(minimum).min(measured.size.width);
        self.compute(
            id,
            LayoutInput {
                known_dimensions: Size {
                    width: Some(width),
                    height: input.known_dimensions.height,
                },
                available_space: Size {
                    width: AvailableSpace::Definite(width),
                    height: AvailableSpace::MaxContent,
                },
                ..input
            },
            None,
        )
    }
    fn compute(
        &mut self,
        id: NodeId,
        input: LayoutInput,
        block: Option<&mut BlockContext<'_>>,
    ) -> LayoutOutput {
        if input.run_mode == RunMode::PerformHiddenLayout {
            return compute_hidden_layout(self, id);
        }
        let output = compute_cached_layout(self, id, input, |tree, id, mut input| {
            let style = tree.used_style(id);
            // Intrinsic inline-block sizing also needs its last line's baseline.
            // Reuse Taffy's actual child placement rather than approximating it
            // from the outer height (which may include padding or empty blocks).
            if input.run_mode == RunMode::ComputeSize
                && tree
                    .styles
                    .get(&id)
                    .is_some_and(|s| s.display == "inline-block")
            {
                input.run_mode = RunMode::PerformLayout;
            }
            let mut output = if style.display == Display::None {
                compute_hidden_layout(tree, id)
            } else if tree.child_count(id) == 0 {
                let mut measured =
                    (tree.measure)(input, id, tree.tree.get_node_context_mut(id), &style);
                if let Some(text) = tree.text.get(&id) {
                    let baseline = |atom: &crate::css_inline_text::TextAtom| {
                        (atom.line.ascent.as_f32()
                            + (text.height.as_f32()
                                - atom.line.ascent.as_f32()
                                - atom.line.descent.as_f32())
                                / 2.)
                            * tree.scale
                    };
                    measured.baselines.first =
                        text.atoms.iter().find(|atom| !atom.newline).map(baseline);
                    measured.baselines.last = text
                        .atoms
                        .iter()
                        .rev()
                        .find(|atom| !atom.newline)
                        .map(|atom| {
                            (measured.size.height - text.height.as_f32() * tree.scale).max(0.)
                                + baseline(atom)
                        });
                }
                measured
            } else if tree.flow(id) {
                tree.compute_inline(id, input)
            } else {
                match style.display {
                    Display::Flex => compute_flexbox_layout(tree, id, input),
                    Display::Grid => compute_grid_layout(tree, id, input),
                    Display::Block | Display::FlowRoot => {
                        let block = if style.display == Display::FlowRoot {
                            None
                        } else {
                            block
                        };
                        let mut output = compute_block_layout(tree, id, input, block);
                        if input.run_mode == RunMode::PerformLayout
                            && !style.contain.suppresses_baseline()
                        {
                            output.baselines.last = tree
                                .child_ids(id)
                                .collect::<Vec<_>>()
                                .into_iter()
                                .rev()
                                .find_map(|child| {
                                    let style = tree.style(child);
                                    if style.display == Display::None
                                        || style.position.is_out_of_flow()
                                    {
                                        return None;
                                    }
                                    let baseline = tree.computed_baselines.get(&child)?;
                                    let baseline = baseline.last.or(baseline.first)?;
                                    Some(tree.layouts.get(&child)?.location.y + baseline)
                                });
                        }
                        output
                    }
                    Display::None => unreachable!(),
                }
            };
            if input.run_mode == RunMode::PerformLayout {
                compute_oof_layout(tree, id, &mut output);
            }
            output
        });
        self.computed_baselines.insert(id, output.baselines);
        output
    }
    fn compute_inline(&mut self, id: NodeId, input: LayoutInput) -> LayoutOutput {
        if self.has_text_flow(id) {
            return self.compute_text_inline(id, input);
        }
        let style = self.used_style(id);
        let settings = self.styles.get(&id).cloned().unwrap_or_default();
        let children = self.child_ids(id).collect::<Vec<_>>();
        // Leaf sizing supplies CSS box sizing, limits, percentages and padding.
        // The closure measures the content's actual line boxes.
        let mut placed = Vec::new();
        let mut candidates = OofCandidates::new();
        let mut descended = FxHashMap::default();
        let mut percentage_basis = Size::NONE;
        let mut collapsed_bottom = 0.;
        let mut baselines = Baselines::NONE;
        let mut output = compute_leaf_layout(
            input,
            &style,
            |_, _| 0.,
            |known, available| {
                let width = known.width.unwrap_or_else(|| match available.width {
                    AvailableSpace::Definite(w) => w,
                    AvailableSpace::MinContent => 0.,
                    _ => f32::INFINITY,
                });
                percentage_basis = inline_percentage_basis(&style, input, width);
                let mut x = 0f32;
                let mut y = 0f32;
                let mut used = 0f32;
                let mut ascent = 0f32;
                let mut descent = 0f32;
                let mut row = Vec::<(NodeId, Layout, f32, String)>::new();
                placed.clear();
                candidates.clear();
                descended.clear();
                baselines = Baselines::NONE;
                let flush = |row: &mut Vec<(NodeId, Layout, f32, String)>,
                             placed: &mut Vec<(NodeId, Layout)>,
                             x: f32,
                             y: &mut f32,
                             ascent: &mut f32,
                             descent: &mut f32,
                             baselines: &mut Baselines| {
                    if row.is_empty() {
                        return;
                    }
                    *ascent = (*ascent).max(settings.baseline);
                    *descent = (*descent).max(settings.line_height - settings.baseline);
                    let height = (*ascent + *descent).max(settings.line_height);
                    append_baselines(baselines, Baselines::from_first(Some(*ascent)), *y);
                    let extra = if width.is_finite() {
                        (width - x).max(0.)
                    } else {
                        0.
                    };
                    let shift = match settings.align.as_str() {
                        "center" => extra / 2.,
                        "right" | "end" => extra,
                        _ => 0.,
                    };
                    for (child, mut layout, baseline, align) in row.drain(..) {
                        layout.location.x += shift;
                        layout.location.y = *y
                            + match align.as_str() {
                                "top" | "text-top" => 0.,
                                "bottom" | "text-bottom" => height - layout.size.height,
                                "middle" => (height - layout.size.height) / 2.,
                                _ => *ascent - baseline,
                            };
                        placed.push((child, layout));
                    }
                    *y += height;
                    *ascent = 0.;
                    *descent = 0.;
                };
                for (order, &child) in children.iter().enumerate() {
                    let child_style = self.style(child).clone();
                    if child_style.display == Display::None {
                        self.compute(child, LayoutInput::HIDDEN, None);
                        continue;
                    }
                    if child_style.position.is_out_of_flow() {
                        candidates.push(OofCandidate {
                            node: child,
                            order: order as u32,
                            position: child_style.position,
                            static_position: Point {
                                x: AxisStaticPosition::from_alignment(
                                    taffy::AlignItems::START,
                                    Line { start: x, end: x },
                                    false,
                                ),
                                y: AxisStaticPosition::from_alignment(
                                    taffy::AlignItems::START,
                                    Line { start: y, end: y },
                                    false,
                                ),
                            },
                        });
                        continue;
                    }
                    let is_inline =
                        self.inline(child) || self.tree.get_node_context(child).is_some();
                    if !is_inline {
                        flush(
                            &mut row,
                            &mut placed,
                            x,
                            &mut y,
                            &mut ascent,
                            &mut descent,
                            &mut baselines,
                        );
                        x = 0.;
                    }
                    let margin = child_style
                        .margin
                        .map(|value| value.resolve_or_zero(percentage_basis.width, |_, _| 0.));
                    let block_width =
                        (!is_inline && child_style.size.width.is_auto() && width.is_finite())
                            .then(|| (width - margin.left - margin.right).max(0.));
                    let child_input = LayoutInput {
                        known_dimensions: Size {
                            width: block_width,
                            height: None,
                        },
                        parent_size: percentage_basis,
                        available_space: Size {
                            width: if is_inline {
                                AvailableSpace::MaxContent
                            } else {
                                available.width
                            },
                            height: AvailableSpace::MaxContent,
                        },
                        vertical_margins_are_collapsible: Line::FALSE,
                        ..input
                    };
                    let mut result = self.compute(child, child_input, None);
                    if is_inline
                        && !settings.nowrap
                        && x > 0.
                        && x + margin.left + result.size.width + margin.right > width
                    {
                        flush(
                            &mut row,
                            &mut placed,
                            x,
                            &mut y,
                            &mut ascent,
                            &mut descent,
                            &mut baselines,
                        );
                        x = 0.;
                    }
                    // Atomic inline boxes shrink to available width between their
                    // min/max content sizes; their internal flex/grid stays intact.
                    if result.size.width + margin.left + margin.right > width
                        && width.is_finite()
                        && !settings.nowrap
                    {
                        result = self.fit_atomic_inline(
                            child,
                            child_input,
                            (width - margin.left - margin.right).max(0.),
                            result,
                        );
                    }
                    let padding = child_style
                        .padding
                        .map(|v| v.resolve_or_zero(width.is_finite().then_some(width), |_, _| 0.));
                    let border = child_style
                        .border
                        .map(|v| v.resolve_or_zero(width.is_finite().then_some(width), |_, _| 0.));
                    let baseline = self.atomic_baseline(child, &result, margin.bottom);
                    let layout = Layout {
                        order: order as u32,
                        size: result.size,
                        location: Point {
                            x: x + margin.left,
                            y,
                        },
                        padding,
                        border,
                        margin,
                        scrollable_overflow_rect: result.scrollable_overflow_rect,
                        ..Layout::new()
                    };
                    descended.insert(child, result.oof_candidates);
                    let align = self
                        .styles
                        .get(&child)
                        .map(|s| s.vertical_align.clone())
                        .unwrap_or_default();
                    if !is_inline {
                        let mut layout = layout;
                        layout.location.y = y + margin.top;
                        append_baselines(&mut baselines, result.baselines, layout.location.y);
                        used = used.max(layout.size.width + margin.left + margin.right);
                        y += margin.top + layout.size.height + margin.bottom;
                        placed.push((child, layout));
                        continue;
                    }
                    ascent = ascent.max(baseline + margin.top);
                    descent = descent.max(result.size.height + margin.bottom - baseline);
                    x += margin.left + result.size.width + margin.right;
                    used = used.max(x);
                    row.push((child, layout, baseline, align));
                }
                flush(
                    &mut row,
                    &mut placed,
                    x,
                    &mut y,
                    &mut ascent,
                    &mut descent,
                    &mut baselines,
                );
                if collapses_trailing_margin(&style, input, &settings)
                    && let Some((child, layout)) = placed.last()
                    && !self.inline(*child)
                    && self.tree.get_node_context(*child).is_none()
                {
                    collapsed_bottom = layout.margin.bottom;
                    y -= collapsed_bottom;
                }
                Size {
                    width: known.width.unwrap_or(used),
                    height: y,
                }
            },
        );
        output.bottom_margin = CollapsibleMarginSet::from_margin(collapsed_bottom);
        output.baselines = if style.contain.suppresses_baseline() {
            Baselines::NONE
        } else {
            content_baselines(&style, input, output.size.width, baselines)
        };
        if input.run_mode == RunMode::PerformLayout {
            let basis = input.parent_size.width.unwrap_or(output.size.width);
            let pad = style
                .padding
                .map(|v| v.resolve_or_zero(Some(basis), |_, _| 0.));
            let border = style
                .border
                .map(|v| v.resolve_or_zero(Some(basis), |_, _| 0.));
            let origin = Point {
                x: pad.left + border.left,
                y: pad.top + border.top,
            };
            candidates.translate(origin);
            for (child, mut layout) in placed {
                let offset = relative_offset(self.style(child), percentage_basis, style.direction);
                layout.location.x += origin.x + offset.x;
                layout.location.y += origin.y + offset.y;
                if let Some(mut nested) = descended.remove(&child) {
                    nested.translate(layout.location);
                    candidates.append(&mut nested);
                }
                self.set_unrounded_layout(child, &layout);
            }
            output.oof_candidates = candidates;
            output.oof_positioning_area = Some(OofPositioningArea {
                size: Size {
                    width: output.size.width - border.left - border.right,
                    height: output.size.height - border.top - border.bottom,
                },
                offset: Point {
                    x: border.left,
                    y: border.top,
                },
            });
        }
        output
    }
}
impl<C, F> TraversePartialTree for InlineTree<'_, C, F> {
    type ChildIter<'a>
        = std::vec::IntoIter<NodeId>
    where
        Self: 'a;
    fn child_ids(&self, id: NodeId) -> Self::ChildIter<'_> {
        self.tree.children(id).unwrap().into_iter()
    }
    fn child_count(&self, id: NodeId) -> usize {
        self.tree.child_count(id)
    }
    fn get_child_id(&self, id: NodeId, index: usize) -> NodeId {
        self.tree.get_child_id(id, index)
    }
}
impl<C, F> CacheTree for InlineTree<'_, C, F> {
    fn cache_get(&self, id: NodeId, input: &LayoutInput) -> Option<LayoutOutput> {
        self.tree.cache_get(id, input)
    }
    fn cache_store(&mut self, id: NodeId, input: &LayoutInput, output: LayoutOutput) {
        self.tree.cache_store(id, input, output)
    }
    fn cache_clear(&mut self, id: NodeId) {
        self.tree.cache_clear(id)
    }
}
impl<C, F> LayoutPartialTree for InlineTree<'_, C, F>
where
    F: FnMut(LayoutInput, NodeId, Option<&mut C>, &Style) -> LayoutOutput,
{
    type CoreContainerStyle<'a>
        = &'a Style
    where
        Self: 'a;
    type CustomIdent = String;
    fn get_core_container_style(&self, id: NodeId) -> &Style {
        self.style(id)
    }
    fn set_unrounded_layout(&mut self, id: NodeId, layout: &Layout) {
        self.layouts.insert(id, *layout);
    }
    fn compute_child_layout(&mut self, id: NodeId, input: LayoutInput) -> LayoutOutput {
        self.compute(id, input, None)
    }
}
impl<C, F> LayoutContainingBlock for InlineTree<'_, C, F>
where
    F: FnMut(LayoutInput, NodeId, Option<&mut C>, &Style) -> LayoutOutput,
{
    type OofItemStyle<'a>
        = &'a Style
    where
        Self: 'a;
    fn get_oof_item_style(&self, id: NodeId) -> &Style {
        self.style(id)
    }
    fn clear_hoisted_children(&mut self, _: NodeId) {}
    fn add_hoisted_children(&mut self, _: NodeId, _: &[NodeId]) {}
    fn get_detailed_layout_info(&self, id: NodeId) -> &DetailedLayoutInfo {
        self.details.get(&id).unwrap_or(&DetailedLayoutInfo::None)
    }
}
impl<C, F> LayoutBlockContainer for InlineTree<'_, C, F>
where
    F: FnMut(LayoutInput, NodeId, Option<&mut C>, &Style) -> LayoutOutput,
{
    type BlockContainerStyle<'a>
        = &'a Style
    where
        Self: 'a;
    type BlockItemStyle<'a>
        = &'a Style
    where
        Self: 'a;
    fn get_block_container_style(&self, id: NodeId) -> &Style {
        self.style(id)
    }
    fn get_block_child_style(&self, id: NodeId) -> &Style {
        self.style(id)
    }
    fn compute_block_child_layout(
        &mut self,
        id: NodeId,
        input: LayoutInput,
        block: Option<&mut BlockContext<'_>>,
    ) -> LayoutOutput {
        self.compute(id, input, block)
    }
}
impl<C, F> LayoutFlexboxContainer for InlineTree<'_, C, F>
where
    F: FnMut(LayoutInput, NodeId, Option<&mut C>, &Style) -> LayoutOutput,
{
    type FlexboxContainerStyle<'a>
        = &'a Style
    where
        Self: 'a;
    type FlexboxItemStyle<'a>
        = &'a Style
    where
        Self: 'a;
    fn get_flexbox_container_style(&self, id: NodeId) -> &Style {
        self.style(id)
    }
    fn get_flexbox_child_style(&self, id: NodeId) -> &Style {
        self.style(id)
    }
}
impl<C, F> LayoutGridContainer for InlineTree<'_, C, F>
where
    F: FnMut(LayoutInput, NodeId, Option<&mut C>, &Style) -> LayoutOutput,
{
    type GridContainerStyle<'a>
        = &'a Style
    where
        Self: 'a;
    type GridItemStyle<'a>
        = &'a Style
    where
        Self: 'a;
    fn get_grid_container_style(&self, id: NodeId) -> &Style {
        self.style(id)
    }
    fn get_grid_child_style(&self, id: NodeId) -> &Style {
        self.style(id)
    }
    fn set_detailed_grid_info(&mut self, id: NodeId, info: DetailedGridInfo) {
        self.details
            .insert(id, DetailedLayoutInfo::Grid(Box::new(info)));
    }
}
