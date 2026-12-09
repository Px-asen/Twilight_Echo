use super::*;
use crate::css_inline_text::PlacedAtom;

#[derive(Clone)]
struct Fragment {
    node: NodeId,
    ancestors: Vec<NodeId>,
    atom: Option<usize>,
    layout: Layout,
    baseline: f32,
    space: bool,
    newline: bool,
    block: bool,
    nowrap: bool,
    gap: bool,
    oof: OofCandidates,
}
impl<C, F> InlineTree<'_, C, F>
where
    F: FnMut(LayoutInput, NodeId, Option<&mut C>, &Style) -> LayoutOutput,
{
    pub(super) fn has_text_flow(&self, id: NodeId) -> bool {
        self.child_ids(id).any(|child| {
            self.text.contains_key(&child)
                || self
                    .styles
                    .get(&child)
                    .is_some_and(|s| s.display == "inline")
                    && self.has_text_flow(child)
        })
    }
    fn collect_fragments(
        &mut self,
        id: NodeId,
        path: &[NodeId],
        input: LayoutInput,
        out: &mut Vec<Fragment>,
    ) {
        for child in self.child_ids(id).collect::<Vec<_>>() {
            if self.style(child).display == Display::None {
                self.compute(child, LayoutInput::HIDDEN, None);
                continue;
            }
            if let Some(text) = self.text.get(&child).cloned() {
                // Populate the text element's ordinary layout/index state. Its
                // final fragments below supply the positions across siblings.
                self.compute(
                    child,
                    LayoutInput {
                        known_dimensions: Size::NONE,
                        available_space: Size::MAX_CONTENT,
                        ..input
                    },
                    None,
                );
                for (i, atom) in text.atoms.iter().enumerate() {
                    let height = text.height.as_f32() * self.scale;
                    let baseline = (atom.line.ascent.as_f32()
                        + (text.height.as_f32()
                            - atom.line.ascent.as_f32()
                            - atom.line.descent.as_f32())
                            / 2.)
                        * self.scale;
                    out.push(Fragment {
                        node: child,
                        ancestors: path.to_vec(),
                        atom: Some(i),
                        layout: Layout {
                            size: Size {
                                width: atom.line.width.as_f32() * self.scale,
                                height,
                            },
                            ..Layout::new()
                        },
                        baseline,
                        space: text.collapses && atom.whitespace,
                        newline: atom.newline,
                        block: false,
                        nowrap: text.nowrap,
                        gap: false,
                        oof: OofCandidates::new(),
                    });
                }
            } else if self
                .styles
                .get(&child)
                .is_some_and(|s| s.display == "inline")
                && self.child_count(child) > 0
                && !self.style(child).position.is_out_of_flow()
            {
                let style = self.style(child).clone();
                let basis = input.parent_size.width;
                let padding = style.padding.map(|v| v.resolve_or_zero(basis, |_, _| 0.));
                let border = style.border.map(|v| v.resolve_or_zero(basis, |_, _| 0.));
                let margin = style.margin.map(|v| v.resolve_or_zero(basis, |_, _| 0.));
                let edge = |width, gap| Fragment {
                    node: child,
                    ancestors: path.to_vec(),
                    atom: None,
                    layout: Layout {
                        size: Size { width, height: 0. },
                        ..Layout::new()
                    },
                    baseline: 0.,
                    space: false,
                    newline: false,
                    block: false,
                    nowrap: true,
                    gap,
                    oof: OofCandidates::new(),
                };
                if margin.left != 0. {
                    out.push(edge(margin.left, true));
                }
                if padding.left + border.left != 0. {
                    out.push(edge(padding.left + border.left, false));
                }
                let mut ancestors = path.to_vec();
                ancestors.push(child);
                self.collect_fragments(child, &ancestors, input, out);
                if padding.right + border.right != 0. {
                    out.push(edge(padding.right + border.right, false));
                }
                if margin.right != 0. {
                    out.push(edge(margin.right, true));
                }
            } else {
                let style = self.style(child).clone();
                let basis = input.parent_size.width;
                let padding = style.padding.map(|v| v.resolve_or_zero(basis, |_, _| 0.));
                let border = style.border.map(|v| v.resolve_or_zero(basis, |_, _| 0.));
                let margin = style.margin.map(|v| v.resolve_or_zero(basis, |_, _| 0.));
                let atomic = self.inline(child);
                // Inline boxes shrink to the containing line's available width;
                // percentages still resolve against that line's full content box.
                let available_width = match input.available_space.width {
                    AvailableSpace::Definite(width) => {
                        AvailableSpace::Definite((width - margin.left - margin.right).max(0.))
                    }
                    other => other,
                };
                let block_width = if !atomic && style.size.width.is_auto() {
                    match available_width {
                        AvailableSpace::Definite(width) => Some(width),
                        _ => None,
                    }
                } else {
                    None
                };
                let mut result = self.compute(
                    child,
                    LayoutInput {
                        known_dimensions: Size {
                            width: block_width,
                            height: None,
                        },
                        available_space: Size {
                            width: if atomic {
                                AvailableSpace::MaxContent
                            } else {
                                available_width
                            },
                            height: AvailableSpace::MaxContent,
                        },
                        vertical_margins_are_collapsible: Line::FALSE,
                        ..input
                    },
                    None,
                );
                if atomic
                    && let AvailableSpace::Definite(width) = available_width
                    && result.size.width > width
                {
                    result = self.fit_atomic_inline(
                        child,
                        LayoutInput {
                            known_dimensions: Size::NONE,
                            vertical_margins_are_collapsible: Line::FALSE,
                            ..input
                        },
                        width,
                        result,
                    );
                }
                out.push(Fragment {
                    node: child,
                    ancestors: path.to_vec(),
                    atom: None,
                    layout: Layout {
                        size: result.size,
                        scrollable_overflow_rect: result.scrollable_overflow_rect,
                        padding,
                        border,
                        margin,
                        ..Layout::new()
                    },
                    baseline: self.atomic_baseline(child, &result, margin.bottom),
                    space: false,
                    newline: false,
                    block: !atomic,
                    nowrap: false,
                    gap: false,
                    oof: result.oof_candidates,
                });
            }
        }
    }
    pub(super) fn compute_text_inline(&mut self, id: NodeId, input: LayoutInput) -> LayoutOutput {
        let style = self.used_style(id);
        let settings = self.styles.get(&id).cloned().unwrap_or_default();
        let mut final_fragments = Vec::new();
        let mut candidates = OofCandidates::new();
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
                let mut fragments = Vec::new();
                self.collect_fragments(
                    id,
                    &[],
                    LayoutInput {
                        known_dimensions: Size::NONE,
                        parent_size: percentage_basis,
                        available_space: available,
                        vertical_margins_are_collapsible: Line::FALSE,
                        ..input
                    },
                    &mut fragments,
                );
                let mut row = Vec::<Fragment>::new();
                let mut x = 0f32;
                let mut y = 0f32;
                let mut used = 0f32;
                final_fragments.clear();
                candidates.clear();
                baselines = Baselines::NONE;
                let styles = self.styles;
                let flush = |row: &mut Vec<Fragment>,
                             x: &mut f32,
                             y: &mut f32,
                             used: &mut f32,
                             placed: &mut Vec<Fragment>,
                             baselines: &mut Baselines| {
                    while row.last().is_some_and(|f| f.space) {
                        *x -= row.pop().unwrap().layout.size.width;
                    }
                    if row.is_empty() {
                        *x = 0.;
                        return;
                    }
                    let ascent = row
                        .iter()
                        .map(|f| f.baseline + f.layout.margin.top)
                        .fold(settings.baseline, f32::max);
                    let descent = row
                        .iter()
                        .map(|f| f.layout.size.height + f.layout.margin.bottom - f.baseline)
                        .fold(settings.line_height - settings.baseline, f32::max);
                    let height = (ascent + descent).max(settings.line_height);
                    append_baselines(baselines, Baselines::from_first(Some(ascent)), *y);
                    let spare = if width.is_finite() {
                        (width - *x).max(0.)
                    } else {
                        0.
                    };
                    let shift = match settings.align.as_str() {
                        "center" => spare / 2.,
                        "right" | "end" => spare,
                        _ => 0.,
                    };
                    for mut f in row.drain(..) {
                        f.layout.location.x += shift;
                        let align = styles
                            .get(&f.node)
                            .map(|s| s.vertical_align.as_str())
                            .unwrap_or("");
                        f.layout.location.y = *y
                            + match align {
                                "top" | "text-top" => f.layout.margin.top,
                                "bottom" | "text-bottom" => {
                                    height - f.layout.size.height - f.layout.margin.bottom
                                }
                                "middle" => {
                                    (height - f.layout.size.height + f.layout.margin.top
                                        - f.layout.margin.bottom)
                                        / 2.
                                }
                                _ => ascent - f.baseline,
                            };
                        if f.layout.size.height == 0. {
                            f.layout.location.y = *y;
                            f.layout.size.height = height;
                        }
                        placed.push(f);
                    }
                    *used = (*used).max(*x);
                    *y += height;
                    *x = 0.;
                };
                for mut f in fragments.iter().cloned() {
                    if self.style(f.node).position.is_out_of_flow() {
                        candidates.push(OofCandidate {
                            node: f.node,
                            order: candidates.as_slice().len() as u32,
                            position: self.style(f.node).position,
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
                    if f.newline {
                        if row.is_empty() {
                            y += settings.line_height.max(f.layout.size.height);
                        }
                        flush(
                            &mut row,
                            &mut x,
                            &mut y,
                            &mut used,
                            &mut final_fragments,
                            &mut baselines,
                        );
                        continue;
                    }
                    if f.block {
                        flush(
                            &mut row,
                            &mut x,
                            &mut y,
                            &mut used,
                            &mut final_fragments,
                            &mut baselines,
                        );
                        f.layout.location.x = f.layout.margin.left;
                        f.layout.location.y = y + f.layout.margin.top;
                        if let Some(child) = self.computed_baselines.get(&f.node) {
                            append_baselines(&mut baselines, *child, f.layout.location.y);
                        }
                        y += f.layout.margin.top + f.layout.size.height + f.layout.margin.bottom;
                        used = used.max(
                            f.layout.margin.left + f.layout.size.width + f.layout.margin.right,
                        );
                        final_fragments.push(f);
                        continue;
                    }
                    if f.space && (row.is_empty() || row.last().is_some_and(|p| p.space)) {
                        continue;
                    }
                    if !f.nowrap
                        && !settings.nowrap
                        && !f.space
                        && x > 0.
                        && x + f.layout.margin.left + f.layout.size.width + f.layout.margin.right
                            > width
                    {
                        flush(
                            &mut row,
                            &mut x,
                            &mut y,
                            &mut used,
                            &mut final_fragments,
                            &mut baselines,
                        );
                    }
                    f.layout.location.x = x + f.layout.margin.left;
                    x += f.layout.margin.left + f.layout.size.width + f.layout.margin.right;
                    row.push(f);
                }
                flush(
                    &mut row,
                    &mut x,
                    &mut y,
                    &mut used,
                    &mut final_fragments,
                    &mut baselines,
                );
                if collapses_trailing_margin(&style, input, &settings)
                    && let Some(last) = final_fragments.last().filter(|f| f.block)
                {
                    collapsed_bottom = last.layout.margin.bottom;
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
            let mut bounds = FxHashMap::<NodeId, (Point<f32>, Size<f32>)>::default();
            let mut boxes = FxHashMap::<NodeId, Vec<Layout>>::default();
            let mut placements = FxHashMap::<NodeId, Vec<PlacedAtom>>::default();
            let mut templates = FxHashMap::default();
            for f in &final_fragments {
                if f.gap {
                    continue;
                }
                if f.atom.is_none() {
                    templates.entry(f.node).or_insert(f.layout);
                }
                for node in f.ancestors.iter().copied().chain(std::iter::once(f.node)) {
                    let mut piece = f.layout;
                    if self
                        .styles
                        .get(&node)
                        .is_some_and(|s| s.display == "inline")
                    {
                        let style = self.style(node);
                        let basis = percentage_basis.width;
                        let top = style.padding.top.resolve_or_zero(basis, |_, _| 0.)
                            + style.border.top.resolve_or_zero(basis, |_, _| 0.);
                        let bottom = style.padding.bottom.resolve_or_zero(basis, |_, _| 0.)
                            + style.border.bottom.resolve_or_zero(basis, |_, _| 0.);
                        piece.location.y -= top;
                        piece.size.height += top + bottom;
                    }
                    let rows = boxes.entry(node).or_default();
                    if let Some(row) = rows
                        .last_mut()
                        .filter(|r| (r.location.y - piece.location.y).abs() < 0.01)
                    {
                        row.size.width = (piece.location.x + piece.size.width - row.location.x)
                            .max(row.size.width);
                        row.size.height = row.size.height.max(piece.size.height);
                    } else {
                        rows.push(piece);
                    }
                    bounds
                        .entry(node)
                        .and_modify(|(p, s)| {
                            let far = Point {
                                x: (p.x + s.width).max(piece.location.x + piece.size.width),
                                y: (p.y + s.height).max(piece.location.y + piece.size.height),
                            };
                            p.x = p.x.min(piece.location.x);
                            p.y = p.y.min(piece.location.y);
                            s.width = far.x - p.x;
                            s.height = far.y - p.y;
                        })
                        .or_insert((piece.location, piece.size));
                }
            }
            let basis = input.parent_size.width.unwrap_or(output.size.width);
            let pad = style
                .padding
                .map(|v| v.resolve_or_zero(Some(basis), |_, _| 0.));
            let border = style
                .border
                .map(|v| v.resolve_or_zero(Some(basis), |_, _| 0.));
            for (&node, &(origin, size)) in &bounds {
                let parent = self
                    .tree
                    .parent(node)
                    .and_then(|p| bounds.get(&p))
                    .map(|b| b.0);
                let mut location = parent.map_or(
                    Point {
                        x: origin.x + pad.left + border.left,
                        y: origin.y + pad.top + border.top,
                    },
                    |p| Point {
                        x: origin.x - p.x,
                        y: origin.y - p.y,
                    },
                );
                let offset = relative_offset(self.style(node), percentage_basis, style.direction);
                location.x += offset.x;
                location.y += offset.y;
                self.set_unrounded_layout(
                    node,
                    &Layout {
                        location,
                        size,
                        ..templates.remove(&node).unwrap_or_else(Layout::new)
                    },
                );
                if let Some(mut rows) = boxes.remove(&node) {
                    for row in &mut rows {
                        row.location.x -= origin.x;
                        row.location.y -= origin.y;
                    }
                    self.fragments.insert(node, rows);
                }
            }
            for f in &final_fragments {
                if let Some(atom) = f.atom {
                    let base = bounds[&f.node].0;
                    placements.entry(f.node).or_default().push(PlacedAtom {
                        atom,
                        origin: crate::point(
                            crate::px((f.layout.location.x - base.x) / self.scale),
                            crate::px((f.layout.location.y - base.y) / self.scale),
                        ),
                    });
                }
            }
            for (node, placed) in placements {
                if let Some(text) = self.text.get(&node) {
                    *text.placed.borrow_mut() = Some(placed);
                }
            }
            candidates.translate(Point {
                x: pad.left + border.left,
                y: pad.top + border.top,
            });
            for f in &mut final_fragments {
                let offset = f
                    .ancestors
                    .iter()
                    .copied()
                    .chain(std::iter::once(f.node))
                    .fold(Point::ZERO, |sum, node| {
                        let offset =
                            relative_offset(self.style(node), percentage_basis, style.direction);
                        Point {
                            x: sum.x + offset.x,
                            y: sum.y + offset.y,
                        }
                    });
                f.oof.translate(Point {
                    x: f.layout.location.x + pad.left + border.left + offset.x,
                    y: f.layout.location.y + pad.top + border.top + offset.y,
                });
                candidates.append(&mut f.oof);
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
