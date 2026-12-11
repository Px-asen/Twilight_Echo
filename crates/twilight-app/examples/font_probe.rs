//! Verifies the native bundled face names and weight resolution without a window.
fn main() {
    gpui_platform::application().run(|cx| {
        twilight_app::fonts::register_bundled_fonts(cx).unwrap();
        let families = cx.text_system().all_font_names();
        assert!(families.iter().any(|name| name == "Inter"));
        assert!(families.iter().any(|name| name == "MiSans"));
        println!(
            "{:?}",
            cx.text_system()
                .all_font_names()
                .into_iter()
                .filter(|n| n.contains("Inter") || n.contains("MiSans"))
                .collect::<Vec<_>>()
        );
        for weight in [400.0, 500.0, 600.0, 650.0, 700.0, 800.0, 850.0, 900.0] {
            let font = gpui::Font {
                family: "Inter".into(),
                weight: gpui::FontWeight(weight),
                fallbacks: Some(gpui::FontFallbacks::from_fonts(vec!["MiSans".into()])),
                ..Default::default()
            };
            let id = cx.text_system().resolve_font(&font);
            assert_eq!(
                cx.text_system().get_font_for_id(id).as_ref(),
                Some(&font),
                "bundled face fell back at weight {weight}"
            );
            println!("{weight}: {:?}", cx.text_system().get_font_for_id(id));
        }
        let text_system = gpui::WindowTextSystem::new(cx.text_system().clone());
        let measure = |features: gpui::FontFeatures| {
            let font = gpui::Font {
                family: "Inter".into(),
                weight: gpui::FontWeight::MEDIUM,
                features,
                ..Default::default()
            };
            text_system.shape_line(
                "WWWWWW".into(), gpui::px(14.),
                &[gpui::TextRun { len: 6, font, color: gpui::black(),
                    background_color: None, underline: None, strikethrough: None }], None,
            ).width.as_f32()
        };
        let on = measure(gpui::FontFeatures(std::sync::Arc::new(vec![("kern".into(), 1)])));
        let off = measure(gpui::FontFeatures(std::sync::Arc::new(vec![("kern".into(), 0)])));
        let default = measure(gpui::FontFeatures::default());
        println!("Inter 14px 500 WWWWWW: default={default}, kern=1 {on}, kern=0 {off}");
        assert!((default - 85.89583587646484).abs() < 0.01, "default kerning differs from original Chromium");
        assert_eq!(default, on);
        assert!((off - 84.25).abs() < 0.01, "explicit kern=0 differs from original Chromium");

        // The home page prints every figure in this face; both weights must resolve to
        // themselves, and tabular figures must keep changing values the same width.
        for weight in [gpui::FontWeight::MEDIUM, gpui::FontWeight::BOLD] {
            let font = gpui::Font {
                family: "Twilight Poster Grotesk".into(),
                weight,
                ..Default::default()
            };
            let id = cx.text_system().resolve_font(&font);
            assert_eq!(
                cx.text_system().get_font_for_id(id).as_ref(),
                Some(&font),
                "poster figures fell back at weight {weight:?}"
            );
        }
        let figures = |text: &'static str, tnum: bool| {
            let features = if tnum {
                gpui::FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)]))
            } else {
                gpui::FontFeatures::default()
            };
            let font = gpui::Font {
                family: "Twilight Poster Grotesk".into(),
                weight: gpui::FontWeight::BOLD,
                features,
                ..Default::default()
            };
            text_system.shape_line(
                text.into(), gpui::px(40.),
                &[gpui::TextRun { len: text.len(), font, color: gpui::black(),
                    background_color: None, underline: None, strikethrough: None }], None,
            ).width.as_f32()
        };
        let (ones, zeros) = (figures("1111", true), figures("0000", true));
        println!("Poster Grotesk 40px 700 tnum: 1111={ones}, 0000={zeros}, proportional 1111={}", figures("1111", false));
        assert!((ones - zeros).abs() < 0.01, "tabular figures are not tabular");
        cx.quit();
    });
}
