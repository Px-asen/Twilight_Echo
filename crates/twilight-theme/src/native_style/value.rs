use indexmap::IndexMap;
use lightningcss::{
    properties::{
        Property,
        custom::{CustomProperty, CustomPropertyName, TokenList, TokenOrValue, UnresolvedColor},
    },
    stylesheet::PrinterOptions,
};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn without_substitution_boundaries(value: &str) -> std::borrow::Cow<'_, str> {
    if !value.contains("/**/") {
        return std::borrow::Cow::Borrowed(value);
    }
    let mut result = String::with_capacity(value.len());
    let mut rest = value;
    let mut quote = None;
    let mut escaped = false;
    while let Some(ch) = rest.chars().next() {
        if quote.is_none() && !escaped && rest.starts_with("/**/") {
            result.push(' ');
            rest = &rest[4..];
            continue;
        }
        result.push(ch);
        rest = &rest[ch.len_utf8()..];
        if escaped {
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if quote == Some(ch) {
            quote = None;
        } else if quote.is_none() && matches!(ch, '\'' | '"') {
            quote = Some(ch);
        }
    }
    std::borrow::Cow::Owned(result)
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Part {
    Text(String),
    Variable(String, Option<Expression>),
    Function(String, Expression),
}
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Expression(Vec<Part>);

impl Expression {
    pub fn from_property(property: &Property<'_>) -> Self {
        match property {
            Property::Custom(custom) => Self::from_tokens(&custom.value),
            Property::Unparsed(unparsed) => Self::from_tokens(&unparsed.value),
            _ => Self(vec![Part::Text(
                property
                    .value_to_css_string(PrinterOptions::default())
                    .unwrap_or_default(),
            )]),
        }
    }
    fn from_tokens(tokens: &TokenList<'_>) -> Self {
        Self(
            tokens
                .0
                .iter()
                .map(|token| match token {
                    TokenOrValue::Var(var) => Part::Variable(
                        var.name.ident.0.to_string(),
                        var.fallback.as_ref().map(Self::from_tokens),
                    ),
                    TokenOrValue::Function(function) => Part::Function(
                        function.name.to_string(),
                        Self::from_tokens(&function.arguments),
                    ),
                    TokenOrValue::UnresolvedColor(color) => match color {
                        UnresolvedColor::RGB { r, g, b, alpha } => Part::Function(
                            "rgb".into(),
                            Self(vec![
                                Part::Text(format!("{r} {g} {b} / ")),
                                Part::Function("".into(), Self::from_tokens(alpha)),
                            ]),
                        ),
                        UnresolvedColor::HSL { h, s, l, alpha } => Part::Function(
                            "hsl".into(),
                            Self(vec![
                                Part::Text(format!("{h} {s}% {l}% / ")),
                                Part::Function("".into(), Self::from_tokens(alpha)),
                            ]),
                        ),
                        UnresolvedColor::LightDark { light, dark } => Part::Function(
                            "light-dark".into(),
                            Self(vec![
                                Part::Function("".into(), Self::from_tokens(light)),
                                Part::Text(",".into()),
                                Part::Function("".into(), Self::from_tokens(dark)),
                            ]),
                        ),
                    },
                    other => {
                        let property = Property::Custom(CustomProperty {
                            name: CustomPropertyName::Custom(
                                lightningcss::values::ident::DashedIdent("--native-value".into()),
                            ),
                            value: TokenList(vec![other.clone()]),
                        });
                        Part::Text(
                            property
                                .value_to_css_string(PrinterOptions::default())
                                .unwrap_or_default(),
                        )
                    }
                })
                .collect(),
        )
    }
    fn keyword(&self) -> Option<&str> {
        match self.0.as_slice() {
            [Part::Text(value)] => Some(value.trim()),
            _ => None,
        }
    }
    fn references(&self, names: &mut BTreeSet<String>) {
        for part in &self.0 {
            match part {
                Part::Variable(name, fallback) => {
                    names.insert(name.clone());
                    if let Some(fallback) = fallback {
                        fallback.references(names);
                    }
                }
                Part::Function(_, expression) => expression.references(names),
                Part::Text(_) => {}
            }
        }
    }
    pub fn has_variables(&self) -> bool {
        let mut names = BTreeSet::new();
        self.references(&mut names);
        !names.is_empty()
    }
    pub fn references_any(&self, names: &BTreeSet<String>) -> bool {
        self.0.iter().any(|part| match part {
            Part::Variable(name, fallback) => names.contains(name)
                || fallback.as_ref().is_some_and(|value| value.references_any(names)),
            Part::Function(_, value) => value.references_any(names),
            Part::Text(_) => false,
        })
    }
    pub fn inherits_value(&self) -> bool {
        matches!(self.keyword(), Some("inherit" | "unset"))
    }
}

pub(super) struct Variables<'a> {
    inherited: &'a IndexMap<String, String>,
    declarations: IndexMap<String, Expression>,
    cycles: BTreeSet<String>,
    stack: Vec<String>,
    memo: BTreeMap<String, Option<String>>,
}
impl<'a> Variables<'a> {
    pub fn new(
        inherited: &'a IndexMap<String, String>,
        declarations: IndexMap<String, Expression>,
    ) -> Self {
        Self {
            inherited,
            declarations,
            cycles: BTreeSet::new(),
            stack: Vec::new(),
            memo: BTreeMap::new(),
        }
    }

    pub fn all(&mut self) -> IndexMap<String, String> {
        let mut result = self.inherited.clone();
        for name in self.declarations.keys().cloned().collect::<Vec<_>>() {
            match self.variable(&name) {
                Some(value) => {
                    result.insert(name, value);
                }
                None => {
                    result.shift_remove(&name);
                }
            }
        }
        result
    }

    fn variable(&mut self, name: &str) -> Option<String> {
        if let Some(index) = self.stack.iter().position(|item| item == name) {
            self.cycles.extend(self.stack[index..].iter().cloned());
            return None;
        }
        if let Some(value) = self.memo.get(name) {
            return value.clone();
        }
        if self.cycles.contains(name) {
            return None;
        }
        let Some(expression) = self.declarations.get(name).cloned() else {
            return self.inherited.get(name).cloned();
        };
        self.stack.push(name.into());
        let mut result = match expression.keyword() {
            Some("initial") => None,
            Some("inherit" | "unset") => self.inherited.get(name).cloned(),
            _ => self.resolve(&expression),
        };
        self.stack.pop();
        if self.cycles.contains(name) {
            result = None;
        }
        self.memo.insert(name.to_owned(), result.clone());
        result
    }

    pub fn resolve(&mut self, expression: &Expression) -> Option<String> {
        let mut result = String::new();
        for part in &expression.0 {
            match part {
                Part::Text(value) => result.push_str(value),
                Part::Function(name, args) => {
                    let value = self.resolve(args)?;
                    if name.is_empty() {
                        result.push_str(&value);
                    } else {
                        result.push_str(name);
                        result.push('(');
                        result.push_str(&value);
                        result.push(')');
                    }
                }
                Part::Variable(name, fallback) => {
                    let value = self
                        .variable(name)
                        .or_else(|| fallback.as_ref().and_then(|v| self.resolve(v)))?;
                    // Keep token boundaries: var(--n)px with --n:10 is two tokens,
                    // not a newly manufactured 10px dimension.
                    result.push_str("/**/");
                    result.push_str(&value);
                    result.push_str("/**/");
                }
            }
        }
        Some(result)
    }
}
