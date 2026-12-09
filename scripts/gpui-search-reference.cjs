'use strict'
const fs = require('node:fs')
const path = require('node:path')
const { pathToFileURL } = require('node:url')
const { execFileSync } = require('node:child_process')
const assert = require('node:assert/strict')
async function main() {
  const reference = path.resolve(process.argv[2]),
    output = path.resolve(process.argv[3])
  assert(!fs.existsSync(output))
  fs.mkdirSync(output, { recursive: true })
  assert.equal(
    execFileSync('git', ['rev-parse', 'HEAD'], { cwd: reference, encoding: 'utf8' }).trim(),
    '14834fe4e5ab2e80b83f3ca98cfc0d43e3bab864'
  )
  const source = await import(
    pathToFileURL(path.join(reference, 'src/shared/searchRelevance.ts')).href
  )
  const words = [
    '夜曲',
    '周杰伦',
    '七里香',
    '青花瓷',
    'MOON',
    'moonlight',
    'Moon 2',
    'Moon 10',
    'love',
    'the',
    'For You',
    'Café',
    'İstanbul',
    'ΟΣ',
    '𐐀𐐁',
    'hello-world',
    'love/live',
    'Live 现场',
    'Blue_Sky',
    'ＡＢＣ',
    '1979',
    'écho',
    'Echo 🎵',
    'x',
    'ab',
    ''
  ]
  let seed = 14834
  const random = (n) => {
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0
    return seed % n
  }
  const cases = []
  for (let i = 0; i < 2500; i++) {
    const title = words[random(words.length)],
      artist = words[random(words.length)],
      album = words[random(words.length)]
    const track = {
      title,
      artist,
      album,
      fileName: words[random(words.length)] + '.flac',
      favorite: i % 3 === 0,
      banned: i % 13 === 0,
      playCount: [0, 1, 5, 100, 10000][i % 5],
      lastPlayed: i % 4 === 0 ? 100 : 0
    }
    const query = [
      title,
      title + ' ' + artist,
      artist + ' ' + title,
      album,
      'm',
      'LOVE',
      'zjl',
      title + '???',
      title + ' ' + album,
      words[random(words.length)]
    ][i % 10]
    cases.push({ track, query, penalty: i % 7 === 0 ? 0.64 : 1, fileName: i % 2 === 0 })
  }
  fs.writeFileSync(path.join(output, 'cases.json'), JSON.stringify(cases))
  const actual = JSON.parse(
    execFileSync(path.resolve(__dirname, '../target/debug/examples/unified_search_audit.exe'), [], {
      input: JSON.stringify(cases),
      encoding: 'utf8',
      windowsHide: true,
      maxBuffer: 16 * 1024 * 1024
    })
  )
  const expected = cases.map(({ track, query, penalty, fileName }) => ({
    matches: source.matchesTrackSearch(track, query, fileName),
    score: source.scoreTrackSearchRelevance(track, query, {
      searchFileName: fileName,
      typoPenaltyFactor: penalty,
      signals: track
    })
  }))
  fs.writeFileSync(path.join(output, 'expected.json'), JSON.stringify(expected))
  fs.writeFileSync(path.join(output, 'actual.json'), JSON.stringify(actual))
  const mismatches = cases.flatMap((input, index) =>
    JSON.stringify(actual[index]) === JSON.stringify(expected[index])
      ? []
      : [{ index, input, actual: actual[index], expected: expected[index] }]
  )
  // Object property order differs across runtimes, so compare values through deep equality.
  const errors = mismatches.filter(({ index }) => {
    try {
      assert.deepEqual(actual[index], expected[index])
      return false
    } catch {
      return true
    }
  })
  fs.writeFileSync(
    path.join(output, 'scores-result.json'),
    JSON.stringify(
      { passed: errors.length === 0, cases: cases.length, mismatches: errors },
      null,
      2
    )
  )
  assert.equal(errors.length, 0, JSON.stringify(errors.slice(0, 3), null, 2))
  const { createLogicalTrackModel } = await import(
    pathToFileURL(path.join(reference, 'src/shared/logicalTrackModel.ts')).href
  )
  const { versionSourceKey } = await import(
    pathToFileURL(path.join(reference, 'src/shared/trackSourceIdentity.ts')).href
  )
  const { recordingVersionHint } = await import(
    pathToFileURL(path.join(reference, 'src/shared/recordingIdentity.ts')).href
  )
  const groups = []
  const titles = [
    '同一歌曲',
    'Moon',
    'moon',
    'Café',
    'cafÉ',
    'Track 2',
    'Track 10',
    '现场live',
    'live_live',
    'Live live',
    '重制重制'
  ]
  for (let i = 0; i < 600; i++) {
    const inputs = []
    for (let j = 0; j < 8; j++) {
      const source = ['local', 'ncm', 'provider'][random(3)]
      const track = {
        id: source + ':' + (j % 4),
        source,
        filePath: source === 'local' ? 'D:\\Music\\' + j + '.flac' : '',
        title: titles[(i + (j % 3)) % titles.length],
        artist: i % 7 ? 'Singer' : '',
        album: ['Album', 'Live', '现场', 'Live live', 'Acoustic', ''][random(6)],
        duration: [0, 180, 184, 188, 192][random(5)],
        format: j % 2 ? 'flac' : 'mp3',
        bitDepth: j % 3 ? 16 : 0
      }
      if (i % 11 === 0) track.cueRange = { startSeconds: 60, endSeconds: 180 }
      if (i % 13 === 0) track.subTrack = '2'
      if (source === 'ncm') track.ncmSongId = 42 + (j % 2)
      inputs.push({
        track,
        sourceName: source === 'local' ? '本地音乐' : '测试音源',
        providerAvailable: j % 5 !== 0,
        providerReliability: 0.1 * (j + 1)
      })
    }
    const sources = inputs.slice(0, 4).map((v) => versionSourceKey(v.track))
    const versions =
      i % 3
        ? [{ id: 'v' + i, sources, preferredSource: i % 2 ? sources[1] : '["ncm","missing"]' }]
        : []
    groups.push({ inputs, versions })
  }
  const actualGroups = JSON.parse(
    execFileSync(path.resolve(__dirname, '../target/debug/examples/unified_search_audit.exe'), [], {
      input: JSON.stringify({ groups }),
      encoding: 'utf8',
      windowsHide: true,
      maxBuffer: 32 * 1024 * 1024
    })
  )
  const expectedGroups = groups.map(({ inputs, versions }) => {
    const model = createLogicalTrackModel((key) => versions.find((v) => v.sources.includes(key)))
    return {
      identities: inputs.map(({ track }) => ({
        sourceKey: versionSourceKey(track),
        hint: recordingVersionHint(track)
      })),
      groups: model.buildLogicalTracks(inputs)
    }
  })
  const groupErrors = groups.flatMap((input, index) => {
    try {
      assert.deepEqual(actualGroups[index], expectedGroups[index])
      return []
    } catch {
      return [{ index, input, actual: actualGroups[index], expected: expectedGroups[index] }]
    }
  })
  fs.writeFileSync(path.join(output, 'groups.json'), JSON.stringify(groups))
  fs.writeFileSync(
    path.join(output, 'groups-result.json'),
    JSON.stringify(
      { passed: groupErrors.length === 0, cases: groups.length, mismatches: groupErrors },
      null,
      2
    )
  )
  assert.equal(groupErrors.length, 0, JSON.stringify(groupErrors.slice(0, 1), null, 2))
  const dictionary = cases.slice(0, 400).map((v) => v.track)
  const queries = [
    'moon',
    'monlight',
    'mooon',
    'love',
    'lvoe',
    'blue sky',
    'blue skyy',
    'for yuo',
    'the and',
    'the mooon',
    '夜曲',
    'zjl',
    'CAFÉ',
    'echo',
    'echooo',
    'istanbl',
    'ＭＯＯＮ',
    '𐐀𐐁',
    '1979'
  ]
  const spelling = new source.SymSpellIndex()
  dictionary.forEach((t) => spelling.addTrack(t))
  const expectedSpelling = queries.map((q) => ({
    lookup: spelling.lookup(q),
    suggest: spelling.suggestQuery(q)
  }))
  const actualSpelling = JSON.parse(
    execFileSync(path.resolve(__dirname, '../target/debug/examples/unified_search_audit.exe'), [], {
      input: JSON.stringify({ dictionary, queries }),
      encoding: 'utf8',
      windowsHide: true,
      maxBuffer: 16 * 1024 * 1024
    })
  )
  fs.writeFileSync(
    path.join(output, 'spelling.json'),
    JSON.stringify({ queries, expected: expectedSpelling, actual: actualSpelling }, null, 2)
  )
  assert.deepEqual(actualSpelling, expectedSpelling, 'source spelling dictionary and beam search')
  const { LibraryDatabase } = await import(
    pathToFileURL(path.join(reference, 'src/main/library/libraryDatabase.ts')).href
  )
  const db = new LibraryDatabase(':memory:')
  try {
    const library = Array.from({ length: 1207 }, (_, i) => ({
      ...cases[i].track,
      id: 'track:' + i,
      source: 'local',
      filePath: 'D:/SearchFixture/' + i + '.flac',
      fileName: i + '.flac',
      duration: 180,
      size: 0,
      cover: null,
      lyrics: null,
      format: i % 3 ? 'flac' : 'mp3',
      bitDepth: i % 3 ? 16 : 0,
      subTrack: i % 17 === 0 ? '2' : undefined,
      cueRange: i % 19 === 0 ? { startSeconds: 30, endSeconds: 210 } : undefined
    }))
    const sources = library.slice(15, 21).map(versionSourceKey)
    const versions = [{ id: 'preferred', label: 'test', sources, preferredSource: sources[3] }]
    db.replaceDocument({ version: 2, revision: 1, tracks: library, folders: [], exclusions: [] })
    const requests = [
      'moon',
      'moon 10',
      '夜曲',
      'zjl',
      'lvoe',
      'Café',
      'hello-world',
      'Blue Sky',
      '000',
      '🎵'
    ].flatMap((query) =>
      [false, true].flatMap((localOnly) =>
        [0, 20, 500].map((offset) => ({ query, offset, limit: 20, localOnly }))
      )
    )
    // CoreMusicSearchService.run's localSource rejects an empty normalized query before SQL.
    const expected = requests.map((r) => {
      if (!source.prepareSearchQuery(r.query).fullNormalized)
        return { ids: [], total: 0, hasMore: false }
      const p = db.queryTracks({
        search: r.query,
        offset: r.offset,
        limit: r.limit,
        ...(r.localOnly
          ? { sort: 'playlist' }
          : { sort: 'unifiedSearch', searchFileName: true, preferredSources: [sources[3]] })
      })
      return {
        ids: p.tracks.map((t) => t.id),
        total: p.total,
        hasMore: p.total > r.offset + r.limit
      }
    })
    const actual = JSON.parse(
      execFileSync(
        path.resolve(__dirname, '../target/debug/examples/unified_search_audit.exe'),
        [],
        {
          input: JSON.stringify({ library, versions, requests }),
          encoding: 'utf8',
          windowsHide: true,
          maxBuffer: 32 * 1024 * 1024
        }
      )
    )
    fs.writeFileSync(
      path.join(output, 'library.json'),
      JSON.stringify({ requests, expected, actual }, null, 2)
    )
    assert.deepEqual(actual, expected, 'database unified page IDs, order and totals')
  } finally {
    db.close()
  }
  const result = {
    passed: true,
    scoreCases: cases.length,
    groupCases: groups.length,
    spellingQueries: queries.length,
    libraryTracks: 1207,
    libraryPages: 60,
    sourceCommit: '14834fe4'
  }
  fs.writeFileSync(path.join(output, 'result.json'), JSON.stringify(result, null, 2))
  console.log(JSON.stringify({ output, ...result }))
}
main().catch((error) => {
  console.error(error)
  process.exitCode = 1
})
