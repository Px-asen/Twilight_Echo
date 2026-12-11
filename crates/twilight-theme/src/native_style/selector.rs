use super::ordinal::{Hit,Ordinal};
use lightningcss::{
    selector::{Combinator, Component, PseudoClass, PseudoElement as CssPseudoElement, Selector as CssSelector},
    stylesheet::PrinterOptions,
    traits::ToCss,
};
use parcel_selectors::attr::{AttrSelectorOperator, ParsedAttrSelectorOperation};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ElementState {
    pub hover: bool,
    pub active: bool,
    pub focus: bool,
    /// A native owner can observe a focused child before lazy child layout.
    pub focus_within: bool,
    pub focus_visible: bool,
    pub disabled: bool,
    pub checked: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PseudoElement {
    Before,
    After,
    Placeholder,
    Selection,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Element {
    /// A generated paint node belongs to its immediate originating element.
    /// It is excluded from the ordinary child and sibling selector tree.
    pub pseudo: Option<PseudoElement>,
    pub tag: String,
    pub id: String,
    pub classes: Vec<String>,
    pub attributes: BTreeMap<String, String>,
    pub state: ElementState,
    pub parent: Option<usize>,
    pub(super) child_position:Option<(usize,usize)>,
    pub(super) type_position:Option<(usize,usize)>,
    /// Existing native declarations, below the authored stylesheet in cascade.
    pub baseline: indexmap::IndexMap<String, String>,
    /// Explicit component inline longhands and variables beat normal author rules, while
    /// authored !important declarations keep the original CSS precedence.
    pub inline: indexmap::IndexMap<String, String>,
    /// Actual layout content box. Missing measurements never use viewport size.
    pub content_size: Option<super::ContainerSize>,
}
impl Element {
    pub fn new(tag: impl Into<String>, classes: &[&str]) -> Self {
        Self {
            pseudo: None,
            tag: tag.into(),
            id: String::new(),
            classes: classes.iter().map(|s| (*s).into()).collect(),
            attributes: BTreeMap::new(),
            state: Default::default(),
            parent: None,child_position:None,type_position:None,
            baseline: Default::default(),
            inline: Default::default(),
            content_size: None,
        }
    }
    pub fn pseudo(kind: PseudoElement) -> Self {
        Self { pseudo: Some(kind), ..Self::new("", &[]) }
    }
    pub fn attribute(mut self, key: &str, value: &str) -> Self {
        self.attributes.insert(key.into(), value.into());
        self
    }
    pub fn baseline(mut self, property: &str, value: &str) -> Self {
        self.baseline.insert(property.into(), value.into());
        self
    }
    /// One-based position and total in the original DOM list, including offscreen rows.
    pub fn sibling_position(mut self,index:usize,total:usize)->Self{
        self.child_position=(index>0 && index<=total).then_some((index,total));self
    }
    pub fn content_size(mut self, width: f32, height: f32) -> Self {
        self.content_size = Some(super::ContainerSize { width, height });
        self
    }
    pub fn inline(mut self, property: &str, value: &str) -> Self {
        self.inline.insert(property.into(), value.into());
        self
    }
    fn attribute_value(&self, name: &str) -> Option<&str> {
        match name {
            "id" if !self.id.is_empty() => Some(&self.id),
            "disabled" if self.state.disabled => Some(""),
            "checked" if self.state.checked => Some(""),
            _ => self.attributes.get(name).map(String::as_str),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ElementTree {
    pub nodes: Vec<Element>,
}
impl ElementTree {
    /// Refresh one observed element without discarding its complete-tree ordinals.
    pub fn replace_semantic(&mut self,index:usize,mut element:Element) {
        let old=&self.nodes[index];element.parent=old.parent;
        element.child_position=element.child_position.or(old.child_position);
        element.type_position=element.type_position.or(old.type_position);
        self.nodes[index]=element;
    }
    pub fn semantic_matches(&self,index:usize,mut element:Element)->bool {
        let old=&self.nodes[index];element.parent=old.parent;
        element.child_position=element.child_position.or(old.child_position);
        element.type_position=element.type_position.or(old.type_position);element==*old
    }
    /// Preserve explicit source-list ordinals supplied by virtualized native lists.
    pub fn index_observed_tree(&mut self) {
        let mut groups=BTreeMap::<usize,Vec<usize>>::new();
        for (i,node) in self.nodes.iter().enumerate(){if node.pseudo.is_none()&&let Some(parent)=node.parent{groups.entry(parent).or_default().push(i);}}
        for children in groups.values() {
            let mut totals=BTreeMap::new();for &i in children{*totals.entry(self.nodes[i].tag.clone()).or_insert(0usize)+=1;}
            let mut seen=BTreeMap::new();for (slot,&i) in children.iter().enumerate(){let e=&mut self.nodes[i];let n=seen.entry(e.tag.clone()).or_insert(0usize);*n+=1;e.child_position.get_or_insert((slot+1,children.len()));e.type_position.get_or_insert((*n,totals[&e.tag]));}
        }
    }
    pub fn push(&mut self, mut node: Element, parent: Option<usize>) -> usize {
        assert!(
            parent.is_none_or(|p| p < self.nodes.len()),
            "style parent must precede child"
        );
        node.parent = parent;
        self.nodes.push(node);
        self.nodes.len() - 1
    }
    /// Seal a complete sibling group. Never call this on a projected ancestor path.
    pub fn index_children(&mut self,parent:usize){
        let children:Vec<_>=self.nodes.iter().enumerate().filter_map(|(i,e)|(e.parent==Some(parent)&&e.pseudo.is_none()).then_some(i)).collect();
        let mut totals=BTreeMap::new();for &i in &children{*totals.entry(self.nodes[i].tag.clone()).or_insert(0usize)+=1;}
        let mut seen=BTreeMap::new();for (slot,&i) in children.iter().enumerate(){let e=&mut self.nodes[i];let n=seen.entry(e.tag.clone()).or_insert(0usize);*n+=1;e.child_position=Some((slot+1,children.len()));e.type_position=Some((*n,totals[&e.tag]));}
    }
    fn siblings_before(&self, node: usize) -> impl Iterator<Item = usize> + '_ {
        let parent = self.nodes[node].parent;
        (0..node)
            .rev()
            .filter(move |i| self.nodes[*i].parent == parent && self.nodes[*i].pseudo.is_none())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Selector {
    parts: Vec<Part>,
    pub specificity: u32,
}
#[derive(Clone, Debug, PartialEq)]
enum Part {
    Any,
    Root,
    Scope,
    Tag(String),
    Id(String),
    Class(String),
    Attribute(String, Option<(String, String, bool)>),
    State(&'static str),
    Position(Ordinal),
    Is(Vec<Selector>),
    Not(Vec<Selector>),
    Has(Vec<Selector>),
    PseudoElement(PseudoElement),
    OriginatingElement,
    Descendant,
    Child,
    Adjacent,
    Sibling,
}

pub(super) enum CandidateKey<'a> {
    Id(&'a str),
    Class(&'a str),
    Tag(&'a str),
    Pseudo(PseudoElement),
}

impl Selector {
    /// Use only positive requirements from the subject compound. Ancestors
    /// (including a pseudo-element's originating element) have different keys.
    pub(super) fn candidate_key(&self) -> Option<CandidateKey<'_>> {
        let mut key = None;
        for part in &self.parts {
            match part {
                Part::OriginatingElement | Part::Descendant | Part::Child | Part::Adjacent
                | Part::Sibling => break,
                Part::PseudoElement(pseudo) => return Some(CandidateKey::Pseudo(*pseudo)),
                Part::Id(id) => key = Some(CandidateKey::Id(id)),
                Part::Class(class) if !matches!(key, Some(CandidateKey::Id(_) | CandidateKey::Class(_))) => {
                    key = Some(CandidateKey::Class(class));
                }
                Part::Tag(tag) if key.is_none() => key = Some(CandidateKey::Tag(tag)),
                _ => {}
            }
        }
        key
    }

    pub fn requires_complete_tree(&self)->bool {
        self.parts.iter().any(|p|match p {
            Part::Adjacent|Part::Sibling|Part::Position(_)|Part::Has(_)|Part::State("empty"|"focus-within")=>true,
            Part::Is(s)|Part::Not(s)=>s.iter().any(Self::requires_complete_tree),
            _=>false,
        })
    }
    pub fn depends_on_later_nodes(&self) -> bool {
        self.parts.iter().any(|part| match part {
            Part::Has(_) | Part::State("focus-within") => true,
            Part::Is(selectors) | Part::Not(selectors) => selectors.iter().any(Self::depends_on_later_nodes),
            _ => false,
        })
    }
    pub fn from_css(selector: &CssSelector<'_>) -> Result<Self, String> {
        let list = |selectors: &[CssSelector<'_>]| {
            selectors
                .iter()
                .map(Self::from_css)
                .collect::<Result<Vec<_>, _>>()
        };
        let attr =
            |name: String, operator: AttrSelectorOperator, value: String, insensitive: bool| {
                let op = match operator {
                    AttrSelectorOperator::Equal => "=",
                    AttrSelectorOperator::Includes => "~=",
                    AttrSelectorOperator::DashMatch => "|=",
                    AttrSelectorOperator::Prefix => "^=",
                    AttrSelectorOperator::Suffix => "$=",
                    AttrSelectorOperator::Substring => "*=",
                };
                Part::Attribute(name, Some((op.into(), value, insensitive)))
            };
        let mut parts = Vec::new();
        for component in selector.iter_raw_match_order() {
            let part = match component {
                Component::ExplicitUniversalType
                | Component::ExplicitAnyNamespace
                | Component::ExplicitNoNamespace => Part::Any,
                Component::Nth(c)=>Part::Position(Ordinal::new(c)?),
                Component::Root => Part::Root,
                Component::Scope => Part::Scope,
                Component::LocalName(name) => Part::Tag(name.lower_name.to_string()),
                Component::ID(id) => Part::Id(id.to_string()),
                Component::Class(class) => Part::Class(class.to_string()),
                Component::AttributeInNoNamespaceExists { local_name, .. } => {
                    Part::Attribute(local_name.to_string(), None)
                }
                Component::AttributeInNoNamespace {
                    local_name,
                    operator,
                    value,
                    case_sensitivity,
                    never_matches,
                } => {
                    if *never_matches {
                        return Err("selector:never-matches".into());
                    }
                    attr(
                        local_name.to_string(),
                        *operator,
                        value.to_string(),
                        case_sensitivity.to_unconditional(true).eq(b"A", b"a"),
                    )
                }
                Component::AttributeOther(attribute)
                    if attribute.namespace.is_none() && !attribute.never_matches =>
                {
                    match &attribute.operation {
                        ParsedAttrSelectorOperation::Exists => {
                            Part::Attribute(attribute.local_name.to_string(), None)
                        }
                        ParsedAttrSelectorOperation::WithValue {
                            operator,
                            case_sensitivity,
                            expected_value,
                        } => attr(
                            attribute.local_name.to_string(),
                            *operator,
                            expected_value.to_string(),
                            case_sensitivity.to_unconditional(true).eq(b"A", b"a"),
                        ),
                    }
                }
                Component::Is(selectors)
                | Component::Where(selectors)
                | Component::Any(_, selectors) => Part::Is(list(selectors)?),
                Component::Negation(selectors) => Part::Not(list(selectors)?),
                Component::Has(selectors) => {
                    let mut relative = list(selectors)?;
                    for selector in &mut relative {
                        // parcel_selectors anchors an explicit >/+ /~ to
                        // :scope, but leaves the implicit descendant unanchored.
                        if !matches!(selector.parts.last(), Some(Part::Scope)) {
                            selector.parts.extend([Part::Descendant, Part::Scope]);
                        }
                    }
                    Part::Has(relative)
                },
                Component::PseudoElement(pseudo) => Part::PseudoElement(match pseudo {
                    CssPseudoElement::Before => PseudoElement::Before,
                    CssPseudoElement::After => PseudoElement::After,
                    CssPseudoElement::Placeholder(_) => PseudoElement::Placeholder,
                    CssPseudoElement::Selection(_) => PseudoElement::Selection,
                    _ => return Err("selector:unsupported-pseudo-element".into()),
                }),
                Component::NonTSPseudoClass(pseudo) => Part::State(match pseudo {
                    PseudoClass::Hover => "hover",
                    PseudoClass::Active => "active",
                    PseudoClass::Focus => "focus",
                    PseudoClass::FocusVisible => "focus-visible",
                    PseudoClass::FocusWithin => "focus-within",
                    PseudoClass::Enabled => "enabled",
                    PseudoClass::Disabled => "disabled",
                    PseudoClass::Checked => "checked",
                    _ => {
                        return Err(format!(
                            "selector:{}",
                            selector
                                .to_css_string(PrinterOptions::default())
                                .unwrap_or_default()
                        ));
                    }
                }),
                Component::Combinator(combinator) => match combinator {
                    Combinator::Child => Part::Child,
                    Combinator::Descendant => Part::Descendant,
                    Combinator::NextSibling => Part::Adjacent,
                    Combinator::LaterSibling => Part::Sibling,
                    Combinator::PseudoElement => Part::OriginatingElement,
                    _ => return Err("selector:unsupported-combinator".into()),
                },
                _ => {
                    return Err(format!(
                        "selector:{}",
                        selector
                            .to_css_string(PrinterOptions::default())
                            .unwrap_or_default()
                    ));
                }
            };
            parts.push(part);
        }
        Ok(Self {
            parts,
            specificity: selector.specificity(),
        })
    }

    pub fn matches(&self, tree: &ElementTree, node: usize) -> bool {
        let generated = self.parts.iter().take_while(|p| !matches!(p, Part::OriginatingElement | Part::Child | Part::Descendant | Part::Adjacent | Part::Sibling))
            .any(|p| matches!(p, Part::PseudoElement(_)));
        if generated != tree.nodes[node].pseudo.is_some() { return false; }
        self.matches_from(tree, node, 0, None)==Hit::Yes
    }
    fn matches_from(
        &self,
        tree: &ElementTree,
        node: usize,
        start: usize,
        scope: Option<usize>,
    ) -> Hit {
        let element = &tree.nodes[node];
        let mut matching=Hit::Yes;
        if element.pseudo.is_some() && !self.parts.iter().skip(start)
            .take_while(|p| !matches!(p, Part::OriginatingElement | Part::Child | Part::Descendant | Part::Adjacent | Part::Sibling))
            .any(|p| matches!(p, Part::PseudoElement(_))) { return Hit::No; }
        for (index, part) in self.parts.iter().enumerate().skip(start) {
            let passes = match part {
                Part::Any => true,
                Part::Root => element.parent.is_none(),
                Part::Scope => scope == Some(node),
                Part::Tag(tag) => element.tag.eq_ignore_ascii_case(tag),
                Part::Id(id) => element.id == *id,
                Part::Class(class) => element.classes.contains(class),
                Part::Attribute(name, operation) => {
                    element
                        .attribute_value(name)
                        .is_some_and(|actual| match operation {
                            None => true,
                            Some((op, expected, insensitive)) => {
                                let (actual, expected) = if *insensitive {
                                    (actual.to_ascii_lowercase(), expected.to_ascii_lowercase())
                                } else {
                                    (actual.to_owned(), expected.clone())
                                };
                                match op.as_str() {
                                    "=" => actual == expected,
                                    "~=" => {
                                        actual.split_ascii_whitespace().any(|word| word == expected)
                                    }
                                    "|=" => {
                                        actual == expected
                                            || actual.starts_with(&format!("{expected}-"))
                                    }
                                    "^=" => !expected.is_empty() && actual.starts_with(&expected),
                                    "$=" => !expected.is_empty() && actual.ends_with(&expected),
                                    "*=" => !expected.is_empty() && actual.contains(&expected),
                                    _ => false,
                                }
                            }
                        })
                }
                Part::Position(n)=>{matching=matching.and(n.test(element));matching!=Hit::No},
                Part::Is(v)|Part::Not(v)=>{
                    let found=Hit::any(v.iter().map(|s|s.matches_from(tree,node,0,scope)));
                    matching=matching.and(if matches!(part,Part::Not(_)){found.not()}else{found});matching!=Hit::No
                }
                Part::Has(v)=>{
                    let found=Hit::any((0..tree.nodes.len()).filter(|&i|tree.nodes[i].pseudo.is_none()).map(|i|Hit::any(v.iter().map(|s|s.matches_from(tree,i,0,Some(node))))));
                    matching=matching.and(found);matching!=Hit::No
                }
                Part::PseudoElement(kind)=>element.pseudo==Some(*kind),
                Part::OriginatingElement=>return matching.and(element.parent.filter(|&p|element.pseudo.is_some() && tree.nodes[p].pseudo.is_none()).map_or(Hit::No,|p|self.matches_from(tree,p,index+1,scope))),
                Part::State(state) => match *state {
                    "hover" => element.state.hover,
                    "active" => element.state.active,
                    "focus" => element.state.focus,
                    "focus-visible" => element.state.focus_visible,
                    "disabled" => element.state.disabled,
                    "enabled" => {
                        matches!(
                            element.tag.as_str(),
                            "button" | "input" | "select" | "textarea" | "option"
                        ) && !element.state.disabled
                    }
                    "checked" => element.state.checked,
                    "focus-within" => element.state.focus_within || tree
                        .nodes
                        .iter()
                        .enumerate()
                        .any(|(i, e)| (e.state.focus || e.state.focus_within) && is_descendant(tree, i, node)),
                    _ => false,
                },
                Part::Child=>return matching.and(element.parent.map_or(Hit::No,|p|self.matches_from(tree,p,index+1,scope))),
                Part::Descendant=>return matching.and(Hit::any(std::iter::successors(element.parent,|&p|tree.nodes[p].parent).map(|p|self.matches_from(tree,p,index+1,scope)))),
                Part::Adjacent=>return matching.and(tree.siblings_before(node).next().map_or(Hit::No,|p|self.matches_from(tree,p,index+1,scope))),
                Part::Sibling=>return matching.and(Hit::any(tree.siblings_before(node).map(|p|self.matches_from(tree,p,index+1,scope)))),
            };
            if !passes {
                return Hit::No;
            }
        }
        matching
    }
}

fn is_descendant(tree: &ElementTree, mut child: usize, parent: usize) -> bool {
    loop {
        if child == parent {
            return true;
        }
        let Some(next) = tree.nodes[child].parent else {
            return false;
        };
        child = next;
    }
}

#[cfg(test)]
mod pseudo_tests {
    use super::*;
    use crate::native_style::NativeStylesheet;
    use indexmap::IndexMap;
    fn computed(css: &str, tree: &ElementTree, node: usize) -> super::super::ComputedStyle {
        let sheet=NativeStylesheet::parse(css).unwrap();
        assert!(!sheet.unsupported.iter().any(|s|s.starts_with("selector:")),"{:?}",sheet.unsupported);
        sheet.compute(tree,node,&IndexMap::new())
    }
    #[test]
    fn input_pseudo_colors_use_host_focus_variables_and_do_not_style_other_nodes() {
        let mut tree=ElementTree::default();
        let root=tree.push(Element::new("form",&["settings"]).inline("--hint","#13579b"),None);
        let input=tree.push(Element::new("input",&["search"]),Some(root));
        let hint=tree.push(Element::pseudo(PseudoElement::Placeholder).baseline("color","#888888"),Some(input));
        let selected=tree.push(Element::pseudo(PseudoElement::Selection).baseline("color","#222222"),Some(input));
        let css=".search::placeholder{color:var(--hint)}.search:focus::placeholder{color:#2468ac}.search::selection{color:#ffffff;background:#a12458}";
        assert_eq!(computed(css,&tree,hint).patch.color,super::super::Color::parse("#13579b"));
        assert_eq!(computed(css,&tree,selected).patch.background,super::super::Color::parse("#a12458"));
        assert_eq!(computed(css,&tree,input).patch.color,None);
        tree.nodes[input].state.focus=true;
        assert_eq!(computed(css,&tree,hint).patch.color,super::super::Color::parse("#2468ac"));
        assert_eq!(computed("input::placeholder{color:inherit} input{color:#123456}",&tree,hint).patch.color,super::super::Color::parse("#123456"));
    }
    #[test]
    fn has_implicit_descendant_excludes_self_and_unrelated_active_controls() {
        let mut tree = ElementTree::default();
        let root = tree.push(Element::new("html", &[]), None);
        let mut active = Element::new("button", &[]);
        active.state.active = true;
        let outer = tree.push(active.clone(), Some(root));
        let sibling = tree.push(active.clone(), Some(root));
        let css = "button:active:not(:has(button:active)){opacity:.8}";
        assert_eq!(computed(css, &tree, outer).patch.opacity, Some(0.8));
        let nested = tree.push(active, Some(outer));
        assert_eq!(computed(css, &tree, outer).patch.opacity, None);
        assert_eq!(computed(css, &tree, nested).patch.opacity, Some(0.8));
        assert_eq!(computed(css, &tree, sibling).patch.opacity, Some(0.8));
        assert_eq!(computed("button:has(+ button){color:red}", &tree, outer).patch.color,
            super::super::Color::parse("red"));
        assert_eq!(computed("button:has(> button){color:red}", &tree, sibling).patch.color, None);
    }
    #[test]
    fn titlebar_pseudo_state_uses_originating_button_and_inherits_variables() {
        let mut tree=ElementTree::default();
        let html=tree.push(Element::new("html",&[]),None);
        let bar=tree.push(Element::new("div",&["title-bar"]),Some(html));
        let mut host=Element::new("button",&["menu-btn"]);
        host.state=ElementState{hover:true,focus:true,focus_visible:true,active:true,..Default::default()};
        let button=tree.push(host,Some(bar));
        let before=tree.push(Element::pseudo(PseudoElement::Before),Some(button));
        let after=tree.push(Element::pseudo(PseudoElement::After),Some(button));
        let css=".title-bar{--ink:#123456}.menu-btn:hover::before{background:var(--ink)}.menu-btn:focus-visible::before{outline:2px solid red}.menu-btn:active::after{opacity:.7}";
        assert_eq!(computed(css,&tree,before).patch.background,super::super::Color::parse("#123456"));
        assert_eq!(computed(css,&tree,before).properties.get("outline-width").map(String::as_str),Some("2px"));
        assert_eq!(computed(css,&tree,after).patch.opacity,Some(0.7));
        assert_eq!(computed(css,&tree,button).patch.background,None);
        tree.nodes[button].state=Default::default();
        assert_eq!(computed(css,&tree,before).patch.background,None);
    }
    #[test]
    fn ordinal_matches_real_siblings_without_guessing_partial_projections() {
        let mut tree=ElementTree::default();
        let stage=tree.push(Element::new("section",&["stage"]),None);
        let seq:Vec<_>=["p","h1","p","div","p"].into_iter().enumerate().map(|(i,tag)|{
            if i==2 {tree.push(Element::pseudo(PseudoElement::Before),Some(stage));}
            tree.push(Element::new(tag,&["row"]),Some(stage))
        }).collect();
        let css=".stage > :nth-child(2n+1){--odd:y} .stage > :nth-child(-n+3){--first-three:y} .stage > :nth-last-child(2){--penultimate:y} p:nth-of-type(2){--mid-p:y} h1:only-of-type{--one-h:y} .row:not(:first-child){--not-first:y}";
        let sheet=NativeStylesheet::parse(css).unwrap();
        let vars=|t:&ElementTree,n|sheet.compute(t,n,&IndexMap::new()).variables;
        assert!(!vars(&tree,seq[1]).contains_key("--not-first"));
        tree.index_children(stage);
        for (i,&node) in seq.iter().enumerate(){let p=vars(&tree,node);
            for (key,want) in [("--odd",i%2==0),("--first-three",i<3),("--penultimate",i==3),("--mid-p",i==2),("--one-h",i==1),("--not-first",i>0)] {
                assert_eq!(p.contains_key(key),want,"{key} slot {i}");
            }
        }
        let mut projected=ElementTree::default();let p=projected.push(Element::new("section",&["stage"]),None);
        let n=projected.push(Element::new("p",&["row"]).sibling_position(407,408),Some(p));
        assert!(vars(&projected,n).contains_key("--penultimate"));assert!(vars(&projected,n).contains_key("--odd"));
        assert!(!vars(&projected,n).contains_key("--first-three"));
    }
    #[test]
    fn titlebar_pseudo_nodes_do_not_become_children_or_siblings_for_normal_selectors() {
        let mut tree=ElementTree::default();
        let html=tree.push(Element::new("html",&[]),None);
        let button=tree.push(Element::new("button",&["menu-btn"]),Some(html));
        let before=tree.push(Element::pseudo(PseudoElement::Before),Some(button));
        let icon=tree.push(Element::new("span",&["icon"]),Some(button));
        let after=tree.push(Element::pseudo(PseudoElement::After),Some(button));
        let sibling=tree.push(Element::new("span",&["label"]),Some(button));
        let css="button>*{color:red}.icon+.label{background:blue}.menu-btn::before{background:green}.menu-btn:has(> :not(.icon):not(.label)){opacity:.1}";
        assert_eq!(computed(css,&tree,before).properties.get("color"),None);
        assert_eq!(computed(css,&tree,after).properties.get("color"),None);
        assert_eq!(computed(css,&tree,icon).patch.color,super::super::Color::parse("red"));
        assert_eq!(computed(css,&tree,sibling).patch.background,super::super::Color::parse("blue"));
        assert_eq!(computed(css,&tree,button).patch.opacity,None);
    }
    #[test]
    fn titlebar_generated_box_preserves_empty_content_and_absolute_insets() {
        let mut tree=ElementTree::default();
        let html=tree.push(Element::new("html",&[]),None);
        let body=tree.push(Element::new("body",&[]),Some(html));
        let bar=tree.push(Element::new("div",&["title-bar"]).attribute("data-v-te-title-bar",""),Some(body));
        let button=tree.push(Element::new("button",&["menu-btn"]).attribute("data-v-te-title-bar",""),Some(bar));
        let before=tree.push(Element::pseudo(PseudoElement::Before),Some(button));
        let value=computed("",&tree,before);
        assert!(matches!(value.properties.get("content").map(String::as_str),Some("\"\""|"''")));
        assert_eq!(value.properties.get("position").map(String::as_str),Some("absolute"));
        assert_eq!(value.properties.get("left").map(String::as_str),Some("7px"));
        assert_eq!(value.properties.get("transition-duration").map(String::as_str),Some(".16s"));
        let hidden=computed(".menu-btn::before{content:none!important}",&tree,before);
        assert_eq!(hidden.properties.get("content").map(String::as_str),Some("none"));
    }
}
