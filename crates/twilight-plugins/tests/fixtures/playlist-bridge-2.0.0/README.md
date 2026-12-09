# Playlist Bridge 2.0.0 fixed-index fixture

The unmodified archive is `com.github.iris-sci.playlist-bridge` 2.0.0 by IRIS-SCI.
Its manifest declares the MIT license and source repository
`https://github.com/IRIS-SCI/twilight-playlist-bridge`.

On 2026-11-28 the exact `sourceUrl` in `resources/plugin-index/plugins.json`
returned HTTP 200. The 140,476-byte archive matched the catalog's SHA-256:
`43d178001180c9b2ad2dc22b63406a39f134a2836cf09eb46c5f6eaa56b02f94`.
The download receipt is `.cache/playlist-bridge-2.0.0-check/receipt.json`.

The entry module and every `lib/` module are byte-identical to the reviewed 2.0.1
package, so both versions use the existing module pins and generated adapter.
Package metadata and README differ. Tests install each actual archive separately.
The original manifest and README are retained inside; no separate LICENSE file
was distributed in this archive.
