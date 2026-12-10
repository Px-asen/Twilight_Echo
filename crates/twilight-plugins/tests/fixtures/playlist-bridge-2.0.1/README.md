# Playlist Bridge 2.0.1 fixture

The unmodified `.tep` is `com.github.iris-sci.playlist-bridge` 2.0.1 by IRIS-SCI,
from the local `Twilight-Echo-plugins/dist/r2/packages` distribution. Its manifest
declares the MIT license and repository `https://github.com/IRIS-SCI/twilight-playlist-bridge`.
The archive contains no separate LICENSE file; its manifest and README are preserved inside.

Archive SHA-256: `1e0093715eba4565ebea4f35189e9f05a8fa8b72c5c03612397b626c9adc2cff`.
This exact digest establishes the reviewed adapter's package identity. The fixed
2.0.0 archive was later acquired and is preserved separately in the sibling fixture.

Tests install this original package and drive its real settings command, parser,
scan and lifecycle in QuickJS. The adapter only replaces filesystem/codepage
primitives; it does not substitute the plugin workflow.
