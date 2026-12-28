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
        let offset = |name: &str| {
            let member = members.iter().find(|m| m.name.as_deref() == Some(name));
            member.unwrap().offset as usize
        };
        assert_eq!(
            offset("texture_coordinates"),
            std::mem::offset_of!(gpui::PolychromeSprite, texture_coordinates)
        );
        assert_eq!(
            offset("corner_bounds"),
            std::mem::offset_of!(gpui::PolychromeSprite, corner_bounds)
        );
        // Windows has no use for these shaders, or for the projection at the end.
        #[cfg(not(windows))]
        assert_eq!(
            (*span as usize, offset("projected_w")),
            (
                std::mem::size_of::<gpui::PolychromeSprite>(),
                std::mem::offset_of!(gpui::PolychromeSprite, projected_w)
            )
        );
        #[cfg(windows)]
        let _ = span;
    }
    #[cfg(not(windows))]
    {
        let sprite_loader = webgl.split("fn load_poly_sprite").nth(1).unwrap();
        assert!(sprite_loader.contains(&format!(
            "instance_id * {}u",
            std::mem::size_of::<gpui::PolychromeSprite>() / 4
        )));
    }
    let hlsl = include_str!("../../../patches/gpui-0.3.0/gpui_renderer_d3d11/src/shaders.hlsl");
    let metal =
        include_str!("../../../patches/gpui-0.3.0/gpui_platform_apple/src/shaders.metal");
    for shader in [shared, hlsl, metal] {
        assert!(shader.contains(", sprite.corner_bounds, sprite.corner_radii)"));
    }
}

const BACKDROP_WGSL: &str =
    include_str!("../../../patches/gpui-0.3.0/gpui_renderer_wgpu/src/backdrop.wgsl");

/// Translates the backdrop shaders the way `gpui_platform_apple` binds them.
fn backdrop_metal_source() -> String {
    use naga::back::msl;
    let module = validate(BACKDROP_WGSL, naga::valid::Capabilities::empty());
    let info = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(&module)
    .unwrap();
    let binding = |binding| naga::ResourceBinding { group: 0, binding };
    let texture = |slot| msl::BindTarget { texture: Some(slot), ..Default::default() };
    let resources = msl::EntryPointResources {
        resources: [
            (binding(0), msl::BindTarget { buffer: Some(0), ..Default::default() }),
            (binding(1), texture(0)),
            (binding(2), texture(1)),
            (
                binding(3),
                msl::BindTarget {
                    sampler: Some(msl::BindSamplerTarget::Inline(0)),
                    ..Default::default()
                },
            ),
        ]
        .into_iter()
        .collect(),
        ..Default::default()
    };
    let options = msl::Options {
        lang_version: (2, 3),
        per_entry_point_map: module
            .entry_points
            .iter()
            .map(|entry_point| (entry_point.name.clone(), resources.clone()))
            .collect(),
        inline_samplers: vec![msl::sampler::InlineSampler {
            mag_filter: msl::sampler::Filter::Linear,
            min_filter: msl::sampler::Filter::Linear,
            ..Default::default()
        }],
        fake_missing_bindings: false,
        // Every loop has a constant bound.
        force_loop_bounding: false,
        ..Default::default()
    };
    let (source, translation) =
        msl::write_string(&module, &info, &options, &msl::PipelineOptions::default())
            .expect("backdrop shaders should translate to Metal");
    for (entry_point, name) in module.entry_points.iter().zip(translation.entry_point_names) {
        assert_eq!(name.expect("bindings should be complete"), entry_point.name);
    }
    format!("// Generated from gpui_renderer_wgpu/src/backdrop.wgsl. Do not edit; see README.md.\n{source}")
}

#[test]
fn metal_backdrop_shaders_match_their_source() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../patches/gpui-0.3.0/gpui_platform_apple/src/backdrop.metal"
    );
    let expected = backdrop_metal_source();
    if std::env::var_os("TE_BLESS_SHADERS").is_some() {
        std::fs::write(path, &expected).unwrap();
        return;
    }
    let actual = std::fs::read_to_string(path).unwrap_or_default().replace("\r\n", "\n");
    assert!(
        actual == expected,
        "backdrop.metal is out of date; run this test with TE_BLESS_SHADERS=1 to regenerate it"
    );
}

#[cfg(not(windows))]
#[test]
fn backdrop_shaders_match_the_plans_layout() {
    use gpui::{BackdropShader, BackdropUniforms};
    let module = validate(BACKDROP_WGSL, naga::valid::Capabilities::empty());
    let params = module
        .types
        .iter()
        .map(|(_, ty)| ty)
        .find(|ty| ty.name.as_deref() == Some("Params"))
        .unwrap();
    let naga::TypeInner::Struct { span, .. } = &params.inner else {
        panic!("parameters must remain a struct")
    };
    assert_eq!(*span as usize, std::mem::size_of::<BackdropUniforms>());
    let mut expected: Vec<_> = BackdropShader::ALL.map(BackdropShader::entry_point).to_vec();
    expected.push(BackdropShader::VERTEX_ENTRY_POINT);
    expected.sort_unstable();
    let mut names: Vec<_> = module.entry_points.iter().map(|e| e.name.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, expected);
    for (index, shader) in BackdropShader::ALL.into_iter().enumerate() {
        assert_eq!(shader.index(), index);
    }
}
