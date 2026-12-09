//! CSS font features share one shaping list; low-level settings override variants.
use indexmap::IndexMap;
use lightningcss::{
    properties::{
        Property, PropertyId,
        custom::{Token, TokenOrValue},
    },
    stylesheet::ParserOptions,
};

fn tokens(value: &str) -> Option<Vec<TokenOrValue<'_>>> {
    let Property::Custom(property) = Property::parse_string(
        PropertyId::from("--native-font-features"),
        value,
        ParserOptions::default(),
    )
    .ok()?
    else {
        return None;
    };
    Some(
        property
            .value
            .0
            .into_iter()
            .filter(|token| {
                !matches!(
                    token,
                    TokenOrValue::Token(Token::WhiteSpace(_) | Token::Comment(_))
                )
            })
            .collect(),
    )
}

#[derive(Clone,Debug,PartialEq,Eq)]
pub struct FontFamilyEntry { pub name:String, pub generic:bool }

pub(super) fn families(value:&str)->Option<Vec<FontFamilyEntry>> {
    if !matches!(Property::parse_string(PropertyId::from("font-family"),value,ParserOptions::default()).ok()?,Property::FontFamily(_)) {return None;}
    let tokens=tokens(value)?;
    tokens.split(|t|matches!(t,TokenOrValue::Token(Token::Comma))).map(|part| {
        match part {
            [TokenOrValue::Token(Token::String(name))]=>Some(FontFamilyEntry{name:name.to_string(),generic:false}),
            _=>{
                let words=part.iter().map(|t|if let TokenOrValue::Token(Token::Ident(name))=t{Some(name.to_string())}else{None}).collect::<Option<Vec<_>>>()?;
                if words.is_empty(){return None;}
                let name=words.join(" ");
                let generic=words.len()==1 && matches!(name.to_ascii_lowercase().as_str(),"serif"|"sans-serif"|"monospace"|"system-ui"|"ui-serif"|"ui-sans-serif"|"ui-monospace"|"ui-rounded"|"cursive"|"fantasy"|"emoji"|"math"|"fangsong");
                Some(FontFamilyEntry{name:if generic{name.to_ascii_lowercase()}else{name},generic})
            }
        }
    }).collect()
}

pub(super) fn numeric(value: &str) -> Option<Vec<(String, u32)>> {
    let tokens = tokens(value)?;
    if tokens.len() == 1
        && matches!(&tokens[0], TokenOrValue::Token(Token::Ident(s)) if s.eq_ignore_ascii_case("normal"))
    {
        return Some(Vec::new());
    }
    let mut seen = [false; 5];
    let mut features = Vec::new();
    for token in tokens {
        let TokenOrValue::Token(Token::Ident(name)) = token else {
            return None;
        };
        let (group, tag) = match name.to_ascii_lowercase().as_str() {
            "lining-nums" => (0, "lnum"),
            "oldstyle-nums" => (0, "onum"),
            "proportional-nums" => (1, "pnum"),
            "tabular-nums" => (1, "tnum"),
            "diagonal-fractions" => (2, "frac"),
            "stacked-fractions" => (2, "afrc"),
            "ordinal" => (3, "ordn"),
            "slashed-zero" => (4, "zero"),
            _ => return None,
        };
        if seen[group] {
            return None;
        }
        seen[group] = true;
        features.push((tag.into(), 1));
    }
    (!features.is_empty()).then_some(features)
}

pub(super) fn settings(value: &str) -> Option<Vec<(String, u32)>> {
    let tokens = tokens(value)?;
    if tokens.len() == 1
        && matches!(&tokens[0], TokenOrValue::Token(Token::Ident(s)) if s.eq_ignore_ascii_case("normal"))
    {
        return Some(Vec::new());
    }
    let mut features = IndexMap::new();
    for part in tokens.split(|t| matches!(t, TokenOrValue::Token(Token::Comma))) {
        let Some(TokenOrValue::Token(Token::String(tag))) = part.first() else {
            return None;
        };
        if tag.len() != 4 || !tag.bytes().all(|c| (0x20..=0x7e).contains(&c)) {
            return None;
        }
        let enabled = match &part[1..] {
            [] => 1,
            [TokenOrValue::Token(Token::Ident(v))] if v.eq_ignore_ascii_case("on") => 1,
            [TokenOrValue::Token(Token::Ident(v))] if v.eq_ignore_ascii_case("off") => 0,
            [
                TokenOrValue::Token(Token::Number {
                    int_value: Some(v), ..
                }),
            ] if *v >= 0 => *v as u32,
            _ => return None,
        };
        features.insert(tag.to_string(), enabled);
    }
    (!features.is_empty()).then(|| features.into_iter().collect())
}

pub(super) fn features(values: &IndexMap<String, String>) -> Option<Vec<(String, u32)>> {
    let kerning = values.get("font-kerning");
    let variants = values.get("font-variant-numeric");
    let explicit = values.get("font-feature-settings");
    if kerning.is_none() && variants.is_none() && explicit.is_none() {
        return None;
    }
    let mut result = IndexMap::new();
    if let Some(value) = kerning {
        let enabled = match value.as_str() {
            "auto" | "normal" => 1,
            "none" => 0,
            _ => return None,
        };
        result.insert("kern".into(), enabled);
    }
    if let Some(v) = variants {
        result.extend(numeric(v)?);
    }
    if let Some(v) = explicit {
        result.extend(settings(v)?);
    }
    Some(result.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native_style::{Element, ElementTree, NativeStylesheet};

    #[test]
    fn kerning_inherits_resets_and_yields_to_explicit_feature_settings() {
        let sheet=NativeStylesheet::parse(".parent{font-kerning:none}.normal{font-kerning:normal}.initial{font-kerning:initial}.override{font-feature-settings:'kern' 1}.invalid{font-kerning:normal;font-kerning:invalid}@supports(font-kerning:none){.supported{color:red}}@supports(font-kerning:invalid){.supported{color:blue}}").unwrap();
        let mut tree=ElementTree::default();
        let parent=tree.push(Element::new("div", &["parent"]),None);
        for (class, expected) in [("child",0),("normal",1),("initial",1),("override",1),("invalid",1)] {
            let child=tree.push(Element::new("span", &[class]),Some(parent));
            assert_eq!(sheet.compute(&tree,child,&IndexMap::new()).patch.font_features,Some(vec![("kern".into(),expected)]),"{class}");
        }
        let baseline=tree.push(Element::new("span", &[]).baseline("font-kerning","auto"),Some(parent));
        assert_eq!(sheet.compute(&tree,baseline,&IndexMap::new()).patch.font_features,Some(vec![("kern".into(),1)]));
        let supported=tree.push(Element::new("span", &["supported"]),None);
        assert_eq!(sheet.compute(&tree,supported,&IndexMap::new()).patch.color,Some(crate::native_style::Color::Rgba([255,0,0,255])));
    }

    #[test]
    fn font_stacks_decode_strings_without_confusing_named_and_generic_families() {
        let stack=families(r#""Font, Name", "\43ourier New", ui-monospace, "serif""#).unwrap();
        assert_eq!(stack.iter().map(|f|(f.name.as_str(),f.generic)).collect::<Vec<_>>(),vec![("Font, Name",false),("Courier New",false),("ui-monospace",true),("serif",false)]);
        assert!(families("Arial,").is_none());
        let sheet=NativeStylesheet::parse(".parent{font-family:'Courier New',serif;font-style:italic}.reset{font-family:initial;font-style:normal}@supports(font-family:'Courier New'){.child{color:red}}").unwrap();
        let mut tree=ElementTree::default();let parent=tree.push(Element::new("div", &["parent"]),None);
        let child=tree.push(Element::new("span", &["child"]),Some(parent));let reset=tree.push(Element::new("span", &["reset"]),Some(parent));
        let baseline=tree.push(Element::new("span",&[]).baseline("font-family","Arial").baseline("font-style","normal"),Some(parent));
        let baseline=sheet.compute(&tree,baseline,&IndexMap::new());
        assert_eq!(baseline.patch.font_family.as_ref().unwrap()[0].name,"Arial");
        assert_eq!(baseline.patch.font_style.as_deref(),Some("normal"));
        let style=sheet.compute(&tree,child,&IndexMap::new());
        assert_eq!(style.patch.font_style.as_deref(),Some("italic"));
        assert_eq!(style.patch.font_family.as_ref().unwrap()[0].name,"Courier New");
        assert_eq!(style.patch.color,Some(crate::native_style::Color::Rgba([255,0,0,255])));
        let reset=sheet.compute(&tree,reset,&IndexMap::new());
        assert_eq!(reset.patch.font_style.as_deref(),Some("normal"));
        assert_eq!(reset.patch.font_family.as_ref().unwrap()[0],FontFamilyEntry{name:"serif".into(),generic:true});
    }

    #[test]
    fn numeric_features_keep_cascade_inheritance_and_low_level_precedence() {
        let sheet = NativeStylesheet::parse(".parent{font-variant-numeric:tabular-nums slashed-zero;font-feature-settings:'tnum' off,'ss01' 2}.child{font-variant-numeric:oldstyle-nums ordinal}.reset{font-variant-numeric:initial;font-feature-settings:normal}").unwrap();
        assert!(sheet.unsupported.is_empty(), "{:?}", sheet.unsupported);
        let mut tree = ElementTree::default();
        let parent = tree.push(Element::new("div", &["parent"]), None);
        let child = tree.push(Element::new("span", &["child"]), Some(parent));
        let reset = tree.push(Element::new("span", &["reset"]), Some(parent));
        let compute = |id| {
            sheet
                .compute(&tree, id, &IndexMap::new())
                .patch
                .font_features
                .unwrap()
                .into_iter()
                .collect::<IndexMap<_, _>>()
        };
        assert_eq!(
            compute(parent),
            IndexMap::from([("tnum".into(), 0), ("zero".into(), 1), ("ss01".into(), 2)])
        );
        assert_eq!(
            compute(child),
            IndexMap::from([
                ("onum".into(), 1),
                ("ordn".into(), 1),
                ("tnum".into(), 0),
                ("ss01".into(), 2)
            ])
        );
        assert!(compute(reset).is_empty());
    }

    #[test]
    fn feature_tokens_decode_css_strings_and_reject_invalid_declarations() {
        assert_eq!(
            settings(r#""\74num" on, "ss01" 2, "tnum" off"#),
            Some(vec![("tnum".into(), 0), ("ss01".into(), 2)])
        );
        for value in [
            "'abc'",
            "'tnum' -1",
            "'tnum' 1.5",
            "'tnum',",
            "normal, 'tnum'",
            "'字体'",
            "'tnum' 1 2",
        ] {
            assert!(settings(value).is_none(), "{value}");
        }
        for value in [
            "normal tabular-nums",
            "tabular-nums proportional-nums",
            "ordinal ordinal",
            "unknown",
        ] {
            assert!(numeric(value).is_none(), "{value}");
        }
        let sheet = NativeStylesheet::parse("span{font-feature-settings:'ss01' 2;font-feature-settings:'ss01' -1;font-variant-numeric:tabular-nums;font-variant-numeric:tabular-nums proportional-nums}").unwrap();
        let mut tree = ElementTree::default();
        let node = tree.push(Element::new("span", &[]), None);
        assert_eq!(
            sheet
                .compute(&tree, node, &IndexMap::new())
                .patch
                .font_features,
            Some(vec![("tnum".into(), 1), ("ss01".into(), 2)])
        );
    }

    #[test]
    fn author_feature_settings_keep_the_other_baseline_longhand() {
        let sheet = NativeStylesheet::parse("span{font-feature-settings:'ss01' 2}").unwrap();
        let mut tree = ElementTree::default();
        let node = tree.push(
            Element::new("span", &[]).baseline("font-variant-numeric", "tabular-nums"),
            None,
        );
        assert_eq!(
            sheet
                .compute(&tree, node, &IndexMap::new())
                .patch
                .font_features,
            Some(vec![("tnum".into(), 1), ("ss01".into(), 2)])
        );
    }

    #[test]
    fn mapped_typography_support_queries_follow_the_value_parser() {
        let sheet = NativeStylesheet::parse("@supports (font-variant-numeric:tabular-nums) and (font-feature-settings:'ss01' 1) and (caret-color:currentColor){span{color:red}}@supports (font-variant-numeric:unknown){span{color:blue}}@supports (font-feature-settings:'too-long'){span{color:green}}").unwrap();
        let mut tree = ElementTree::default();
        let node = tree.push(Element::new("span", &[]), None);
        assert_eq!(
            sheet.compute(&tree, node, &IndexMap::new()).patch.color,
            Some(crate::native_style::Color::Rgba([255, 0, 0, 255]))
        );
    }
}
