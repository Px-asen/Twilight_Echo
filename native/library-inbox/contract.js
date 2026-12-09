// Immutable first-party rules shared with Electron. No SQL, filesystem, or provider code.
import { buildInboxIssues } from '../../src/core/library/inbox.ts'
import { libraryTrack } from '../../src/core/playback/libraryTrack.ts'

globalThis.nativeLibraryInbox = (input) => {
  const { tracks, duplicates } = JSON.parse(input)
  return JSON.stringify(buildInboxIssues(tracks.map(libraryTrack), duplicates ?? null))
}
