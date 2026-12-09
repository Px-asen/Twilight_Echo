// The same portable resolver used by the Electron owner, with native provider and media ports.
import { TrackMovieResolver } from '../../src/core/playback/trackMovieResolver.ts'
import { createBilibiliMvResolver } from '../../src/core/playback/bilibiliMvResolver.ts'

let sequence = 0
let current
let inventory = []
async function call(op, value, signal) {
  signal?.throwIfAborted()
  const id = ++sequence
  const cancel = () => globalThis.__movieAbort(id)
  const pending = globalThis.__movieCall(id, op, JSON.stringify(value))
  signal?.addEventListener('abort', cancel, { once: true })
  try {
    const reply = JSON.parse(await pending)
    signal?.throwIfAborted()
    if (reply.error) throw Error(reply.error)
    return reply.result
  } finally {
    signal?.removeEventListener('abort', cancel)
  }
}
const bili = createBilibiliMvResolver({
  async fetch(url, init) {
    const r = await call('http', { url: String(url), headers: init.headers }, init.signal)
    return { ok: r.status >= 200 && r.status < 300, status: r.status, json: async () => r.data }
  },
  protectResult: (raw, signal) => call('grant', raw, signal)
})
const movies = new TrackMovieResolver({
  listProviderIds: () => inventory.map((p) => p.id),
  supportedMethods: (id) => inventory.find((p) => p.id === id)?.methods ?? [],
  callProvider: (providerId, method, args, signal) =>
    call('provider', { providerId, method, args }, signal),
  resolveBilibiliMv: (track, options, signal) => bili.resolveTrackMv(track, options, signal),
  failed() {
    // An unsuccessful alternative is not the final result: continue to the next provider.
  }
})
globalThis.__movieAct = async (op, payload) => {
  try {
    const q = JSON.parse(payload)
    if (op === 'stop' || op === 'cancel') {
      if (op === 'stop' || current?.request === q.request) current?.controller.abort()
      if (op === 'stop') movies.clear()
      return JSON.stringify({ result: null })
    }
    if (op !== 'resolve') throw Error('Unsupported movie action')
    current?.controller.abort()
    const controller = new AbortController()
    current = { request: q.request, controller }
    try {
      inventory = await call('inventory', null, controller.signal)
      const stream = await movies.resolve(q.track, q.options, controller.signal)
      controller.signal.throwIfAborted()
      return JSON.stringify({ result: stream })
    } finally {
      if (current?.controller === controller) current = undefined
    }
  } catch (e) {
    return JSON.stringify({
      error: e?.name === 'AbortError' ? 'MV request cancelled' : 'MV lookup failed'
    })
  }
}
