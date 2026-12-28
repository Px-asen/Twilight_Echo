# Twilight patches for GPUI 0.3.0

The Cargo overrides in this directory are based on the published 0.3.0 crates
from Zed's GPUI v0.3.0 tag, commit `531fd5df2f7fb9c6f8406f885c5254dfa5755ba9`.
Each crate retains its upstream license and source revision metadata.

- `gpui`: CSS layout and text, scene stacking and retained motion, filtered
  file selection, Windows custom surfaces, the synchronous window API, and a
  size limit for the glyph atlas.
- `gpui_platform` and `gpui_platform_windows`: Windows file filters, touchscreen
  pointer routing to GPUI gestures, and GPU readback in production builds.
- `gpui_renderer_d3d11`: custom effects and video surfaces, readback, and
  build-time HLSL compilation.
- `gpui_platform_apple`: Metal bindings generated against the patched GPUI
  scene, glyph ramps, image subrects, rounded clipping and shadow cutouts.
- `gpui_platform_linux`: X11 visual selection and transparent overlay presentation
  for Mesa 22 lavapipe, client-side window chrome, X Shape input regions, and
  Wayland output selection and layer-shell desktop overlays.
- `gpui_renderer_wgpu`: sprite shader layout shared with the patched scene,
  Linux window readback with the live atlas, and X11 adapter detection.

## Backdrop effects

`Window::paint_backdrop` blurs or refracts what a window has already drawn below
a rounded rectangle. It is available on every platform but Windows, where the
custom surfaces of `gpui_renderer_d3d11` do the same work.

- `gpui/src/backdrop.rs` plans each effect: the area it reads, the size of every
  scratch texture, the passes over them, and all shader constants. It splits a
  frame into segments so that an effect sees everything below it and nothing
  above it. The renderers only execute the plan.
- `gpui_renderer_wgpu/src/backdrop.wgsl` is the only shader source.
- `gpui_platform_apple/src/backdrop.metal` is generated from it by Naga. After
  changing the WGSL, or updating Naga, write it again with

  ```bash
  TE_BLESS_SHADERS=1 cargo test --locked -p twilight-gpu-fx --test shader_contract
  ```

  The same test fails when the two no longer match, or when the constants do not
  have the layout the plan writes.

## Upgrading

For an upgrade, start from the new published crates and rebase these changes
against the current 0.3.0 release sources. Run the application example check,
shader contracts and the Windows installation check before shipping.
