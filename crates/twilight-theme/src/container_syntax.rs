//! Keep the original Workshop's css-tree entry contract for container syntax
//! that Lightning CSS accepts more permissively. This does not replace parsing.
pub(crate) fn entry_errors(css: &str) -> Vec<(usize, &'static str)> {
    use lightningcss::{
        rules::CssRule,
        stylesheet::{ParserFlags, ParserOptions, StyleSheet},
        visitor::{Visit, VisitTypes, Visitor},
    };
    // Ask the parser where real at-rules occur. Arbitrary custom property token
    // streams, comments, selector text and strings never become fake at-rules.
    struct Check<'a> {
        css: &'a str,
        errors: Vec<(usize, &'static str)>,
    }
    impl<'i> Visitor<'i> for Check<'_> {
        type Error = std::convert::Infallible;
        fn visit_types(&self) -> VisitTypes {
            lightningcss::visit_types!(RULES)
        }
        fn visit_rule(&mut self, rule: &mut CssRule<'i>) -> Result<(), Self::Error> {
            if let CssRule::Container(container) = rule {
                let line_start = self
                    .css
                    .split_inclusive('\n')
                    .take(container.loc.line as usize)
                    .map(str::len)
                    .sum::<usize>();
                let mut column = 1u32;
                let mut start = line_start;
                for ch in self.css[line_start..].chars() {
                    if column >= container.loc.column {
                        break;
                    }
                    column += ch.len_utf16() as u32;
                    start += ch.len_utf8();
                }
                let bytes = self.css.as_bytes();
                let mut end = start;
                while end < bytes.len() && bytes[end] != b'{' && bytes[end] != b';' {
                    if !skip_literal(bytes, &mut end) {
                        end += 1;
                    }
                }
                inspect(&self.css[start..end], start, &mut self.errors);
                if let Some(message) = container.condition.as_ref().and_then(query_error) {
                    self.errors.push((start, message));
                }
            }
            rule.visit_children(self)
        }
    }
    let options = ParserOptions {
        flags: ParserFlags::NESTING,
        error_recovery: true,
        ..Default::default()
    };
    let Ok(mut sheet) = StyleSheet::parse(css, options) else {
        return Vec::new();
    };
    let mut check = Check {
        css,
        errors: Vec::new(),
    };
    let _ = sheet.visit(&mut check);
    check.errors
}
fn query_error(
    query: &lightningcss::rules::container::ContainerCondition<'_>,
) -> Option<&'static str> {
    use lightningcss::rules::container::{ContainerCondition as C, StyleQuery as S};
    fn style_error(query: &S<'_>) -> Option<&'static str> {
        match query {
            S::Property(_) => Some("Colon is expected"),
            S::Not(q) => style_error(q),
            S::Operation { conditions, .. } => conditions.iter().find_map(style_error),
            _ => None,
        }
    }
    match query {
        C::ScrollState(_) => Some("Unknown feature scroll-state()"),
        C::Unknown(_) => Some("Unknown container query feature"),
        C::Not(q) => query_error(q),
        C::Operation { conditions, .. } => conditions.iter().find_map(query_error),
        C::Style(s) => style_error(s),
        _ => None,
    }
}
fn skip_literal(bytes: &[u8], i: &mut usize) -> bool {
    if bytes.get(*i..*i + 2) == Some(b"/*") {
        *i += 2;
        while *i + 1 < bytes.len() && bytes.get(*i..*i + 2) != Some(b"*/") {
            *i += 1;
        }
        *i = (*i + 2).min(bytes.len());
        return true;
    }
    if matches!(bytes.get(*i), Some(b'\'' | b'"')) {
        let quote = bytes[*i];
        *i += 1;
        while *i < bytes.len() {
            let c = bytes[*i];
            *i += 1;
            if c == b'\\' {
                *i = (*i + 1).min(bytes.len());
            } else if c == quote {
                break;
            }
        }
        return true;
    }
    false
}
fn significant(bytes: &[u8], mut i: usize) -> usize {
    loop {
        while bytes.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        if bytes.get(i..i + 2) == Some(b"/*") {
            skip_literal(bytes, &mut i);
        } else {
            return i;
        }
    }
}
fn inspect(prelude: &str, offset: usize, errors: &mut Vec<(usize, &'static str)>) {
    let bytes = prelude.as_bytes();
    let mut i = 0;
    let mut depth: usize = 0;
    while i < bytes.len() {
        if skip_literal(bytes, &mut i) {
            continue;
        }
        match bytes[i] {
            b'(' => {
                if depth == 0 {
                    let mut start = i;
                    while start > 0
                        && (bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'-')
                    {
                        start -= 1;
                    }
                    let name = &prelude[start..i];
                    if name.is_empty() {
                        if bytes.get(significant(bytes, i + 1)) == Some(&b'(') {
                            errors.push((
                                offset + i + 1,
                                "Number, dimension, ratio or identifier is expected",
                            ));
                        }
                    }
                }
                depth += 1;
            }
            b')' => {
                depth = depth.saturating_sub(1);
            }
            _ => {}
        }
        i += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::entry_errors;
    #[test]
    fn measured_original_rejections_stay_rejected() {
        for query in [
            "((width < 800px) or (width > 1200px))",
            "( /*comment*/ (min-width:500px) and (max-width:1000px))",
            "style(--a)",
            "scroll-state(stuck:top)",
        ] {
            assert!(
                !entry_errors(&format!(
                    "@container dashboard {query}{{.card{{color:red}}}}"
                ))
                .is_empty(),
                "{query}"
            );
        }
    }
    #[test]
    fn accepted_conditions_and_quoted_text_do_not_get_false_errors() {
        for query in [
            "(width < 800px) or (width > 1200px)",
            "not (width > 1200px)",
            "(min-width:500px) and (max-width:1000px)",
            "(500px < width < 1000px)",
            "style(--a:expanded)",
            "style(--a:'((')",
            "(width:calc(100px + 20px))",
        ] {
            assert!(
                entry_errors(&format!(
                    "@container dashboard {query}{{.card{{color:red}}}}"
                ))
                .is_empty(),
                "{query}"
            );
        }
        assert!(
            entry_errors("/* @container ((width>1px)){} */ .a{--v:'@container style(--a){}'}")
                .is_empty()
        );
        assert!(
            entry_errors(".a{--q:@container style(--a);--r:@container ((width > 2px));color:red}")
                .is_empty()
        );
        assert!(entry_errors(".a{--q:{ @container style(--a){} };color:red}").is_empty());
    }
}
