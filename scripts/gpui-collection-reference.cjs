'use strict'
const fs = require('node:fs'),
  path = require('node:path'),
  assert = require('node:assert/strict')
const { execFileSync } = require('node:child_process')
const { pathToFileURL } = require('node:url')
async function main() {
  const reference = path.resolve(process.argv[2]),
    output = path.resolve(process.argv[3])
  assert(!fs.existsSync(output))
  fs.mkdirSync(output, { recursive: true })
  assert.equal(
    execFileSync('git', ['rev-parse', 'HEAD'], { cwd: reference, encoding: 'utf8' }).trim(),
    '14834fe4e5ab2e80b83f3ca98cfc0d43e3bab864'
  )
  const { LibraryDatabase } = await import(
    pathToFileURL(path.join(reference, 'src/main/library/libraryDatabase.ts')).href
  )
  const albums = [
      'Moon River',
      'Blue Sky',
      '夜曲',
      'Unknown Album',
      '１２ Memories',
      'Live / Studio',
      'CAFÉ',
      ''
    ],
    artists = [
      'Artist 2',
      'Artist 10',
      '周杰伦',
      'AC/DC / Guest',
      '陈奕迅 & 林俊杰',
      'İstanbul',
      'Unknown Artist',
      ''
    ]
  const library = Array.from({ length: 1207 }, (_, i) => ({
    id: 'collection:' + i,
    title: 'Song ' + i,
    artist: artists[i % artists.length],
    album: albums[Math.floor(i / 3) % albums.length],
    albumArtist:
      i % 13 === 0 ? 'Various Artists' : i % 9 === 0 ? ' Owner Ａ ' : artists[i % artists.length],
    albumId: i % 17 === 0 ? 'release-' + Math.floor(i / 17) : undefined,
    filePath: 'D:/CollectionFixture/' + Math.floor(i / 3) + '/' + i + '.flac',
    fileName: i + '.flac',
    duration: 180,
    size: 0,
    source: 'local',
    cover: i % 5 === 0 ? 'cover://group-' + (i % 25) : null,
    lyrics: null,
    discNumber: (i % 2) + 1,
    trackNumber: 1207 - i,
    artists:
      i % 11 === 0
        ? [{ name: 'AC/DC', id: 1 }, { name: 'Guest' }]
        : i % 19 === 0
          ? [{ name: 'Literal / Name', id: 2 }]
          : undefined,
    identityTags:
      i % 23 === 0
        ? {
            version: 1,
            scope: 'audio_file',
            artists: { value: ['Tag / Literal', 'Tag Guest'], origin: 'audio_tag' }
          }
        : undefined
  }))
  for (const [album, artist, credits] of [
    ['Uncredited Release', 'Unknown Artist', undefined],
    ['Named Unknown', '未知', undefined],
    ['Repeated File Credit', 'AC/DC / DuetGuest', ['AC/DC / DuetGuest', 'AC/DC / DuetGuest']]
  ]) {
    const i = library.length
    library.push({
      ...library[1],
      id: 'collection:' + i,
      filePath: 'D:/Edges/' + i + '.flac',
      albumId: 'edge-' + i,
      album,
      artist,
      albumArtist: '',
      artists: undefined,
      identityTags: credits
        ? { version: 1, scope: 'audio_file', artists: { value: credits, origin: 'audio_tag' } }
        : undefined
    })
  }
  const requests = [
    'Moon',
    'moon artist',
    'moon aritst',
    'Blue Sky',
    '周',
    'zjl',
    '艺人',
    'acdc',
    'guest',
    'tag',
    'cafe',
    'CAFÉ',
    'unknwon',
    'Owner A',
    '12',
    '🎵',
    'Uncredited Release',
    'Named Unknown',
    'DuetGuest'
  ].flatMap((query) =>
    ['albums', 'artists'].flatMap((kind) =>
      [0, 20, 500].map((offset) => ({ kind, query, offset, limit: 20 }))
    )
  )
  const db = new LibraryDatabase(':memory:')
  try {
    db.replaceDocument({ version: 2, revision: 1, tracks: library, folders: [], exclusions: [] })
    const expected = requests.map((r) => {
      const p = db.queryCollections(r.kind, {
        search: r.query,
        collectionSearchMode: r.kind === 'albums' ? 'albumTerms' : 'artistName',
        limit: r.limit,
        offset: r.offset
      })
      return {
        items: p.items.map((i) =>
          r.kind === 'albums'
            ? { id: i.id, name: i.name, artist: i.artist, cover: i.cover, trackCount: i.trackCount }
            : { id: i.id, name: i.name, picUrl: i.cover, musicSize: i.trackCount }
        ),
        total: p.total
      }
    })
    const actual = JSON.parse(
      execFileSync(
        path.resolve(__dirname, '../target/debug/examples/unified_search_audit.exe'),
        [],
        {
          input: JSON.stringify({ library, versions: [], requests }),
          encoding: 'utf8',
          windowsHide: true,
          maxBuffer: 32 * 1024 * 1024
        }
      )
    )
    fs.writeFileSync(
      path.join(output, 'comparison.json'),
      JSON.stringify({ requests, expected, actual }, null, 2)
    )
    assert.deepEqual(
      actual,
      expected,
      'source collection identities, labels, covers, credits, spelling and pages'
    )
    const result = {
      passed: true,
      tracks: library.length,
      pages: requests.length,
      sourceCommit: '14834fe4'
    }
    fs.writeFileSync(path.join(output, 'result.json'), JSON.stringify(result, null, 2))
    console.log(JSON.stringify({ output, ...result }))
  } finally {
    db.close()
  }
}
main().catch((error) => {
  console.error(error)
  process.exitCode = 1
})
