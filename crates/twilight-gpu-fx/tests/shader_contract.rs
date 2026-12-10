//! Validate the shipped shader variants and their shared Rust record layout.

fn validate(source: &str, capabilities: naga::valid::Capabilities) -> naga::Module {
    let module = naga::front::wgsl::parse_str(source).expect("shader should parse");
    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), capabilities)
        .validate(&module)
        .expect("shader should validate");
    module
}

#[test]
fn shipped_shader_variants_and_polychrome_abi_are_valid() {
    let shared = include_str!("../../../patches/gpui-0.3.0/gpui_renderer_wgpu/src/shaders.wgsl");
    let storage =
        include_str!("../../../patches/gpui-0.3.0/gpui_renderer_wgpu/src/shaders_storage.wgsl");
    let webgl = include_str!("../../../patches/gpui-0.3.0/gpui_renderer_wgpu/src/shaders_webgl.wgsl");
    let subpixel =
        include_str!("../../../patches/gpui-0.3.0/gpui_renderer_wgpu/src/shaders_subpixel.wgsl");
    for (source, capabilities) in [
        (
            format!("{shared}{storage}"),
            naga::valid::Capabilities::empty(),
        ),
        (
            format!("{shared}{webgl}"),
            naga::valid::Capabilities::empty(),
        ),
        (
            format!("enable dual_source_blending;\n{shared}{storage}{subpixel}"),
            naga::valid::Capabilities::DUAL_SOURCE_BLENDING,
        ),
    ] {
        let module = validate(&source, capabilities);
        let shader_type = module
            .types
            .iter()
            .map(|(_, ty)| ty)
            .find(|ty| ty.name.as_deref() == Some("PolychromeSprite"))
            .unwrap();
        let naga::TypeInner::Struct { members, span } = &shader_type.inner else {
            panic!("sprite must remain a struct")
        };
        assert_eq!(
            *span as usize,
            std::mem::size_of::<gpui::PolychromeSprite>()
        );
        assert_eq!(
            members
                .iter()
                .find(|m| m.name.as_deref() == Some("texture_coordinates"))
                .unwrap()
                .offset as usize,
            std::mem::offset_of!(gpui::PolychromeSprite, texture_coordinates)
        );
        assert_eq!(
            members.last().unwrap().offset as usize,
            std::mem::offset_of!(gpui::PolychromeSprite, corner_bounds)
        );
    }
    let sprite_loader = webgl.split("fn load_poly_sprite").nth(1).unwrap();
    assert!(sprite_loader.contains(&format!(
        "instance_id * {}u",
        std::mem::size_of::<gpui::PolychromeSprite>() / 4
    )));
    let hlsl = include_str!("../../../patches/gpui-0.3.0/gpui_renderer_d3d11/src/shaders.hlsl");
    for shader in [shared, hlsl] {
        assert!(
            shader
                .contains("quad_sdf(input.position.xy, sprite.corner_bounds, sprite.corner_radii)")
        );
    }
}
