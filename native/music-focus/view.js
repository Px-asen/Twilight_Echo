// The original presenter owns snapshots, saved-query CAS and uncertain playback receipts.
// GPUI supplies controls and asynchronous calls to the same native Core owners.
import { createMusicFocusView, FOCUS_FACETS, focusIntentLabel, validFocusName } from '../../src/renderer/src/components/music-focus/musicFocusView.ts'
import { FOCUS_KINDS, focusDraft } from '../../src/renderer/src/components/music-focus/musicFocusDraft.ts'
import { CLASSIFICATION_DIMENSIONS } from '../../src/shared/musicClassificationDimensions.ts'
let serial = 1, events = [], cancelled = [], observed = null
let loadGeneration = 0
const pending = new Map(), timers = new Map()
globalThis.setTimeout = (callback, delay) => { const id = serial++; timers.set(id, { callback, at: Date.now() + delay }); return id }
globalThis.clearTimeout = id => timers.delete(id)
const rpc = (op, q, signal, requestId) => new Promise((resolve, reject) => {
  const id = serial++
  const abort = () => { if (pending.delete(id)) { cancelled.push(id); reject(Error('已取消')) } }
  if (signal?.aborted) { reject(Error('已取消')); return }
  pending.set(id, { resolve, reject, signal, abort })
  signal?.addEventListener('abort', abort, { once: true })
  events.push({ id, op, q, requestId })
})
const api = Object.fromEntries(['query', 'facets', 'saved', 'create', 'rename', 'update', 'delete', 'playStatus', 'genres', 'tags'].map(op => [op, (q, signal) => rpc(op, q, signal)]))
api.play = (q, signal, requestId) => rpc('play', q, signal, requestId)
const view = createMusicFocusView(api)
function checkObserved() {
  if (!observed || view.state.value.saving) return
  const s = view.state.value
  if ((s.page && Object.keys(observed.state).some(key => observed.state[key] > s.page.token[key])) ||
      (s.saved && observed.state.savedRevision > s.saved.savedRevision)) view.invalidate()
}
const sorts = [['title', '名称'], ['artist', '艺人'], ['personalRating', '个人评分'], ['lastPlayed', '最后播放'], ['releaseYear', '具体发行年']]
globalThis.focusAction = (name, input) => {
  const a = JSON.parse(input)
  if (!['clock', 'resolve', 'reject', 'observe', 'load'].includes(name)) loadGeneration++
  if (name === 'clock') { for (const [id, t] of timers) if (t.at <= Date.now()) { timers.delete(id); t.callback() } return }
  if (name === 'resolve' || name === 'reject') {
    const [id, v] = a, p = pending.get(id)
    if (!p) return
    pending.delete(id); p.signal?.removeEventListener('abort', p.abort)
    if (name === 'resolve') p.resolve(v)
    else p.reject(Object.assign(Error(v), { code: a[2] }))
    return
  }
  if (name === 'observe') {
    const next = a[0]
    view.setEpoch(next.epoch)
    view.setContext(a[1] ?? 'music-focus')
    if (observed) {
      if (observed.pluginsRevision !== next.pluginsRevision || JSON.stringify(observed.contexts) !== JSON.stringify(next.contexts) ||
          JSON.stringify(observed.separators) !== JSON.stringify(next.separators)) view.invalidate()
    }
    observed = next
    checkObserved()
    return
  }
  if (name === 'openLegacy') { events.push({id: serial++, op: 'legacy.open', q: a[0]}); return }
  if (name === 'load') {
    const turn = ++loadGeneration
    view.closeSaved()
    view.edit(() => focusDraft(a[0]))
    if (!a[1]) { view.evaluate(); return }
    view.setSavedSearch(a[1].name)
    view.readSaved().then(() => {
      if (turn !== loadGeneration) return
      const item = view.state.value.saved?.items.find(item => item.id === a[1].id)
      if (item) view.openSaved(item)
      else view.state.value = {...view.state.value, savedError: '此查询已变化或被删除，请重新读取保存的查询。'}
    })
    return
  }
  if (name === 'fieldBoolean') { view.setField(a[0], a[1], a[2] === 'true'); return }
  if (name === 'entity' || name === 'scope') { view.edit(d => ({ ...d, [name]: a[0] })); return }
  if (name === 'sortField' || name === 'sortDirection') {
    view.edit(d => ({ ...d, sort: d.sort.map((s, i) => i === a[0] ? { ...s, [name === 'sortField' ? 'field' : 'direction']: a[1] } : s) })); return
  }
  if (name === 'addSort') { view.edit(d => { const field = sorts.find(([f]) => !d.sort.some(s => s.field === f))?.[0]; return field ? { ...d, sort: [...d.sort, { field, direction: 'asc' }] } : d }); return }
  if (name === 'removeSort') { view.edit(d => ({ ...d, sort: d.sort.filter((_, i) => i !== a[0]) })); return }
  if (typeof view[name] !== 'function') throw Error('未知 Focus 操作')
  view[name](...a)
}
globalThis.focusFrame = () => {
  checkObserved()
  const packet = { state: view.state.value, compiled: view.compiled.value, editable: view.editable.value, ready: view.ready.value, savedReady: view.savedReady.value, canSaveIntent: view.canSaveIntent.value, validName: validFocusName(view.state.value.name), validRename: validFocusName(view.state.value.renameName),
    intentLabel: view.state.value.intent ? focusIntentLabel(view.state.value.intent) : '', legacyPresets: observed?.legacyPresets ?? [], kinds: FOCUS_KINDS, facets: FOCUS_FACETS, dimensions: CLASSIFICATION_DIMENSIONS, sorts, events, cancelled }
  events = []; cancelled = []
  return JSON.stringify(packet)
}
