//! Cascade known GPUI theme tokens on the document root. A component selector
//! must never leak its overrides onto the rest of the window.
use crate::{
    ThemeTone,
    tokens::{find_theme_token_by_css_var, normalize_theme_token_value},
};
use indexmap::IndexMap;
use lightningcss::{
    properties::{Property, custom::CustomPropertyName},
    rules::CssRule,
    stylesheet::{ParserFlags, ParserOptions, PrinterOptions, StyleSheet},
    traits::ToCss,
};

pub type Tokens = IndexMap<String, String>;
type Pair = (Tokens, Tokens);
type Winners = IndexMap<String, ((bool, u8, u8), String)>;

fn find_token_id_by_css_var(css_var: &str) -> Option<&'static str> {
    if let Some(def) = find_theme_token_by_css_var(css_var) {
        return Some(def.id);
    }
    match css_var {
        "--te-accent" => Some("color.primary.500"),
        "--te-accent-soft" => Some("surface.active"),
        "--te-player-bar-progress-track" => Some("playback.progress.track"),
        "--te-player-bar-progress-fill" => Some("playback.progress.fill"),
        "--te-player-bar-play-surface" => Some("playback.control.surface"),
        "--te-player-bar-play-hover-surface" => Some("playback.control.hoverSurface"),
        "--te-player-bar-play-text" => Some("playback.control.text"),
        "--te-player-bar-play-hover-text" => Some("playback.control.hoverText"),
        _ => None,
    }
}

/// Only authored styles enter the CSS parser: the generated token/layer sheet already
/// has a native representation. A project with no authored token declarations takes no worker.
pub fn authored_tokens(base: &str, draft: &str) -> Option<Pair> {
    if !base.contains("--te-") && !draft.contains("--te-") {
        return Some(Default::default());
    }
    static LAST: std::sync::Mutex<Option<(String, String, Pair)>> = std::sync::Mutex::new(None);
    if let Ok(guard) = LAST.lock()
        && let Some((b, d, t)) = guard.as_ref()
        && b == base
        && d == draft
    {
        return Some(t.clone());
    }
    let parsed = super::css::on_parser_worker(move || {
        let mut full = String::with_capacity(base.len() + draft.len() + 1);
        full.push_str(base);
        full.push('\n');
        full.push_str(draft);
        let mut flags = ParserFlags::empty();
        flags.insert(ParserFlags::NESTING);
        let options = ParserOptions {
            error_recovery: true,
            flags,
            ..ParserOptions::default()
        };
        let sheet = StyleSheet::parse(&full, options).ok()?;
        Some((
            root_tokens(&sheet, ThemeTone::PureWhite),
            root_tokens(&sheet, ThemeTone::Dark),
        ))
    })
    .ok()??;
    if let Ok(mut last) = LAST.lock() {
        *last = Some((base.to_owned(), draft.to_owned(), parsed.clone()));
    }
    Some(parsed)
}
fn root_tokens(sheet: &StyleSheet<'_>, tone: ThemeTone) -> Tokens {
    let mut winners: Winners = IndexMap::new();
    collect_rules(&sheet.rules.0, tone, &mut winners);
    winners.into_iter().map(|(k, (_, v))| (k, v)).collect()
}
fn collect_rules(rules: &[CssRule<'_>], tone: ThemeTone, winners: &mut Winners) {
    for rule in rules {
        match rule {
            CssRule::LayerBlock(layer) => collect_rules(&layer.rules.0, tone, winners),
            CssRule::Style(rule) => {
                let Some(spec) = rule
                    .selectors
                    .0
                    .iter()
                    .filter_map(|s| {
                        let selector = s.to_css_string(PrinterOptions::default()).ok()?;
                        root_specificity(&selector, tone)
                    })
                    .max()
                else {
                    continue;
                };
                for (important, list) in [
                    (false, &rule.declarations.declarations),
                    (true, &rule.declarations.important_declarations),
                ] {
                    for property in list {
                        let Property::Custom(custom) = property else {
                            continue;
                        };
                        let CustomPropertyName::Custom(name) = &custom.name else {
                            continue;
                        };
                        let Some(token_id) = find_token_id_by_css_var(name.as_ref()) else {
                            continue;
                        };
                        let Ok(raw_value) = property.value_to_css_string(PrinterOptions::default())
                        else {
                            continue;
                        };
                        let resolved = resolve_root_var_reference(&raw_value, winners);
                        let Some(value) = normalize_theme_token_value(token_id, &resolved) else {
                            continue;
                        };
                        let key = (important, spec.0, spec.1);
                        if winners.get(token_id).is_none_or(|entry| entry.0 <= key) {
                            winners.insert(token_id.into(), (key, value));
                        }
                    }
                }
            }
            _ => {}
        }
    }
}
fn resolve_root_var_reference<'a>(raw: &'a str, winners: &Winners) -> std::borrow::Cow<'a, str> {
    let trimmed = raw.trim();
    let Some(inner) = trimmed
        .strip_prefix("var(")
        .and_then(|rest| rest.strip_suffix(')'))
    else {
        return std::borrow::Cow::Borrowed(trimmed);
    };
    let (var_name, fallback) = match inner.split_once(',') {
        Some((name, fb)) => (name.trim(), Some(fb.trim())),
        None => (inner.trim(), None),
    };
    if let Some(target_id) = find_token_id_by_css_var(var_name)
        && let Some((_, winning_val)) = winners.get(target_id)
    {
        return std::borrow::Cow::Owned(winning_val.clone());
    }
    if let Some(fb) = fallback {
        return std::borrow::Cow::Borrowed(fb);
    }
    std::borrow::Cow::Borrowed(trimmed)
}
fn root_specificity(selector: &str, tone: ThemeTone) -> Option<(u8, u8)> {
    let (mut s, tag) = selector
        .strip_prefix("html")
        .map_or((selector, 0), |rest| (rest, 1));
    let mut classes = 0u8;
    let mut seen_root = false;
    let mut seen_theme = false;
    while !s.is_empty() {
        if !seen_root && let Some(rest) = s.strip_prefix(":root") {
            s = rest;
            classes += 1;
            seen_root = true;
            continue;
        }
        if !seen_theme && let Some(rest) = s.strip_prefix("[data-theme]") {
            s = rest;
            classes += 1;
            seen_theme = true;
            continue;
        }
        if !seen_theme && let Some(rest) = s.strip_prefix("[data-theme=") {
            let Some(end) = rest.find(']') else {
                return None;
            };
            let attr = rest[..end].trim_matches(['\'', '"']);
            let active = if tone == ThemeTone::Dark {
                "dark"
            } else {
                "pureWhite"
            };
            if attr != active {
                return None;
            }
            s = &rest[end + 1..];
            classes += 1;
            seen_theme = true;
            continue;
        }
        return None;
    }
    (classes + tag > 0).then_some((classes, tag))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_selectors_do_not_change_global_color_and_important_precedes_source_order() {
        let v = crate::get_theme_token_definition("color.primary.500")
            .unwrap()
            .css_variable;
        let css = format!(
            ":root {{{v}:#112233}} html[data-theme='dark']{{{v}:#334459!important}} .card,{bad}{{{v}:#000000!important}} :root{{{v}:#557798}}",
            bad = ".hero"
        );
        assert_eq!(
            authored_tokens("", &css).unwrap().0["color.primary.500"],
            "#557798"
        );
        assert_eq!(
            authored_tokens("", &css).unwrap().1["color.primary.500"],
            "#334459"
        );
    }

    #[test]
    fn maps_player_bar_and_accent_aliases_var_references_and_ignores_unmapped_rules() {
        let css = r#"
            @layer theme {
                :root {
                    --te-app-bg: #123456;
                    --te-player-bg: var(--te-app-bg);
                    --te-accent: #249678;
                    --te-player-bar-progress-track: #334555;
                    --te-player-bar-play-surface: #abcdef;
                }
            }
            [data-theme='dark']:root {
                --te-accent-soft: rgba(36, 150, 120, 0.25);
                --te-player-bar-play-text: #fefefe;
            }
            .appearance-view-angles {
                --te-editor-camera-surface: #ff00ff;
            }
            .unmapped-native-check {
                letter-spacing: 3px;
                --te-app-bg: #000000 !important;
            }
        "#;
        let (light, dark) = authored_tokens("", css).expect("parse authored tokens");
        assert_eq!(light["surface.app"], "#123456");
        assert_eq!(light["surface.player"], "#123456");
        assert_eq!(light["color.primary.500"], "#249678");
        assert_eq!(light["playback.progress.track"], "#334555");
        assert_eq!(light["playback.control.surface"], "#abcdef");
        assert!(!light.contains_key("surface.active"));

        assert_eq!(dark["surface.app"], "#123456");
        assert_eq!(dark["surface.active"], "#24967840");
        assert_eq!(dark["playback.control.text"], "#fefefe");
    }
}
