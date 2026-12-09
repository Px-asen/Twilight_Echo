'use strict'
// Production CorePlaybackSession owns fences, queue adoption, persistence, and explicit Stop.
// This local port sends its native operations to the source checkout's shipped N-API engine.
const { EventEmitter } = require('node:events'),
  { join } = require('node:path'),
  fs = require('node:fs'),
  assert = require('node:assert/strict')
module.exports = async function ({ CorePlaybackSession, LibraryDatabase }, audio, dir, base) {
  const db = new LibraryDatabase(join(dir, 'reference.sqlite'))
  const queues = {}
  for (const [k, v] of Object.entries({
    buildQueue: 'buildLibraryQueue',
    importLegacyPlaybackQueue: 'importLegacyPlaybackQueue',
    restoreNamedPlaybackQueue: 'restoreNamedPlaybackQueue',
    restoreHeartBaseQueue: 'restoreHeartBaseQueue',
    clonePlaybackQueue: 'clonePlaybackQueue',
    extendQueue: 'extendPlaybackQueue',
    replaceSource: 'replacePlaybackQueueSource',
    createQueue: 'createLibraryQueue',
    getQueue: 'getLibraryQueue',
    readQueue: 'readLibraryQueue',
    editQueue: 'editLibraryQueue',
    deleteQueue: 'deleteLibraryQueue',
    syncQueueReferences: 'syncLibraryQueueReferences',
    readNeighbor: 'readLibraryQueueNeighbor'
  }))
    queues[k] = async (...args) => db[v](...args)
  queues.libraryRevision = async () => db.getMetadata().revision
  const engine = new EventEmitter()
  let items = [],
    token = ''
  Object.assign(engine, {
    start: async () => {},
    getPlaybackInfo: async () => JSON.parse(audio.GetPlaybackInfo()),
    getQueueSnapshot: () => items,
    getQueueToken: () => token,
    getPlaybackEnd: () => null,
    loadQueue: async (rows, index) => {
      assert(rows.every((r) => r.source.startsWith(base + '/')))
      audio.LoadQueue(JSON.stringify(rows), index)
      items = rows
      token += ':load'
    },
    play: async (url, pos, guard) => {
      assert(url.startsWith(base + '/'))
      if (guard && !guard()) return { nativeStarted: false, superseded: true }
      audio.Play(url, pos)
      const i = await engine.getPlaybackInfo()
      return {
        nativeStarted: i.state === 'playing' && i.source === url,
        fallbackReason: 'native did not acknowledge station'
      }
    },
    pause: async () => audio.Pause(),
    stop: async () => audio.Stop(),
    seek: async (pos) => audio.Seek(pos),
    setPlaybackRate: async (rate) => audio.SetPlaybackRate(rate),
    setVolume: async (gain) => audio.SetVolume(gain),
    setPlayMode: async (m) => audio.SetPlayMode(m),
    rebindQueue: async () => null,
    setLoopRangeConfirmed: async () => false
  })
  const file = join(dir, 'source-session.json')
  const repository = {
    load: async () => (fs.existsSync(file) ? JSON.parse(fs.readFileSync(file)) : null),
    save: async (data, rev) => {
      const x = { revision: rev + 1, data }
      fs.writeFileSync(file, JSON.stringify(x))
      return x
    },
    clear: async (rev) => ({ revision: rev + 1, data: null })
  }
  const session = new CorePlaybackSession({
    engine,
    queues,
    resolver: {
      resolve: async (t) => {
        assert(t.filePath.startsWith(base + '/'))
        return { source: t.filePath, expiresAt: null }
      }
    },
    authorize: async (source) => {
      assert(source.startsWith(base + '/'))
      return source
    },
    repository,
    resumeMode: () => 'trackAndPosition',
    now: Date.now,
    schedule: (f, t) => {
      const timer = setTimeout(f, t)
      return () => clearTimeout(timer)
    },
    changed: () => undefined,
    fatal(e) {
      console.error(e)
    }
  })
  await session.initialize()
  return { session, db }
}
