// Immutable first-party coordinator. The Rust host supplies bounded SQL queries, an opaque
// file-picker grant and provider methods; user-entered tokens never reach installed providers.
import { CorePlaylistPreviews } from '../../src/core/playlists/previews.ts'
import {
  parsePlaylistDocument,
  createPlaylistDocumentWriter,
  findPlaylistRelocations
} from '../../src/shared/playlistLifecycle.ts'
const exportWriters = new Map()
import { CorePlaylistImportJobs } from '../../src/core/playlists/importJobs.ts'
import { createPlaylistReader } from '../../src/core/playlists/reader.ts'
import {
  readOfficialPlaylistPage,
  resolveNeteaseShortPlaylistLink
} from '../../src/core/playlists/platformReader.ts'
import { createExternalPlaylistCommands } from '../../src/core/playlists/externalController.ts'
import {
  importSongKey,
  recognizePlaylistLink,
  IMPORT_PLATFORM_NAMES
} from '../../src/shared/externalPlaylist.ts'
import { strictImportCandidate } from '../../src/shared/playlistImportMatching.ts'
import { toPlaylistTrackSnapshot } from '../../src/core/playlists/data.ts'
import { trackMatching } from './track-matching.js'

let seq = 0,
  inventory = [],
  file = null,
  jobs,
  previews,
  activeDetail = null
const saved = new Map()
let writes = Promise.resolve()
function edit(fn) {
  const result = writes.then(fn, fn)
  writes = result.catch(() => {})
  return result
}
const uuid = () => globalThis.__importNewId()
globalThis.crypto.randomUUID = uuid
async function port(op, value = {}, signal) {
  signal?.throwIfAborted()
  const id = ++seq
  const result = globalThis.__importCall(id, op, JSON.stringify(value))
  const abort = () => globalThis.__importAbort(id)
  signal?.addEventListener('abort', abort, { once: true })
  try {
    const out = JSON.parse(await result)
    signal?.throwIfAborted()
    if (out.error) throw Error(out.error)
    return out.result
  } finally {
    signal?.removeEventListener('abort', abort)
  }
}
function bridge(p) {
  return {
    id: p.id,
    isEnabled: async () => inventory.some((v) => v.id === p.id && v.pluginId === p.pluginId),
    getPlaybackUrl: p.methods.includes('getPlaybackUrl') || undefined,
    searchSongs: p.methods.includes('searchSongs')
      ? async (q, n, offset, { signal }) =>
          port(
            'provider',
            { provider: p.id, plugin: p.pluginId, method: 'searchSongs', args: [q, n, offset] },
            signal
          )
      : undefined,
    readPlaylistImportPage: p.methods.includes('readPlaylistImportPage')
      ? async (id, off, lim, { signal }) =>
          port(
            'provider',
            {
              provider: p.id,
              plugin: p.pluginId,
              method: 'readPlaylistImportPage',
              args: [id, off, lim]
            },
            signal
          )
      : undefined
  }
}
const refreshSources = async () => {
  inventory = await port('sources')
}
async function http(url, options) {
  const response = await port(
    'http',
    {
      url: String(url),
      method: options.method || 'GET',
      headers: options.headers || {},
      redirect: options.redirect
    },
    options.signal
  )
  return {
    ok: response.status >= 200 && response.status < 300,
    status: response.status,
    headers: { get: (key) => (key.toLowerCase() === 'location' ? response.location : null) },
    text: async () => response.body
  }
}
const reader = createPlaylistReader({
  providers: async () => {
    await refreshSources()
    return inventory.map(bridge)
  },
  resolveShortLink: (u, s) => resolveNeteaseShortPlaylistLink(u, http, s),
  readPage: (q, s) => readOfficialPlaylistPage(q, http, s)
})
const controllers = (items) =>
  createExternalPlaylistCommands({
    runtime: { now: Date.now, newId: uuid, notify: () => {} },
    playlists: items,
    clonePlaylistSnapshot: () => [],
    queuePlaylistPersistence: () => {}
  })
const read = (id) => previews.read(id) ?? saved.get(id)?.imported
const getSaved = async (id) => {
  const doc = await port('document', { id })
  if (!doc) throw Error('外部歌单已被删除')
  saved.set(id, doc)
  return doc
}
async function savePreview(doc, command, signal) {
  const ctx = await port('context', { id: command.target?.id }, signal)
  if (command.playlistsRevision !== ctx.revision) throw Error('歌单库已更新，请重新确认')
  const list = { value: ctx.descriptors.map((p) => (ctx.target?.id === p.id ? ctx.target : p)) }
  const c = controllers(list)
  let id
  if (command.target) {
    const original = ctx.target
    if (original?.imported?.generation !== command.target.generation)
      throw Error('歌单在预览期间被修改，请重新读取后更新')
    const data = doc.imported
    id = c.refreshExternalPlaylist(
      original.id,
      {
        name: doc.name,
        source: data.source,
        songs: data.entries.map((e) => e.original),
        warnings: [],
        complete: data.complete,
        total: data.expectedTotal
      },
      command.target.overwrite
    )
    const target = list.value.find((p) => p.id === id).imported
    const buckets = new Map()
    for (const e of data.entries) {
      const key = importSongKey(e.original)
      let b = buckets.get(key)
      if (!b) buckets.set(key, (b = { items: [], i: 0 }))
      b.items.push(e)
    }
    const updates = []
    for (const e of target.entries) {
      const b = buckets.get(importSongKey(e.original)),
        m = b?.items[b.i++]
      if (m?.manualBinding) c.bindExternalEntry(id, e.entryId, m.manualBinding)
      if (m && (m.manualBinding || e.resolution.state === 'pending'))
        updates.push({
          entryId: e.entryId,
          revision: e.revision + (m.manualBinding ? 1 : 0),
          resolution: m.resolution
        })
    }
    if (updates.length) c.applyExternalResolutions(id, target.generation, updates)
  } else {
    id = c.adoptExternalPlaylist(doc)
  }
  const complete = list.value.find((p) => p.id === id)
  const result = await port(
    'commit',
    {
      doc: complete,
      expected: ctx.revision,
      target: command.target?.id === id ? command.target.id : null
    },
    signal
  )
  saved.set(id, complete)
  return result
}
previews = new CorePlaylistPreviews({
  now: Date.now,
  newId: uuid,
  reader,
  chooseFile: async () => file,
  readFile: (key, s) => port('file', { key }, s),
  save: savePreview,
  changed: () => {},
  reconcile: () => jobs.reconcile()
})
const providers = {
  list: () => inventory.map(bridge),
  get: (id) => inventory.map(bridge).find((p) => p.id === id)
}
const delay = (ms, signal) =>
  new Promise((resolve, reject) => {
    signal?.throwIfAborted()
    const stop = () => {
      clearTimeout(h)
      reject(Error('已取消'))
    }
    const h = setTimeout(() => {
      signal?.removeEventListener('abort', stop)
      resolve()
    }, ms)
    signal?.addEventListener('abort', stop, { once: true })
  })
jobs = new CorePlaylistImportJobs({
  read,
  ids: () => [...new Set([...previews.ids(), ...saved.keys()])],
  providers,
  delay,
  now: Date.now,
  changed: () => {
    Promise.resolve()
      .then(drain)
      .catch(() => {})
  },
  failed: () => {},
  authorizeLocal: (t) => port('authorize', { id: t.id, path: t.filePath }),
  localCandidates: async (song, signal) => {
    const exact = await port(
      'paths',
      { paths: (song.locations ?? []).filter((p) => !/^https?:/i.test(p)).slice(0, 200) },
      signal
    )
    if (exact.track) return { exactPath: exact.track, candidates: [] }
    let offset = 0
    const candidates = []
    if (song.title)
      for (;;) {
        const page = await port(
          'local',
          { query: song.title, revision: exact.revision, offset, limit: 200 },
          signal
        )
        for (const t of page.items)
          if (
            strictImportCandidate(song, t) &&
            (await port('authorize', { id: t.id, path: t.filePath }, signal))
          ) {
            candidates.push(t)
            if (candidates.length > 1) return { candidates, ambiguous: true }
          }
        offset += page.items.length
        if (offset >= page.total) break
        if (!page.items.length) throw Error('本地曲库匹配分页中断')
      }
    return { candidates }
  },
  apply: async (id, generation, updates) => {
    if (previews.has(id)) return previews.apply(id, generation, updates)
    return edit(async () => {
      const doc = saved.get(id)
      if (!doc || doc.imported.generation !== generation) return
      updates = updates.map((u) =>
        u.resolution.track
          ? {
              ...u,
              resolution: { ...u.resolution, track: toPlaylistTrackSnapshot(u.resolution.track) }
            }
          : u
      )
      const changed = await port('apply', { id, generation, updates })
      if (!changed) {
        saved.delete(id)
        return
      }
      const map = new Map(updates.map((e) => [e.entryId, e]))
      for (const e of doc.imported.entries) {
        const u = map.get(e.entryId)
        if (u?.revision === e.revision)
          e.resolution = {
            ...u.resolution,
            ...(u.resolution.track ? { track: toPlaylistTrackSnapshot(u.resolution.track) } : {})
          }
      }
    })
  }
})
let editor = null
let editIntent = 0
function editStage(id, intent) {
  if (intent !== editIntent) return snapshot(id)
  editor = id ? { id, lease: uuid() } : null
  return snapshot(id)
}
function checkEditor(arg) {
  if (arg.editLease !== undefined && (!editor || editor.id !== arg.id || editor.lease !== arg.editLease))
    throw Error('暂存歌单已替换，请重新打开当前预览')
}
function confirmedCommand(arg) {
  checkEditor(arg)
  return arg.editLease === undefined ? arg : previews.withFileMatchingProgress(arg)
}
const snapshot = (id) => {
  if (!id || !previews.has(id)) return null
  const p = previews.status(id)
  return {
    preview: p,
    configuration: previews.configuration(id),
    editLease: editor?.id === id ? editor.lease : null,
    rows: previews.page(id, p.revision, 0, 8).items,
    columns: previews.choices(id, p.revision, 'columns', 0, 200).items,
    lists: previews.choices(id, p.revision, 'playlists', 0, 200).items
  }
}
let backlog = [],
  draining = false,
  stopped = false,
  forceBacklog = false
async function drain() {
  if (draining || stopped) return
  draining = true
  try {
    for (const [id] of saved)
      if (
        id !== activeDetail &&
        !jobs.status(id)?.running &&
        !saved.get(id)?.imported.entries.some((e) => e.resolution.state === 'pending')
      )
        saved.delete(id)
    while (![...saved.keys()].some((id) => jobs.status(id)?.running) && backlog.length) {
      const id = backlog.shift(),
        doc = await port('document', { id })
      if (!doc) continue
      saved.set(id, doc)
      if (forceBacklog) jobs.start(id, true)
      else jobs.reconcile()
    }
  } finally {
    draining = false
  }
}
function shareInput(raw) {
  const m = String(raw || '')
    .trim()
    .replace(/https\\:\/\//gi, 'https://')
    .match(/https?:\/\/[^\s<>"，。]+/i)
  if (m) {
    const u = new URL(m[0])
    if (
      u.username ||
      u.password ||
      ['access_token', 'developer_token', 'user_token', 'password'].some((k) =>
        u.searchParams.has(k)
      )
    )
      throw Error('请在本次读取授权中输入令牌，不要把凭据放进分享链接')
  }
  return raw
}
async function act(op, arg) {
  switch (op) {
    case 'boot':
      await refreshSources()
      jobs.activate()
      forceBacklog = false
      backlog = await port('pendingIds')
      await drain()
      return true
    case 'recognize':
      try {
        return recognizePlaylistLink(arg.link).platform
      } catch {
        return null
      }
    case 'track-snapshot':
      return toPlaylistTrackSnapshot(arg)
    case 'track-metadata-queries':
    case 'track-rate-limited':
    case 'track-best-match':
    case 'track-metadata-patch':
      return trackMatching(op, arg)
    case 'manual-read':
      return parsePlaylistDocument(arg.text, arg.name)
    case 'manual-relocate':
      return findPlaylistRelocations(arg.missing, arg.candidates)
    case 'manual-export-begin':
      exportWriters.set(arg.key, createPlaylistDocumentWriter(arg.format))
      return true
    case 'manual-export-rows':
      for (const t of arg.rows) exportWriters.get(arg.key).append(t)
      return true
    case 'manual-export-end': {
      const writer = exportWriters.get(arg.key)
      exportWriters.delete(arg.key)
      return arg.cancel ? null : writer.finish()
    }
    case 'enter': {
      const intent = ++editIntent
      const target = arg.target ? await getSaved(arg.target) : null
      return {
        stage: editStage(arg.target ? null : previews.ids()[0], intent),
        target: target
          ? {
              id: target.id,
              name: target.name,
              generation: target.imported.generation,
              source: target.imported.source,
              locallyEdited: !!target.imported.locallyEdited
            }
          : null
      }
    }
    case 'status':
      if (previews.has(arg.id) && previews.status(arg.id).revision === arg.since)
        return { unchanged: true }
      return snapshot(arg.id)
    case 'file':
      if (file) throw Error('正在读取文件')
      file = arg.key
      try {
        const intent = ++editIntent
        const p = await previews.file(new AbortController().signal)
        return p ? editStage(p.id, intent) : null
      } finally {
        file = null
      }
    case 'link': {
      const raw = shareInput(arg.link)
      const p = previews.start(raw, arg.credentials)
      return editStage(p.id, ++editIntent)
    }
    case 'cancel':
      checkEditor(arg)
      await previews.cancel(arg.id)
      return snapshot(arg.id)
    case 'discard': {
      const request = confirmedCommand(arg)
      await previews.discard(request.id, request.revision)
      return null
    }
    case 'configure':
      return snapshot(previews.configure(confirmedCommand(arg)).id)
    case 'save':
      return edit(async () => {
        checkEditor(arg)
        const revision = await port('revision')
        const result = await previews.save({ ...confirmedCommand(arg), playlistsRevision: revision })
        jobs.reconcile()
        return result
      })
    case 'detail':
      activeDetail = arg.id
      await getSaved(arg.id)
      jobs.reconcile()
      return detail(arg)
    case 'rows':
      if (arg.since != null && (await port('revision')) === arg.since)
        return { unchanged: true, progress: jobs.status(arg.id) }
      return detail(arg)
    case 'bind':
    case 'remove':
      return edit(async () => {
        const ctx = await port('context', { id: arg.id })
        const doc = ctx.target,
          e = doc?.imported?.entries.find((e) => e.entryId === arg.entryId)
        if (!e || e.revision !== arg.entryRevision || doc.imported.generation !== arg.generation)
          throw Error('条目已变化，请重新选择')
        const items = { value: [doc] },
          c = controllers(items)
        if (op === 'remove') c.removeExternalEntries(arg.id, [arg.entryId])
        else c.bindExternalEntry(arg.id, arg.entryId, arg.track)
        await port('commit', { doc: items.value[0], target: arg.id, expected: ctx.revision })
        saved.set(arg.id, items.value[0])
        if (op === 'bind') jobs.start(arg.id, true, [arg.entryId])
        else jobs.reconcile()
        return true
      })
    case 'match':
      await refreshSources()
      if (!saved.has(arg.id)) await getSaved(arg.id)
      return jobs.start(arg.id, true, arg.entries)
    case 'pause':
      await jobs.stop(arg.id)
      return true
    case 'provider-change':
      await refreshSources()
      for (const id of previews.ids()) jobs.start(id, true)
      forceBacklog = true
      backlog = await port('importedIds')
      await drain()
      return true
    case 'stop':
      stopped = true
      backlog = []
      await jobs.shutdown()
      await previews.shutdown()
      saved.clear()
      return true
    default:
      throw Error('不支持的外部歌单操作')
  }
}
async function detail(arg) {
  const data = await port('detail', arg)
  for (const e of data.rows) {
    const id = e.resolution.track?.source
    if (id)
      e.sourceName = inventory.find((p) => p.id === id)?.name || IMPORT_PLATFORM_NAMES[id] || id
  }
  return { ...data, progress: jobs.status(arg.id) }
}
globalThis.__importAct = async (op, raw) => {
  try {
    return JSON.stringify({ result: await act(op, JSON.parse(raw)) })
  } catch (e) {
    return JSON.stringify({ error: String(e?.message ?? e) })
  }
}
