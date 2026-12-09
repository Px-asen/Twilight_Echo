import { createMusicExplorationView } from '../../src/renderer/src/components/music-exploration/musicExplorationView.ts'
let next = 1
const pending = new Map(),
  timers = new Map()
let events = [],
  cancelled = []
globalThis.setTimeout = (callback, delay) => {
  const id = next++
  timers.set(id, { callback, at: Date.now() + delay })
  return id
}
globalThis.clearTimeout = (id) => timers.delete(id)
const rpc = (op, q, signal) =>
  new Promise((resolve, reject) => {
    const id = next++
    const abort = () => {
      if (pending.delete(id)) {
        cancelled.push(id)
        reject(Error('已取消'))
      }
    }
    if (signal?.aborted) {
      reject(Error('已取消'))
      return
    }
    pending.set(id, { resolve, reject, signal, abort })
    signal?.addEventListener('abort', abort, { once: true })
    events.push({ id, op, q })
  })
const view = createMusicExplorationView(
  Object.fromEntries(
    ['detail', 'lookup', 'query', 'relations', 'participation', 'save', 'delete'].map((op) => [
      op,
      (q, signal) => rpc(op, q, signal)
    ])
  )
)
globalThis.peopleAction = (name, input) => {
  const a = JSON.parse(input)
  if (name === 'clock') {
    for (const [id, t] of timers)
      if (t.at <= Date.now()) {
        timers.delete(id)
        t.callback()
      }
    return
  }
  if (name === 'resolve' || name === 'reject') {
    const [id, v] = a,
      p = pending.get(id)
    if (!p) return
    pending.delete(id)
    p.signal?.removeEventListener('abort', p.abort)
    if (name === 'resolve') p.resolve(v)
    else p.reject(a[2] ? Object.assign(Error(v), { code: 'STALE_REVISION' }) : Error(v))
    return
  }
  if (!Object.hasOwn(view, name) || typeof view[name] !== 'function') throw Error('未知浏览操作')
  view[name](...a)
}
globalThis.peopleFrame = () => {
  const out = {
    state: view.state.value,
    ready: view.ready.value,
    canSave: view.canSave.value,
    events,
    cancelled
  }
  events = []
  cancelled = []
  return JSON.stringify(out)
}
