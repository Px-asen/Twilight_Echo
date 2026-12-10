/** Host boundary for the complete shipping renderer. No Electron main process, device, network or OS integrations. */
import { useThemeStore } from '@renderer/stores/useThemeStore'
import { useCoreConnection } from '@renderer/stores/coreConnection'
import { useCorePlayerStore } from '@renderer/stores/useCorePlayerStore'
const invoke = (name, ...args) => window.shellWire(name, ...args)
const listeners = new Map(),
  calls = {},
  diagnostics = []
window.addEventListener('error', (e) => diagnostics.push(e.message))
window.addEventListener('unhandledrejection', (e) => diagnostics.push(String(e.reason)))
const registry = Object.create(null)
function emit(d, n, arg) {
  for (const fn of listeners.get(d + '.' + n) || []) fn(structuredClone(arg))
}
function record(s) {
  calls[s] = (calls[s] || 0) + 1
}
window.api = new Proxy(registry, {
  get(target, d) {
    if (typeof d !== 'string') return undefined
    if (target[d]) return target[d]
    return (target[d] = new Proxy(
      {},
      {
        get(_, n) {
          if (typeof n !== 'string' || n === 'then') return undefined
          if (n.startsWith('on'))
            return (fn) => {
              const k = d + '.' + n,
                s = listeners.get(k) || new Set()
              s.add(fn)
              listeners.set(k, s)
              return () => s.delete(fn)
            }
          return (...a) => {
            record(d + '.' + n)
            return invoke(d + '.' + n, ...a)
          }
        }
      }
    ))
  }
})
const nativeDate = Date,
  frozen = new Date('2026-11-25T14:30:00+08:00').valueOf()
class FixedDate extends nativeDate {
  constructor(...a) {
    super(...(a.length ? a : [frozen]))
  }
  static now() {
    return frozen
  }
}
globalThis.Date = FixedDate
window.shellDiagnostics = () => ({
  errors: diagnostics,
  calls,
  store: {
    theme: useThemeStore().activeTheme.value,
    player: useCorePlayerStore().currentTrack.value?.title,
    playing: useCorePlayerStore().isPlaying.value,
    clock: useCorePlayerStore().currentTime.value,
    queue: useCoreConnection().state.value?.queue
  }
})
window.compactFixture = {
  mini(state,preference) { emit('miniPlayer','onState',state);emit('miniPlayer','onMotionPreference',preference);return true },
  publish(s) {
    emit('core', 'onMessage', {
      connectionId: 'shell',
      message: { kind: 'state', epoch: s.epoch, sequence: s.sequence, snapshot: s }
    })
  },
  settings(s) {
    emit('settings', 'onChanged', s)
  },
  favorite() {
    return JSON.parse(JSON.stringify(useCorePlayerStore().currentFavorite.value ?? null))
  }
}
window.shellSwitch = async (id, tone) => {
  const snap = await invoke('switchTone', tone)
  emit('settings', 'onChanged', snap)
  emit('themes', 'onSystemToneChanged', tone)
  const lib = await useThemeStore().setActive({ kind: 'builtin', id })
  emit('settings', 'onChanged', await invoke('settings.get'))
  return lib.data.activeTheme
}
import('@renderer/main.ts')
