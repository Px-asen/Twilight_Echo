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
- `gpui_renderer_wgpu`: sprite shader layout shared with the patched scene.

For an upgrade, start from the new published crates and rebase these changes
against the current 0.3.0 release sources. Run the application example check,
shader contracts and the Windows installation check before shipping.
