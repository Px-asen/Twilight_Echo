// The file formats, warnings, duplicate order and mapping suggestions are the original player's.
import { parseExternalPlaylistFile } from '../../src/core/playlists/fileParser.ts'
import { configurePortablePathPlatform } from '../../src/shared/portablePath.ts'
configurePortablePathPlatform({ isWindows: true })
globalThis.__importFile = (bytes, filename) =>
  JSON.stringify(parseExternalPlaylistFile(bytes, filename))
