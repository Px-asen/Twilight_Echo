import fs from 'node:fs'
import path from 'node:path'
import { pathToFileURL } from 'node:url'
const ref = path.resolve(process.argv[2]),
  out = path.resolve(process.argv[3])
const { createPlaybackBookmarks } = await import(
  pathToFileURL(path.join(ref, 'src/core/bookmarks/controller.ts')).href
)
const { DEFAULT_PLAYBACK_BOOKMARKS } = await import(
  pathToFileURL(path.join(ref, 'src/shared/playbackBookmarks.ts')).href
)
const cases = JSON.parse(
  fs
    .readFileSync(new URL('./fixtures/gpui-bookmark-identity-cases.json', import.meta.url), 'utf8')
    .replace(/^\uFEFF/, '')
)
fs.mkdirSync(out, { recursive: true })
let n = 0,
  store = null
const c = createPlaybackBookmarks({
  document: { value: structuredClone(DEFAULT_PLAYBACK_BOOKMARKS) },
  repository: {
    load: async () => null,
    save: async (data, revision) =>
      (store = {
        version: 1,
        revision: revision + 1,
        savedAt: new Date(1795564800000 + n).toISOString(),
        data
      })
  },
  now: () => 1795564800000 + n,
  newId: () => `ref-${++n}`,
  changed: () => undefined
})
const result = []
for (const [i, t] of cases.entries()) {
  await c.addBookmark({ ...t, title: t.case, artist: 'QA', duration: 3600 }, 10 + i, {
    label: t.case
  })
  result.push({ case: t.case, key: c.trackKeyFor(t) })
}
fs.writeFileSync(path.join(out, 'electron-keys.json'), JSON.stringify(result, null, 2))
fs.writeFileSync(path.join(out, 'electron-bookmarks.json'), JSON.stringify(store.data, null, 2))

if (process.argv.includes('--verify-native')) {
  const { isPlaybackBookmarksDocument } = await import(
    pathToFileURL(path.join(ref, 'src/shared/playbackBookmarks.ts')).href
  )
  const doc = JSON.parse(fs.readFileSync(path.join(out, 'native-export.json'), 'utf8')).data
    .bookmarks
  if (!isPlaybackBookmarksDocument(doc)) throw Error('Original validator rejected native export')
  const c2 = createPlaybackBookmarks({
    document: { value: structuredClone(DEFAULT_PLAYBACK_BOOKMARKS) },
    repository: {
      load: async () => ({
        version: 1,
        revision: 1,
        savedAt: '2026-11-25T00:00:00.000Z',
        data: doc
      }),
      save: async () => {
        throw Error('read-only')
      }
    },
    now: Date.now,
    newId: () => '',
    changed: () => undefined
  })
  await c2.ensureLoaded()
  const rows = cases.map((t, i) => {
    const items = c2.bookmarksFor(t)
    if (items.length !== 1 || items[0].label !== t.case || items[0].positionSeconds !== 10 + i)
      throw Error('Wrong original readback: ' + t.case)
    return { case: t.case, trackKey: items[0].trackKey, position: items[0].positionSeconds }
  })
  fs.writeFileSync(path.join(out, 'electron-read-native.json'), JSON.stringify(rows, null, 2))
}
