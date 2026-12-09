import assert from 'node:assert/strict'
import test from 'node:test'
import { EventEmitter, once } from 'node:events'
import { randomUUID } from 'node:crypto'
import { CorePlaylistPreviews, type CorePlaylistPreviewsOptions } from './previews.ts'
import { createPlaylistReader, type PlaylistReaderPorts } from './reader.ts'
import type { PlaylistImportDocument } from '../../shared/externalPlaylist.ts'
import type { Playlist } from '../../shared/playlists.ts'
import { readPlaylistImportFile } from './readFile.ts'
import { mkdtemp, writeFile, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'

const link = 'https://music.163.com/playlist?id=7'
const document = (): PlaylistImportDocument => ({
  name: 'Preview',
  complete: true,
  warnings: [],
  source: { kind: 'file', label: 'Fixture' },
  songs: [
    { title: 'Repeat', platform: 'ncm', platformId: '7' },
    { title: 'Repeat', platform: 'ncm', platformId: '7' }
  ]
})
function fixture(
  t: test.TestContext,
  ports: Partial<PlaylistReaderPorts> = {},
  extra: Partial<CorePlaylistPreviewsOptions> = {}
) {
  const events = new EventEmitter(),
    saved: Playlist[] = []
  const previews = new CorePlaylistPreviews({
    now: () => 1000,
    newId: randomUUID,
    reader: createPlaylistReader({
      providers: () => [],
      resolveShortLink: async () => ({ platform: 'ncm', id: '7', url: link }),
      readPage: async () => ({ songs: document().songs, total: 2, nextOffset: 2, hasMore: false }),
      ...ports
    }),
    chooseFile: async () => 'selected-file',
    readFile: async () => document(),
    save: async (playlist) => {
      saved.push(playlist)
      return { id: playlist.id, revision: 3 }
    },
    changed: () => events.emit('change'),
    reconcile() {},
    ...extra
  })
  t.after(() => previews.shutdown())
  const wait = async (predicate: () => boolean) => {
    while (!predicate()) await once(events, 'change')
  }
  return { previews, saved, wait, events }
}

test('full reads keep duplicate occurrences transient; credentials never enter preview projections or the saved playlist', async (t) => {
  const pages: number[] = [],
    token = 'secret-one-shot-token'
  const f = fixture(t, {
    readPage: async (request) => {
      assert.equal(request.credentials?.accessToken, token)
      pages.push(request.offset)
      return {
        songs: [document().songs[0]],
        total: 2,
        nextOffset: request.offset + 1,
        hasMore: request.offset === 0
      }
    }
  })
  const started = f.previews.start(link, { accessToken: token })
  await f.wait(() => !f.previews.status(started.id).reading)
  const status = f.previews.status(started.id),
    page = f.previews.page(started.id, status.revision)
  assert.deepEqual(pages, [0, 1])
  assert.equal(status.complete, true)
  assert.equal(f.saved.length, 0)
  assert.notEqual(page.items[0].id, page.items[1].id)
  assert.doesNotMatch(JSON.stringify({ status, page }), new RegExp(token))
  const result = await f.previews.save({
    id: status.id,
    revision: status.revision,
    playlistsRevision: 2
  })
  assert.equal(result.id, status.id)
  assert.deepEqual(
    f.saved[0].imported!.entries.map((e) => e.entryId),
    page.items.map((e) => e.id)
  )
  assert.doesNotMatch(JSON.stringify(f.saved), new RegExp(token))
  assert.equal(f.previews.list().total, 0)
})

test('explicit read cancellation retains incomplete entries and refuses Save', async (t) => {
  let entered!: () => void
  const secondPage = new Promise<void>((resolve) => {
    entered = resolve
  })
  const f = fixture(t, {
    readPage: async (request, signal) => {
      if (request.offset) {
        entered()
        return new Promise((_resolve, reject) =>
          signal.addEventListener('abort', () => reject(signal.reason), { once: true })
        )
      }
      return { songs: [document().songs[0]], total: 2, nextOffset: 1, hasMore: true }
    }
  })
  const { id } = f.previews.start(link)
  await secondPage
  await f.previews.cancel(id)
  const status = f.previews.status(id)
  assert.equal(status.complete, false)
  assert.equal(status.count, 1)
  assert.match(status.error!, /取消/)
  await assert.rejects(
    f.previews.save({ id, revision: status.revision, playlistsRevision: 0 }),
    /完整读取/
  )
  assert.equal(f.saved.length, 0)
  await f.previews.discard(id, status.revision)
  assert.equal(f.previews.list().total, 0)
})

test('a provider changing its exact total and a final incomplete page both fail the full-read fence', async (t) => {
  for (const provider of [true, false]) {
    const read = async (_id: string, offset: number) => ({
      songs: [document().songs[0]],
      total: offset ? 3 : 2,
      nextOffset: offset + 1,
      hasMore: offset === 0
    })
    const f = fixture(
      t,
      provider
        ? { providers: () => [{ id: 'ncm', readPlaylistImportPage: read }] }
        : { readPage: (request) => read('', request.offset) }
    )
    const { id } = f.previews.start(link)
    await f.wait(() => !f.previews.status(id).reading)
    assert.equal(f.previews.status(id).complete, false)
    assert.match(f.previews.status(id).error!, provider ? /发生变化/ : /不完整/)
    assert.equal(f.saved.length, 0)
  }
})

test('file mapping is atomic, keeps matching duplicate IDs, and fences old matcher results after reconfiguration and binding', async (t) => {
  const doc = document()
  doc.columns = ['Title', 'Path']
  doc.table = {
    columns: doc.columns,
    rows: [
      ['Repeat', 'C:/one.flac'],
      ['Repeat', 'C:/one.flac']
    ]
  }
  doc.songs = [
    { title: 'Repeat', locations: ['C:/one.flac'] },
    { title: 'Repeat', locations: ['C:/one.flac'] }
  ]
  const f = fixture(t, {}, { readFile: async () => doc })
  const status = (await f.previews.file(new AbortController().signal))!,
    before = f.previews.read(status.id)!
  const ids = before.entries.map((e) => e.entryId),
    generation = before.generation
  assert.throws(
    () =>
      f.previews.configure({
        id: status.id,
        revision: status.revision,
        name: 'Do not publish',
        columns: { title: 99 }
      }),
    /列编号/
  )
  assert.equal(f.previews.status(status.id).name, 'Preview')
  const configured = f.previews.configure({
    id: status.id,
    revision: status.revision,
    columns: { title: 0, location: 1 }
  })
  assert.deepEqual(
    f.previews.read(status.id)!.entries.map((e) => e.entryId),
    ids
  )
  await f.previews.apply(status.id, generation, [
    { entryId: ids[0], revision: 0, resolution: { state: 'missing' } }
  ])
  assert.equal(f.previews.read(status.id)!.entries[0].resolution.state, 'pending')
  f.previews.bind(status.id, configured.revision, ids[0], null)
  await f.previews.apply(status.id, f.previews.read(status.id)!.generation, [
    { entryId: ids[0], revision: 0, resolution: { state: 'missing' } }
  ])
  assert.equal(f.previews.read(status.id)!.entries[0].resolution.state, 'pending')
  assert.doesNotMatch(
    JSON.stringify(f.previews.page(status.id, f.previews.status(status.id).revision)),
    /C:\/one|locations|filePath/
  )
})

test('file choices are confirmed per staged document and a rejected edit cannot replace them', async (t) => {
  const doc = document()
  doc.table = { columns: ['Title', 'Alternate', 'Performer'], rows: [['One', 'Red', 'Mira']] }
  doc.columns = doc.table.columns
  const f = fixture(t, {}, { readFile: async () => doc })
  const a = (await f.previews.file(new AbortController().signal))!
  const b = (await f.previews.file(new AbortController().signal))!
  assert.throws(() => f.previews.configure({ id: a.id, revision: a.revision, columns: { artist: 2 } }), /歌名或路径/)
  assert.deepEqual(f.previews.configuration(a.id), {})
  const applied = f.previews.configure({ id: a.id, revision: a.revision, columns: { title: 1, artist: 2 } })
  const clientCopy = f.previews.configuration(a.id)
  clientCopy.columns!.title = 0
  assert.deepEqual(f.previews.configuration(a.id), { columns: { title: 1, artist: 2 } })
  assert.deepEqual(f.previews.configuration(b.id), {})
  assert.throws(() => f.previews.configure({ id: a.id, revision: applied.revision, columns: { title: 99 } }), /列编号/)
  assert.equal(f.previews.page(a.id, applied.revision).items[0].original.title, 'Red')
  assert.deepEqual(f.previews.configuration(a.id), { columns: { title: 1, artist: 2 } })
  await f.previews.discard(a.id, applied.revision)
  assert.throws(() => f.previews.configuration(a.id), /不存在/)
})

test('a file choice accepts only intervening resolver progress, never a user edit or a consumed preview', async (t) => {
  const doc = document()
  doc.table = { columns: ['Title', 'Other'], rows: [['One', 'Two']] }
  doc.columns = doc.table.columns
  const f = fixture(t, {}, { readFile: async () => doc })
  const a = (await f.previews.file(new AbortController().signal))!
  const data = f.previews.read(a.id)!
  const entry = data.entries[0]
  await f.previews.apply(a.id, data.generation, [
    { entryId: entry.entryId, revision: entry.revision, resolution: { state: 'missing' } }
  ])
  const choose = { id: a.id, revision: a.revision, columns: { title: 1 } }
  assert.throws(() => f.previews.configure(choose), /已更新/)
  const selected = f.previews.configure(f.previews.withFileMatchingProgress(choose))
  assert.equal(f.previews.page(a.id, selected.revision).items[0].original.title, 'Two')
  assert.throws(() => f.previews.configure(f.previews.withFileMatchingProgress({ ...choose, columns: { title: 0 } })), /已更新/)
  const afterBind = f.previews.bind(a.id, selected.revision, f.previews.read(a.id)!.entries[0].entryId, null)
  assert.throws(() => f.previews.configure(f.previews.withFileMatchingProgress({ ...choose, revision: selected.revision })), /已更新/)
  await f.previews.save({ id: a.id, revision: afterBind.revision, playlistsRevision: 0 })
  assert.throws(() => f.previews.configure(f.previews.withFileMatchingProgress(choose)), /不存在/)
  const b = (await f.previews.file(new AbortController().signal))!
  assert.notEqual(b.id, a.id)
  await f.previews.discard(b.id, b.revision)
  assert.throws(() => f.previews.configure(f.previews.withFileMatchingProgress({ ...choose, id: b.id, revision: b.revision })), /不存在/)
})

test('a ready file can be saved or discarded after matching, but not after a newer human choice', async (t) => {
  const f = fixture(t)
  const open = () => f.previews.file(new AbortController().signal).then(p => p!)
  async function match(id: string) {
    const data = f.previews.read(id)!
    const item = data.entries[0]
    await f.previews.apply(id, data.generation, [
      { entryId: item.entryId, revision: item.revision, resolution: { state: 'missing' } }
    ])
  }
  const a = await open()
  await match(a.id)
  const request = { id: a.id, revision: a.revision, playlistsRevision: 0 }
  await assert.rejects(f.previews.save(request), /已更新/)
  await f.previews.save(f.previews.withFileMatchingProgress(request))
  assert.equal(f.saved[0].imported!.entries[0].resolution.state, 'missing')
  const b = await open()
  await match(b.id)
  const current = f.previews.withFileMatchingProgress({ id: b.id, revision: b.revision })
  const renamed = f.previews.configure({ ...current, name: 'A newer edit' })
  const stale = f.previews.withFileMatchingProgress({ id: b.id, revision: b.revision })
  await assert.rejects(f.previews.discard(stale.id, stale.revision), /已更新/)
  await assert.rejects(f.previews.save({ ...stale, playlistsRevision: 0 }), /已更新/)
  await f.previews.discard(b.id, renamed.revision)
  const c = await open()
  await match(c.id)
  const removable = f.previews.withFileMatchingProgress({ id: c.id, revision: c.revision })
  await f.previews.discard(removable.id, removable.revision)
  assert.equal(f.saved.length, 1)
})

test('Save joins the real commit, prevents concurrent edits, and leaves a failed save available for explicit retry', async (t) => {
  let release!: () => void,
    attempts = 0
  const ack = new Promise<void>((resolve) => {
    release = resolve
  })
  const f = fixture(
    t,
    {},
    {
      save: async (playlist) => {
        attempts++
        if (attempts === 1) throw Error('disk unavailable')
        await ack
        return { id: playlist.id, revision: 1 }
      }
    }
  )
  let p = (await f.previews.file(new AbortController().signal))!
  await assert.rejects(
    f.previews.save({ id: p.id, revision: p.revision, playlistsRevision: 0 }),
    /disk unavailable/
  )
  p = f.previews.status(p.id)
  assert.equal(p.saving, false)
  const work = f.previews.save({ id: p.id, revision: p.revision, playlistsRevision: 0 })
  assert.equal(f.previews.status(p.id).saving, true)
  assert.throws(
    () => f.previews.configure({ id: p.id, revision: p.revision, name: 'stale' }),
    (e: { code: string }) => e.code === 'STALE_REVISION'
  )
  await assert.rejects(
    f.previews.discard(p.id, f.previews.status(p.id).revision),
    (e: { code: string }) => e.code === 'BUSY'
  )
  release()
  await work
  assert.equal(f.previews.list().total, 0)
  assert.equal(attempts, 2)
})

test('selected files use the real portable parser and keep cancelled selection out of transient state', async (t) => {
  const directory = await mkdtemp(join(tmpdir(), 'twilight-core-import-file-'))
  t.after(() => rm(directory, { recursive: true, force: true }))
  const file = join(directory, 'repeat.m3u8')
  await writeFile(
    file,
    '#EXTM3U\n#EXTINF:123,Artist - First\none.flac\n#EXTINF:123,Artist - First\none.flac\n'
  )
  const f = fixture(t, {}, { chooseFile: async () => file, readFile: readPlaylistImportFile })
  const status = (await f.previews.file(new AbortController().signal))!
  assert.equal(status.count, 2)
  assert.equal(status.complete, true)
  assert.equal(
    f.previews.read(status.id)!.entries[0].original.locations![0],
    join(directory, 'one.flac')
  )
  const cancel = fixture(t, {}, { chooseFile: async () => null })
  assert.equal(await cancel.previews.file(new AbortController().signal), null)
  assert.equal(cancel.previews.list().total, 0)
})

test('preview choices and occurrence pages stay bounded, with stable indices for large exported files', async (t) => {
  const doc = document()
  doc.total = 1
  doc.columns = Array.from({ length: 405 }, (_, i) => `Column ${i}`)
  doc.playlists = Array.from({ length: 405 }, (_, i) => ({ name: `List ${i}`, songs: doc.songs }))
  const f = fixture(t, {}, { readFile: async () => doc })
  const p = (await f.previews.file(new AbortController().signal))!
  assert.equal(p.columnCount, 405)
  assert.equal(p.playlistCount, 405)
  assert.equal(Object.hasOwn(p, 'playlists'), false)
  assert.equal(f.previews.choices(p.id, p.revision, 'columns').items.length, 200)
  assert.equal(f.previews.choices(p.id, p.revision, 'playlists', 400).items[4].index, 404)
  const selected = f.previews.configure({ id: p.id, revision: p.revision, playlistIndex: 404 })
  assert.equal(selected.name, 'List 404')
  assert.equal(selected.total, selected.count)
  assert.equal(selected.total, 2)
  assert.throws(
    () => f.previews.choices(p.id, p.revision, 'columns'),
    (e: { code: string }) => e.code === 'STALE_REVISION'
  )
  await f.previews.save({ id: p.id, revision: selected.revision, playlistsRevision: 0 })
  assert.equal(f.saved[0].imported!.expectedTotal, f.saved[0].imported!.entries.length)
})

test('discard removes its authority before awaiting read cancellation, so a concurrent Save cannot publish it', async (t) => {
  const f = fixture(t)
  const p = (await f.previews.file(new AbortController().signal))!
  const discard = f.previews.discard(p.id, p.revision)
  await assert.rejects(
    f.previews.save({ id: p.id, revision: p.revision, playlistsRevision: 0 }),
    /不存在/
  )
  await discard
  assert.equal(f.saved.length, 0)
})
