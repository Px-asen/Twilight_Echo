'use strict'
const fs = require('node:fs'), files = require('node:fs/promises'), path = require('node:path')
const assert = require('node:assert/strict'), { pathToFileURL } = require('node:url')
const { CoreBrowseService, CoreQueueSubmission, buildLibraryQueuePages, CorePlayerPresentationService } = require('./streaming-services.cjs')

exports.prepareProject = project => project
exports.importAsset = () => { throw Error('Live streaming fixture has no theme assets') }
exports.create = async options => {
  const { s, db, snap, profile, file, queue, playback, tracks } = options
  const base = await require('./album-exercise.cjs').create(options)
  let provider
  await (await import(pathToFileURL(file('discovery-provider.mjs')).href)).activate({ twilight: { providers: { register: async value => { provider = value } } } })
  assert.equal(provider.id, 'meridian')
  if(process.env.TWILIGHT_GPUI_STREAMING_KEYFRAMES==='1')require('./streaming-keyframes-provider.cjs')(provider)
  if (process.env.TWILIGHT_GPUI_STREAMING_ENTITIES === '1') require('./streaming-entities-data.cjs')(provider)
  if (process.env.TWILIGHT_GPUI_STREAMING_PARTS === '1') {
    // Production grouping is intentionally enabled only for the Bilibili route.
    // This remains the isolated MIT fixture; no official account is contacted.
    provider.id = 'bili'; provider.name = 'Bilibili 分P参考'
  }
  const methods = Object.keys(provider).filter(key => typeof provider[key] === 'function')
  const registration = { id: provider.id, name: provider.name, capabilities: provider.capabilities, supportedMethods: methods, ui: provider.ui }
  const registrations = [registration]
  const switcher = process.env.TWILIGHT_GPUI_STREAMING_SWITCHER === '1'
  if (switcher) {
    registrations.push({
      ...registration, id: 'meridian-alt', name: 'Harbor Radio',
      ui: { ...provider.ui, icon: 'pi pi-volume-up', color: '#a06053',
        streamingSections: provider.ui.streamingSections.map(section =>
          section.id === 'daily' ? { ...section, title: '港湾日选' } : section) }
    })
  }
  const trace = [], commits = [], batches = [], pending = []
  let serial = 0, mode = 'normal', active = false, current = null, queueSnapshot = null
  const save = () => fs.writeFileSync(file('streaming-service-trace.json'), JSON.stringify({ registration, mode, calls: trace, commits, batches }, null, 2))
  const homeMethods = new Set(['fetchRecommendSongs', 'fetchPersonalFm', 'fetchPrivateContent', 'fetchRecommendPlaylists'])
  const detailMethods = new Set(['fetchPlaylistTracks', 'fetchPlaylistTracksPage'])
  const invoke = async (id, method, args = []) => {
    assert(registrations.some(option => option.id === id), 'unregistered fixture provider ' + id)
    if (typeof provider[method] !== 'function') {
      // Match the production plugin host's unsupported-method RPC response.
      const message = `Provider ${id} does not implement ${method}`
      trace.push({kind:'provider-error',method,args,message}); save()
      throw Error(message)
    }
    const blocked = (mode === 'loading' && homeMethods.has(method)) || (mode === 'detail-loading' && detailMethods.has(method)) || (mode==='library-loading' && method==='fetchUserLibrary')
    if (blocked) await new Promise(resolve => pending.push(resolve))
    if (mode === 'error' && homeMethods.has(method)) throw Error('参考音源暂时离线')
    let result = await provider[method](...args)
    if (process.env.TWILIGHT_GPUI_STREAMING_PARTS === '1' && detailMethods.has(method)) {
      const map = require('./streaming-parts-data.cjs')
      result = Array.isArray(result) ? result.slice(0, 22).map(map) : { ...result, tracks: result.tracks.slice(0, Math.max(0, 22 - Number(args[1] || 0))).map(map), total: 22, hasMore: false, nextOffset: 22 }
    }
    if ((mode === 'empty' && homeMethods.has(method)) || (mode === 'detail-empty' && detailMethods.has(method))) result = Array.isArray(result) ? [] : { ...result, tracks: [], total: 0, hasMore: false, nextOffset: 0 }
    trace.push({ kind: 'provider', providerId: id, method, args, count: Array.isArray(result) ? result.length : result.tracks?.length ?? result.items?.length ?? null })
    save()
    return result
  }
  const browse = new CoreBrowseService({ files, root: path.join(profile, 'streaming-browse'), newId: () => `streaming-browse-${++serial}`, providerContext: () => 'meridian-fixture-account:1', callProvider: invoke })
  const publish = async () => {
    const window = options.window()
    if (window && !window.isDestroyed()) await window.webContents.executeJavaScript('window.compactFixture.publish(' + JSON.stringify(snap()) + ')')
  }
  // The switcher and neutral visual cases never change what is playing. Project the original local
  // occurrence through the real player presentation service, so the measured
  // utility rail contains its heart and uses the same transport order as GPUI.
  const presentation = (switcher || process.env.TWILIGHT_GPUI_STREAMING_VISUAL === '1') ? new CorePlayerPresentationService({
    artwork: async track => ({ cover: track.cover ?? null, coverSource: track.coverSource ?? null }),
    playlists: {
      isFavorite: async track => (await base.command('playlists.favorites', {
        revision: base.playlistRevision(), items: [{kind:'local', id: track.id}]
      })).contains[0],
      toggleFavorite: async () => { throw Error('Favorite writes are outside this visual fixture') }
    },
    supportedMethods: id => registrations.find(option => option.id === id)?.supportedMethods ?? [],
    callProvider: (id, method, args) => invoke(id, method, args),
    // Neither scenario updates this occurrence. Its initial reads resolve
    // before BrowserWindow creation; the renderer reads the final revision.
    changed: () => {},
    failed: error => { throw error }
  }) : null
  if (presentation) {
    presentation.observe(tracks[queue.index] ?? null, queue.occurrenceId)
    playback.playMode = 'listLoop'
  }
  const submissions = new CoreQueueSubmission({
    newId: () => `streaming-submit-${++serial}`,
    schedule: (callback, delay) => { const timer = setTimeout(callback, delay); return () => clearTimeout(timer) },
    resolve: async inputs => inputs.map(input => {
      assert.equal(input.kind, 'provider'); assert.equal(input.track.source, provider.id)
      return { id: input.track.id, snapshot: { ...input.track, filePath: '', fileName: input.track.fileName || input.track.id, size: 0, lyrics: null } }
    }),
    playback: {
      snapshot: () => ({ queue: queueSnapshot }),
      edit: async () => { throw Error('Queue edit is outside this presentation fixture') },
      fromPages: async (produce, start = {}, signal) => {
        queueSnapshot = await buildLibraryQueuePages({
          buildQueue: async command => { if (command.kind === 'append') batches.push(command.items.length); return db.buildLibraryQueue(command) },
          deleteQueue: async (...args) => db.deleteLibraryQueue(...args)
        }, produce, { contentRevision: db.getMetadata().revision, order: 'original', selectedIndex: start.selectedIndex }, { signal })
        const page = db.readLibraryQueue(queueSnapshot.id, queueSnapshot.index, 1)
        const entry = page.items[0]
        current = entry.track
        active = true
        Object.assign(queue, queueSnapshot, { occurrenceId: entry.occurrenceId })
        Object.assign(playback, { state: start.play === false ? 'paused' : 'playing', duration: current.duration, durationSeconds: current.duration, position: 0, positionSec: 0, positionSeconds: 0 })
        const ids = []
        for (let offset = 0; offset < queueSnapshot.total; offset += 200) ids.push(...db.readLibraryQueue(queueSnapshot.id, offset, 200).items.map(item => item.track.id))
        commits.push({ total: queueSnapshot.total, index: queueSnapshot.index, selectedId: current.id, ids, mode: start.mode ?? null })
        save(); await publish()
      }
    }
  })
  const operations = {
    'providers.list': () => registrations,
    'providers.call': request => invoke(request.providerId, request.method, request.args),
    'playlists.favorites': request => process.env.TWILIGHT_GPUI_STREAMING_ACTIONS === '1'
      ? base.command('playlists.favorites', request)
      : ({ revision: base.playlistRevision(), contains: request.items.map(() => false) }),
    'queue.submit': request => submissions.submit('streaming-source', request),
    'queue.page': request => {
      if (!active) return { ...queue, offset: 0, items: [] }
      const page = db.readLibraryQueue(queue.id, request.offset || 0, request.limit || 50)
      return { ...queue, ...page, items: page.items.map(item => ({ ...item, track: s.projectCoreTrack(item.track, item.occurrenceId) })) }
    },
    'playback.play': async () => { playback.state = 'playing'; await publish() },
    'playback.pause': async () => { playback.state = 'paused'; await publish() }
  }
  if (presentation) operations['player.presentation'] = () => presentation.snapshot()
  save()
  return {
    ...base, registration, commits, trace,
    transport: () => ({ state: playback.state, position: playback.position, index: queue.index, occurrence: queue.occurrenceId,
      ...(presentation ? { mode: playback.playMode, favorite: presentation.snapshot().favorite } : {}) }),
    setMode(value) { mode = value; save() },
    release() { mode = 'normal'; for (const resolve of pending.splice(0)) resolve(); save() },
    snapshot: () => ({
      ...(active ? { queue, playback, track: s.projectCoreTrack(current, queue.occurrenceId) } : {}),
      ...(presentation ? { presentationRevision: presentation.getRevision() } : {})
    }),
    handles: name => name.startsWith('browse.') || name in operations || base.handles(name),
    async command(name, payload) {
      if (name.startsWith('browse.')) {
        const result = await browse.execute('streaming-source', { kind: ['browse.page', 'browse.rows', 'browse.context', 'browse.snapshot', 'browse.locate'].includes(name) ? 'query' : 'command', name, payload, epoch: 'preset-shell', requestId: `source-${++serial}` }, new AbortController().signal)
        trace.push({ kind: 'browse', name, request: { id: payload.id, providerId: payload.providerId, providerIds: payload.providerIds, source: payload.source, offset: payload.offset, limit: payload.limit, complete: payload.complete, query: payload.query, count: payload.items?.length, ids: payload.items?.map(item => item.id) }, result: result && { id: result.id, loaded: result.loaded, total: result.total, filteredTotal: result.filteredTotal, count: result.items?.length, offset: result.offset } }); save(); return result
      }
      return name in operations ? operations[name](payload) : base.command(name, payload)
    },
    async shutdown() { await presentation?.shutdown(); await submissions.shutdown(); await browse.shutdown() }
  }
}
