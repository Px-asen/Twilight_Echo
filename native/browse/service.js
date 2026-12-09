// Original portable browsing kernel, using a private temporary page store and the native
// registry. The renderer receives display windows; playback can consume the entire session.
import { CoreBrowseService } from '../../src/core/browse/service.ts'
let next = 0
const requests = new Map(),
  contexts = new Map()
async function port(op, data, signal) {
  signal?.throwIfAborted()
  const id = ++next,
    abort = () => globalThis.__browseAbort(id)
  const promise = globalThis.__browseCall(id, op, JSON.stringify(data))
  signal?.addEventListener('abort', abort, { once: true })
  try {
    const r = JSON.parse(await promise)
    signal?.throwIfAborted()
    if (r.error) throw Error(r.error)
    return r.result
  } finally {
    signal?.removeEventListener('abort', abort)
  }
}
const store = (op, path, ...args) => port('store', { op, path, args })
const browse = new CoreBrowseService({
  root: 'browse',
  newId: () => crypto.randomUUID(),
  providerContext: (id) => contexts.get(id) ?? 'unavailable',
  files: {
    mkdir: (path) => store('mkdir', path),
    readdir: async (path) =>
      (await store('readdir', path)).map((e) => ({ name: e.name, isDirectory: () => e.directory })),
    rm: (path) => store('rm', path),
    readFile: (path) => store('get', path),
    writeFile: (path, value) => store('put', path, value),
    rename: (from, to) => store('rename', from, to)
  },
  callProvider: (providerId, method, args, { signal }) =>
    port('provider', { providerId, method, args, context: contexts.get(providerId) }, signal)
})
globalThis.__browseAct = async (op, input) => {
  const q = JSON.parse(input)
  try {
    if (op === 'stop') {
      for (const c of requests.values()) c.abort()
      await browse.shutdown()
      return '{"result":null}'
    }
    if (op === 'cancel') {
      requests.get(q.request)?.abort()
      return '{"result":null}'
    }
    if (q.provider) {
      const old = contexts.get(q.provider)
      if (old !== undefined && old !== q.context) await browse.invalidateProvider(q.provider)
      contexts.set(q.provider, q.context)
    }
    const c = new AbortController()
    requests.set(q.request, c)
    try {
      return JSON.stringify({
        result: await browse.execute(q.owner, { name: op, payload: q.payload }, c.signal)
      })
    } finally {
      requests.delete(q.request)
    }
  } catch (e) {
    return JSON.stringify({ error: String(e?.message ?? '浏览操作失败').slice(0, 200) })
  }
}
