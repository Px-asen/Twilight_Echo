// The Vue-free original state machine; GPUI supplies the widgets, worker requests and clock.
import {
  createGenreBrowseView,
  GENRE_DIMENSION_LABELS,
  genreAvailabilityLabel,
  genreProviderLabel,
  genreOriginLabel,
  genreClassificationLabel,
  genreFilterLabel
} from '../../src/renderer/src/components/music-genres/genreBrowseView.ts'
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
const api = Object.fromEntries(
  ['tree', 'browse', 'members', 'facets', 'evidence', 'override'].map((op) => [
    op,
    (q, signal) => rpc(op, q, signal)
  ])
)
api.play = (sourceId, revision) => rpc('play', { sourceId, revision, scope: scopeForPlay() })
api.playUnified = (q, signal) => rpc('unified', q, signal)
api.changed = () => events.push({ id: 0, op: 'changed', q: null })
const view = createGenreBrowseView(api)
function scopeForPlay() {
  const s = view.state.value
  return {
    entityId: s.selectedEntity?.id,
    token: s.token,
    ...(s.selectedGenre
      ? { genreId: s.selectedGenre.id, includeDescendants: s.includeDescendants }
      : {}),
    ...(s.search ? { search: s.search } : {}),
    ...(s.source ? { source: s.source } : {}),
    ...(s.filters?.length ? { filters: s.filters } : {})
  }
}
globalThis.genreAction = (name, input) => {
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
globalThis.genreFrame = () => {
  const s = view.state.value
  const packet = {
    state: s,
    ready: view.ready.value,
    busy: view.busy.value,
    canEdit: view.canEditTarget.value,
    events,
    cancelled,
    labels: {
      dimensions: GENRE_DIMENSION_LABELS,
      filters: s.filters.map(genreFilterLabel),
      origins: Object.fromEntries(
        ['manual', 'source', 'external', 'none'].map((o) => [o, genreOriginLabel(o)])
      ),
      classification: Object.fromEntries(
        ['direct', 'from-tracks', 'none'].map((o) => [o, genreClassificationLabel(o)])
      ),
      availability: Object.fromEntries(
        ['indexed', 'unknown', 'missing'].map((o) => [o, genreAvailabilityLabel(o)])
      ),
      providers: Object.fromEntries(
        (s.page?.providers ?? []).map((o) => [o, genreProviderLabel(o)])
      )
    }
  }
  events = []
  cancelled = []
  return JSON.stringify(packet)
}
