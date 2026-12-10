import assert from 'node:assert/strict'
import test from 'node:test'
import {
  MusicBrainzIdentificationProvider,
  PlatformIdentificationProvider
} from './musicIdentificationProvider.ts'
import type {
  IdentificationCandidate,
  IdentificationInput
} from '../../shared/musicIdentification.ts'
import {
  platformRecordingReferences,
  type PlatformRecordingPage
} from '../../shared/musicPlatformRecording.ts'
import { validIdentificationVerification } from '../../shared/musicIdentificationVerification.ts'
import { identityName, reviewRetainedNames } from '../../shared/musicIdentityNames.ts'
import { albumMemberProposals } from '../../shared/musicAlbumMembers.ts'

const mbid = 'a223958d-5c56-4b2c-a30a-87e357bc121b'
const signal = new AbortController().signal
const input = (
  title: string,
  artist: string,
  kind: IdentificationInput['kind'] = 'recording'
): IdentificationInput => ({
  entityId: 'x',
  kind,
  name: title,
  artist,
  version: 'one',
  linkRevision: 0,
  sources: [
    {
      sourceId: 'local-song',
      provider: 'local',
      trackId: 'f',
      title,
      artist,
      album: '八度空间',
      albumArtist: artist,
      artists: [{ name: artist }],
      artistIndexes: [0],
      duration: 121,
      tags: {
        version: 1,
        scope: 'audio_file',
        title: { value: title, origin: 'audio_tag' },
        artist: { value: artist, origin: 'audio_tag' },
        album: { value: '八度空间', origin: 'audio_tag' },
        durationSeconds: { value: 121, origin: 'audio_tag' }
      }
    }
  ]
})
function ncm(row: object, kind: IdentificationInput['kind']) {
  const method =
    kind === 'artist' ? 'searchArtists' : kind === 'release' ? 'searchAlbums' : 'searchSongs'
  return new PlatformIdentificationProvider('ncm', {
    inventory: () => [
      { id: 'ncm', enabled: true, configuration: 'fixture', supportedMethods: [method] }
    ],
    search: async () => ({ total: 1, items: [row] })
  })
}
const mb = (row: object, kind: IdentificationInput['kind']) =>
  new MusicBrainzIdentificationProvider(
    () => ({
      enabled: true,
      publicServiceApproved: true,
      wikipediaText: false,
      contact: 'test@example.com',
      commonsImages: false,
      caaUsage: null
    }),
    async () =>
      Response.json({
        count: 1,
        [kind === 'artist' ? 'artists' : kind === 'release' ? 'releases' : 'recordings']: [row]
      })
  )

test('NCM search folds full Chinese titles and credits for display and evidence, not identity authority', async () => {
  const local = input('我的快乐时代', '陈奕迅'),
    original = structuredClone(local)
  const p = (
    await ncm(
      { id: '10', title: '我的快樂時代', artist: '陳奕迅', duration: 134, source: 'ncm' },
      'recording'
    ).recall(local, signal)
  ).proposals[0]
  assert.deepEqual([p.name, p.summary], ['我的快乐时代', '陈奕迅'])
  assert.deepEqual(p.evidence.matches, ['name', 'artist_credit'])
  assert.deepEqual(p.evidence.conflicts, ['duration'])
  assert.deepEqual(p.evidence.missing, ['verified_identity'])
  assert.equal(p.evidence.verification, undefined)
  assert.equal(p.evidence.nameComparison?.originalCredit, '陳奕迅')
  assert.deepEqual(local, original)
  for (const [before, after] of [
    ['認了吧', '认了吧'],
    ['八度空間', '八度空间'],
    ['瓦合', '瓦合'],
    ['如常', '如常']
  ]) {
    const q = (
      await ncm({ id: '11', name: before, artist: '陳奕迅' }, 'release').recall(
        input(after, '陈奕迅', 'release'),
        signal
      )
    ).proposals[0]
    assert.equal(q.name, after)
    assert.ok(q.evidence.matches.includes('name'))
    assert.deepEqual(q.evidence.conflicts, [])
  }
})

test('MusicBrainz matches title, observed tag and credit, preserving the performer spelling in the receipt', async () => {
  const local = input('我的快乐时代', '陈奕迅')
  const row = {
    id: mbid,
    title: '我的快樂時代',
    'artist-credit': [{ name: '陳奕迅' }],
    barcode: '編號-123',
    length: 121000
  }
  const p = (await mb(row, 'recording').recall(local, signal)).proposals[0]
  assert.equal(p.name, local.name)
  assert.equal(p.summary, '編號-123')
  assert.deepEqual(p.evidence.conflicts, [])
  for (const s of ['title', 'raw_title', 'artist_credit', 'duration'])
    assert.ok(p.evidence.matches.includes(s))
  assert.equal(p.evidence.nameComparison?.originalName, row.title)
  for (const service of [
    mb({ id: mbid, type: 'Person', name: '陳奕迅' }, 'artist'),
    ncm({ id: '42', name: '陳奕迅' }, 'artist')
  ]) {
    const q = (
      await service.recall(
        { ...local, kind: 'artist', artist: '', name: '陈奕迅', sources: [] },
        signal
      )
    ).proposals[0]
    assert.equal(q.name, '陈奕迅')
    assert.deepEqual(q.evidence.conflicts, [])
  }
})

test('foreign script or declared language protects the whole row, including otherwise unmarked Kanji/Hanja', async () => {
  for (const [title, expected, hint] of [
    ['東京の桜', '东京の桜', {}],
    ['東京의 봄', '东京의 봄', {}],
    ['東京', '东京', { language: 'ko-KR' }],
    ['國聲', '国声', { 'text-representation': { language: 'jpn', script: 'Hani' } }]
  ] as const) {
    const local = input(expected, '国声')
    for (const service of [
      mb(
        { id: mbid, title, 'artist-credit': [{ name: '國聲' }], length: 121000, ...hint },
        'recording'
      ),
      ncm({ id: '42', title, artist: '國聲', source: 'ncm', duration: 121, ...hint }, 'recording')
    ]) {
      const p = (await service.recall(local, signal)).proposals[0]
      assert.equal(p.name, title)
      assert.ok(p.evidence.conflicts.includes('artist_credit'))
      assert.ok(p.evidence.conflicts.includes(p.provider === 'ncm' ? 'name' : 'title'))
      if (p.provider === 'ncm') assert.equal(p.summary, '國聲')
      assert.equal(p.evidence.nameComparison?.preserve, true)
    }
  }
})

test('NCM recording identities: complete title, album, all credits and duration are still independent requirements', () => {
  const local = input('我的快乐时代', '陈奕迅')
  const page: PlatformRecordingPage = {
    total: 1,
    items: [
      {
        id: '42',
        title: '我的快樂時代',
        artists: [{ id: '8', name: '陳奕迅' }],
        durationSeconds: 121,
        album: { id: '7', title: '八度空間' }
      }
    ]
  }
  const samples = [{ sourceId: 'local-song', page }]
  assert.deepEqual(platformRecordingReferences(local, samples), ['42'])
  const proof = {
    method: 'platform_recordings' as const,
    reference: { provider: 'ncm', kind: 'recording' as const, idType: 'native', value: '42' },
    sourceIds: ['local-song'],
    samples
  }
  assert.ok(validIdentificationVerification(proof))
  page.items[0].language = 'jpn'
  assert.deepEqual(platformRecordingReferences(local, samples), [])
  delete page.items[0].language
  page.items[0].durationSeconds = 140
  assert.deepEqual(platformRecordingReferences(local, samples), [])
  page.items[0].durationSeconds = 121
  page.items[0].title += ' (Live)'
  assert.deepEqual(platformRecordingReferences(local, samples), [])
  assert.equal(identityName('乾隆與乾燥'), '乾隆与干燥') // phrase-aware OpenCC, not one replacement per glyph
})

test('a verified NCM recording retains unaltered Japanese titles even when the entire title is Kanji', async () => {
  const local = input('東京', '國聲')
  const service = new PlatformIdentificationProvider('ncm', {
    inventory: () => [
      {
        id: 'ncm',
        enabled: true,
        configuration: 'fixture',
        supportedMethods: ['searchRecordingIdentities']
      }
    ],
    search: async () => {
      throw Error('unexpected fallback search')
    },
    recordingSearch: async () => ({
      total: 1,
      items: [
        {
          id: '42',
          title: '東京',
          language: 'ja',
          durationSeconds: 121,
          artists: [{ id: '8', name: '國聲' }],
          album: { id: '7', title: '八度空间' }
        }
      ]
    })
  })
  const p = (await service.recall(local, signal)).proposals[0]
  assert.equal(p.evidence.verification?.method, 'platform_recordings')
  assert.deepEqual([p.name, p.summary, p.evidence.nameComparison?.preserve], ['東京', '國聲', true])
})

test('source language arriving in album details restores the original spelling before verification', async () => {
  const local = input('东京', '国声', 'release')
  const s = local.sources![0]
  s.albumCohort = 'one'
  const n = { value: 1, origin: 'audio_tag' as const }
  Object.assign(s.tags, {
    album: { value: '东京', origin: 'audio_tag' },
    trackNumber: n,
    trackTotal: n,
    discNumber: n,
    discTotal: n
  })
  const music = new PlatformIdentificationProvider('ncm', {
    inventory: () => [
      {
        id: 'ncm',
        enabled: true,
        configuration: 'fixture',
        supportedMethods: ['searchAlbums', 'fetchAlbumIdentity']
      }
    ],
    search: async () => ({ total: 1, items: [{ id: '7', name: '東京', artist: '國聲' }] }),
    albumIdentity: async () => ({
      schemaVersion: 1,
      id: '7',
      language: 'ja',
      provider: 'ncm',
      title: '東京',
      artists: [{ name: '國聲' }],
      trackCount: 1,
      complete: true,
      tracks: [
        {
          id: '42',
          title: '东京',
          artists: [{ name: '国声' }],
          durationSeconds: 121,
          disc: 1,
          position: 1,
          isrcs: []
        }
      ]
    })
  })
  const p = (await music.recall(local, signal)).proposals[0]
  assert.deepEqual([p.name, p.summary], ['東京', '國聲'])
  assert.ok(p.evidence.conflicts.includes('name'))
  assert.ok(!p.evidence.matches.includes('name'))
  assert.equal(p.evidence.verification, undefined)
})

test('legacy receipts only clear evidenced script-only disagreements, without borrowing newer tags', () => {
  const local = input('我的快乐时代', '陈奕迅')
  local.version = JSON.stringify([1, 'recording', local.name, local.artist, ['local-song']])
  const c: IdentificationCandidate = {
    id: 'old',
    entityId: 'x',
    kind: 'recording',
    provider: 'ncm',
    matcherVersion: 'old',
    name: '我的快樂時代',
    summary: '陳奕迅',
    references: [],
    state: 'rejected',
    suppressed: true,
    createdAt: 1,
    updatedAt: 1,
    inputVersion: local.version,
    linkRevision: 0,
    revision: 3,
    evidence: {
      origin: 'search',
      incomplete: true,
      provenance: '{}',
      matches: [],
      missing: ['verified_identity'],
      conflicts: ['name', 'raw_title', 'artist_credit', 'isrc', 'duration']
    }
  }
  const next = reviewRetainedNames(c, { ...local, version: 'new' })
  assert.deepEqual(next.evidence.conflicts, ['raw_title', 'isrc', 'duration'])
  assert.deepEqual(next.evidence.nameComparison?.resolvedConflicts, ['name', 'artist_credit'])
  assert.equal(next.suppressed, true)
  assert.equal(next.state, 'rejected')
  assert.deepEqual(next.evidence.missing, ['verified_identity'])
  assert.equal(next.evidence.verification, undefined)
  const jp = reviewRetainedNames(
    { ...c, evidence: { ...c.evidence, provenance: '{"language":"ja"}' } },
    local
  )
  assert.deepEqual(
    [jp.name, jp.summary, jp.evidence.conflicts],
    [c.name, c.summary, c.evidence.conflicts]
  )
  const unrelated = reviewRetainedNames({ ...c, name: '東京' }, local)
  assert.equal(unrelated.name, '東京') // Chinese credit does not establish the language of an unrelated old title.
  assert.ok(unrelated.evidence.conflicts.includes('name'))
  const same = reviewRetainedNames({ ...c, name: local.name }, local)
  assert.ok(same.evidence.conflicts.includes('name'))
})

test('album-member candidates use the same script guard and retain their native or MBID references', () => {
  const child = input('我的快乐时代', '陈奕迅')
  const s = child.sources![0],
    ordinal = { value: 1, origin: 'audio_tag' as const }
  s.tags.trackNumber = ordinal
  s.tags.discNumber = ordinal
  const parent = { ...child, kind: 'release' as const, name: '八度空间' }
  for (const [provider, id, idType] of [
    ['ncm', '42', 'native'],
    ['musicbrainz', mbid, 'mbid']
  ]) {
    for (const preserve of [false, true]) {
      const a = albumMemberProposals(
        child,
        parent,
        [
          {
            id: 'album',
            preserveNameScript: preserve,
            tracks: [
              {
                id,
                disc: 1,
                position: 1,
                title: '我的快樂時代',
                artists: [{ name: '陳奕迅' }]
              }
            ]
          }
        ],
        { provider, idType },
        { entityId: 'e', candidateId: 'c', historySeq: 1, linkRevision: 1 }
      )
      const p = a.proposals[0]
      assert.equal(p.name, preserve ? '我的快樂時代' : '我的快乐时代')
      assert.deepEqual(p.evidence.conflicts, preserve ? ['member_name'] : [])
      assert.equal(p.references[0].value, provider === 'ncm' ? 'ncm:42' : id)
    }
  }
})
