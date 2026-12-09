// Prepare an offline comparison of the original matcher and the native QuickJS host.
'use strict'
const fs = require('node:fs'),
  { resolve, join } = require('node:path'),
  { buildSync } = require('esbuild')
const target = resolve(__dirname, '..'),
  reference = resolve(process.env.TWILIGHT_REFERENCE_ROOT || 'D:/Project/Twilight_Echo')
const out = resolve(process.argv[2])
if (fs.existsSync(out)) throw Error('Choose a new probe directory')
fs.mkdirSync(out, { recursive: true })
const id = 'a223958d-5c56-4b2c-a30a-87e357bc121b'
const src = {
  sourceId: 'source-one',
  provider: 'local',
  trackId: 'one',
  title: 'Song',
  artist: 'Artist',
  album: 'Album',
  albumArtist: '',
  artists: [{ name: 'Artist' }],
  artistIndexes: [],
  duration: 202,
  tags: { version: 1, scope: 'audio_file', durationSeconds: { value: 200.25, origin: 'audio_tag' } }
}
const input = {
  entityId: 'recording',
  kind: 'recording',
  name: 'Song',
  artist: 'Artist',
  version: 'v',
  linkRevision: 0,
  sources: [src]
}
const hit = { id, title: 'Song', 'artist-credit': [{ name: 'Artist' }], score: 100, length: 203000 }
const tests = [
  {
    input: { ...input, name: 'Song" OR artist:*' },
    data: { count: 120, recordings: Array.from({ length: 12 }, () => hit) }
  },
  {
    input: {
      ...input,
      sources: [
        {
          ...src,
          tags: { ...src.tags, musicbrainz: { artistIds: [], albumArtistIds: [], recordingId: id } }
        }
      ]
    },
    data: { ...hit, length: 200250 }
  },
  { input, status: 429, delay: '17', data: {} },
  { urlCase: true },
  {
    platform: true,
    input: {
      ...input,
      kind: 'artist',
      name: 'Artist',
      artist: '',
      sources: [
        {
          ...src,
          provider: 'ncm',
          artists: [
            { id: 1, name: 'Guest' },
            { id: 42, name: 'Artist' }
          ],
          artistIndexes: [1]
        }
      ]
    }
  },
  {
    platform: true,
    input: {
      ...input,
      kind: 'artist',
      name: 'Artist',
      artist: '',
      sources: [{ ...src, artistIndexes: [0] }]
    }
  }
]
async function exercise(s, Matcher, Platform, Cache) {
  if (s.platform) {
    const calls = []
    const p = new Platform('ncm', {
      responses: new Cache({ now: () => 1000 }),
      inventory: () => [
        {
          id: 'ncm',
          enabled: true,
          configuration: '1',
          supportedMethods: ['searchArtists', 'searchSongs', 'searchAlbums']
        }
      ],
      search: async (provider, method, query, limit, offset, signal) => {
        signal.throwIfAborted()
        calls.push({ provider, method, query, limit, offset })
        return { items: [{ id: 42, name: 'Artist' }], total: 1 }
      }
    })
    return { calls, result: await p.recall(s.input, new AbortController().signal) }
  }
  if (s.urlCase) {
    const u = new URL('https://example.org/signed%2Fpath?a=1&b=x%20y&a=2#credit'),
      p = u.searchParams
    const before = u.href
    p.set('a', '空 ~')
    p.append('b', '+')
    const modified = u.href
    u.search = '?clip=%2F&clip=2'
    p.delete('clip', '2')
    u.pathname = '/album/7'
    u.hash = '#notes'
    const synchronized = u.toString()
    u.href = 'https://example.org/new?keep=1'
    const same = u.searchParams === p
    return {
      before,
      modified,
      synchronized,
      same,
      copy: new URLSearchParams(p).toString(),
      raw: new URLSearchParams('q=#note').get('q'),
      href: u.href
    }
  }
  const requests = []
  const matcher = new Matcher(
    () => ({
      enabled: true,
      publicServiceApproved: true,
      contact: 'https://example.org/test',
      wikipediaText: false
    }),
    async (url) => {
      const u = new URL(String(url))
      requests.push({
        path: u.pathname,
        query: u.searchParams.get('query'),
        limit: u.searchParams.get('limit'),
        offset: u.searchParams.get('offset')
      })
      return {
        ok: !s.status,
        status: s.status || 200,
        headers: { get: (n) => (n === 'retry-after' ? s.delay : null) },
        json: async () => s.data
      }
    },
    () => 1000
  )
  try {
    return { requests, result: await matcher.recall(s.input, new AbortController().signal) }
  } catch (e) {
    return {
      requests,
      error: { message: e.message, status: e.status, retryAt: e.retryAt }
    }
  }
}
function bundle(root) {
  const file = join(root, 'src/core/library/musicIdentificationProvider.ts').replaceAll('\\', '/')
  const contents =
    'import {MusicBrainzIdentificationProvider as Matcher,PlatformIdentificationProvider as Platform} from ' +
    JSON.stringify(file) +
    ';import {IdentificationResponseCache as Cache} from ' +
    JSON.stringify(
      join(root, 'src/core/library/identificationResponseCache.ts').replaceAll('\\\\', '/')
    ) +
    ';const exercise=' +
    exercise.toString() +
    ';export function run(s){return exercise(s,Matcher,Platform,Cache)}'
  return buildSync({
    stdin: { contents, resolveDir: root, sourcefile: 'matcher-probe.ts' },
    bundle: true,
    format: 'cjs',
    platform: 'neutral',
    target: 'es2020',
    write: false,
    logLevel: 'silent'
  }).outputFiles[0].text
}
;(async () => {
  const node = join(out, 'original.cjs')
  fs.writeFileSync(node, bundle(reference))
  const expected = []
  for (const t of tests) expected.push(await require(node).run(t))
  const assert = require('node:assert/strict')
  assert.equal(expected[0].result.proposals.length, 10)
  assert.ok(expected[0].result.proposals[0].evidence.conflicts.includes('duration'))
  assert.equal(expected[1].result.proposals.length, 1)
  assert.equal(expected[1].result.proposals[0].evidence.verification.method, 'typed_id')
  assert.equal(expected[2].error.retryAt, 18000)
  assert.deepEqual(expected[4].calls, [])
  assert.equal(expected[4].result.proposals[0].references[0].value, '42')
  assert.equal(expected[5].calls[0].method, 'searchArtists')
  assert.equal(expected[5].calls[0].limit, 10)
  assert.equal(expected[5].result.proposals[0].evidence.origin, 'search')
  fs.writeFileSync(join(out, 'cases.json'), JSON.stringify(tests))
  fs.writeFileSync(join(out, 'original-results.json'), JSON.stringify(expected, null, 2))
  const plugin = join(out, 'fixture')
  fs.mkdirSync(plugin)
  fs.writeFileSync(
    join(plugin, 'plugin.json'),
    JSON.stringify({
      id: 'com.example.matcherprobe',
      name: 'Matcher probe',
      version: '1.0.0',
      description: 'Offline fixture',
      author: 'Test',
      license: 'MIT',
      type: ['provider'],
      main: 'index.js',
      engines: { twilightEcho: '>=0.20.0' },
      apiVersion: 4,
      permissions: []
    })
  )
  fs.writeFileSync(
    join(plugin, 'index.js'),
    fs.readFileSync(join(target, 'scripts/portable-core-intro.js'), 'utf8') +
      '\n' +
      bundle(target) +
      "\nconst probe=module.exports.run;module.exports={async activate(ctx){await ctx.twilight.mediaProviders.register({id:'probe',name:'Probe',capabilities:['search'],searchSongs:probe})},async deactivate(){}}"
  )
})().catch((e) => {
  console.error(e)
  process.exitCode = 1
})
