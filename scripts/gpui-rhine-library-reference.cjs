'use strict'

// Read the original Core-backed experience library adapter against its real SQLite DB.
// No window, user profile, scan, network request or playback is started.
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { createRequire } = require('node:module')
const { pathToFileURL } = require('node:url')

function fixture() {
  const track = (id, album, artist, extra = {}) => ({
    id,
    title: `Track ${id}`,
    artist,
    album,
    duration: 123.5,
    source: 'local',
    filePath: `D:/Rhine fixture/${album}/${id}.flac`,
    fileName: `${id}.flac`,
    format: 'flac',
    sampleRate: 96000,
    bitDepth: 24,
    bitrate: 2000000,
    trackNumber: 1,
    discNumber: 1,
    genre: 'Jazz;Rock',
    size: 1024,
    cover: null,
    addedAt: 1700000000000,
    ...extra
  })
  const tracks = Array.from({ length: 205 }, (_, i) =>
    track(`r${i}`, `Album ${String(i).padStart(3, '0')}`, 'Mira Chen', {
      year: 2000 + (i % 25),
      releaseDate: `${2000 + (i % 25)}-03-04`,
      genre: i % 3 === 0 ? 'Jazz;Rock' : i % 3 === 1 ? 'Classical' : '华语/Pop'
    })
  )
  tracks.push(
    track('same-a', 'Shared title', 'Mira Chen', { filePath: 'D:/Rhine fixture/Mira/01.flac' }),
    track('same-b', 'Shared title', 'Nils Mori', { filePath: 'D:/Rhine fixture/Nils/01.flac' }),
    track('merged-b', 'Across folders', 'Guest B', {
      filePath: 'D:/Rhine fixture/Disc 2/02.flac',
      cover: 'cover://shared',
      discNumber: 2
    }),
    track('merged-a', 'Across folders', 'Guest A', {
      filePath: 'D:/Rhine fixture/Disc 1/01.flac',
      cover: 'cover://shared'
    })
  )
  for (let i = 0; i < 211; i++)
    tracks.push(
      track(`long-${i}`, 'Long album', 'Nils Mori', {
        discNumber: 1 + Math.floor(i / 100),
        trackNumber: 100 - (i % 100),
        filePath: `D:/Rhine fixture/Long album/${String(i).padStart(3, '0')}.flac`
      })
    )
  return tracks
}

async function main() {
  const [reference, output] = process.argv.slice(2).map((p) => path.resolve(p))
  assert(
    reference && output,
    'Usage: node scripts/gpui-rhine-library-reference.cjs ORIGINAL NEW_OUTPUT'
  )
  assert(!fs.existsSync(output), 'Choose a new evidence directory')
  fs.mkdirSync(output, { recursive: true })
  const req = createRequire(path.join(reference, 'package.json'))
  const entry = path.join(output, 'source.mts')
  fs.writeFileSync(
    entry,
    [
      `export { LibraryDatabase } from ${JSON.stringify(path.join(reference, 'src/main/library/libraryDatabase.ts'))}`,
      `export { projectCoreTrack } from ${JSON.stringify(path.join(reference, 'src/core/projections.ts'))}`,
      `export { createExperienceLibraryReader } from ${JSON.stringify(path.join(reference, 'src/renderer/src/extensions/experienceLibrary.ts'))}`
    ].join('\n')
  )
  const bundle = path.join(output, 'source.cjs')
  req('esbuild').buildSync({
    entryPoints: [entry],
    bundle: true,
    platform: 'node',
    format: 'cjs',
    target: 'es2022',
    external: ['electron', 'node:*'],
    outfile: bundle,
    define: { 'import.meta.url': JSON.stringify(pathToFileURL(bundle).href) }
  })
  const { LibraryDatabase, projectCoreTrack, createExperienceLibraryReader } = require(bundle)
  const input = fixture()
  fs.writeFileSync(path.join(output, 'tracks.json'), JSON.stringify(input, null, 2))
  const db = new LibraryDatabase(path.join(output, 'library.sqlite'))
  try {
    db.replaceDocument({
      version: 2,
      revision: 1,
      tracks: input,
      folders: ['D:/Rhine fixture'],
      exclusions: []
    })
    const requests = []
    const reader = createExperienceLibraryReader({
      query: async (name, args) => {
        requests.push({ name, args })
        if (name === 'library.collections') return db.queryCollections(args.kind, args.query)
        if (name === 'library.tracks') {
          const page = db.queryTracks(args)
          return { ...page, tracks: page.tracks.map(track => projectCoreTrack(track)) }
        }
        throw Error(name)
      }
    })
    const pages = []
    let offset = 0,
      total = 1,
      revision
    while (offset < total) {
      const page = await reader.detailedPage(offset, 100, revision)
      revision = page.revision
      total = page.total
      assert(page.albums.length > 0)
      pages.push(page)
      offset += page.albums.length
    }
    const albums = pages
      .flatMap((p) => p.albums)
      .map((a) => ({
        id: a.extensionId,
        collectionId: a.id,
        title: a.name,
        artist: a.artist,
        year: a.releaseDate ? Number(a.releaseDate.slice(0, 4)) : undefined,
        genreId: a.tracks[0]?.genre || a.genre || '未分类',
        cover: a.cover ?? null,
        trackCount: a.trackCount,
        totalDuration: a.duration ?? a.tracks.reduce((sum, t) => sum + t.duration, 0),
        discCount: Math.max(1, ...a.tracks.map((t) => t.discNumber ?? 1)),
        trackIds: a.tracks.map((t) => t.id),
        tracks: a.tracks
      }))
    assert.equal(albums.filter((a) => a.title === 'Shared title').length, 2)
    assert.deepEqual(albums.find((a) => a.title === 'Across folders').trackIds, [
      'merged-a',
      'merged-b'
    ])
    assert.equal(albums.find((a) => a.title === 'Long album').trackIds.length, 211)
    const genres = await reader.allGenres(revision)
    const summaries = await reader.albumPage(0, 500)
    const searches = []
    for (const query of ['', 'Shared title', 'Nils Mori', 'Across folders', 'Track long', 'not-a-result']) {
      const result = await reader.search(query)
      searches.push({query, albums:result.albums.map(a=>a.extensionId), tracks:result.tracks.map(t=>({id:t.id,albumId:reader.trackAlbumId(t.id)}))})
    }
    const detailed = await reader.detailedAlbum(albums.find(a=>a.title==='Long album').id)
    fs.writeFileSync(path.join(output,'host-library.json'),JSON.stringify({
      summaries:summaries.albums.map(a=>({id:a.extensionId,title:a.name,artist:a.artist,trackCount:a.trackCount})),
      detailed:{id:detailed.album.extensionId,tracks:detailed.album.tracks.map(t=>t.id)},searches
    },null,2))
    fs.writeFileSync(
      path.join(output, 'reference.json'),
      JSON.stringify({ passed: true, revision, total, albums, genres, requests }, null, 2)
    )
    console.log(
      JSON.stringify({
        total,
        tracks: input.length,
        pageSizes: pages.map((p) => p.albums.length),
        genres
      })
    )
  } finally {
    db.close()
  }
}
main().catch((error) => {
  console.error(error)
  process.exitCode = 1
})
