import { createApp, h, ref, computed } from 'vue'
import ImportDialog from '@renderer/components/ImportDialog.vue'
import '@renderer/assets/base.css'
import '@renderer/assets/primeicons.css'
import '@renderer/assets/icon-fonts.ts'
import {
  TWILIGHT_DEFAULT_THEME,
  themeTokensToCssVariables,
  createThemeAccentTokenOverrides
} from '@renderer/../../shared/theme.ts'
import { resolveAppAccentColor } from '@renderer/../../shared/appAccent.ts'
import { appFontCssVariables } from '@renderer/../../shared/appFont.ts'
// Apply the original default dark profile and its blue user accent to the isolated component.
const tokenCss = themeTokensToCssVariables(TWILIGHT_DEFAULT_THEME.variants.dark.tokens)
const accentCss = themeTokensToCssVariables(
  createThemeAccentTokenOverrides(
    resolveAppAccentColor('blue'),
    'dark',
    tokenCss['--te-app-bg'] || '#101318'
  )
)
for (const [k, v] of Object.entries({
  ...tokenCss,
  ...accentCss,
  ...appFontCssVariables('system')
}))
  document.documentElement.style.setProperty(k, v)
const shown = ref(true),
  settings = ref({
    libraryFolders: [],
    musicIdentification: {
      setup: 'pending',
      newImports: false,
      sources: ['musicbrainz', 'vocadb', 'theaudiodb', 'discogs', 'platform.ncm']
    }
  }),
  scan = ref(null)
const call = (n, p) =>
  window.importPort.call(n, p === undefined ? undefined : JSON.parse(JSON.stringify(p)))
window.importPort.onStatus((s) => (scan.value = s))
window.auditSettings = {
  settings,
  loaded: ref(true),
  async updateSettings(patch) {
    settings.value = await call('patch', patch)
  },
  async removeLibraryFolder(f) {
    settings.value = await call('patch', {
      libraryFolders: settings.value.libraryFolders.filter((v) => v !== f)
    })
  }
}
window.auditCore = {
  state: ref({ epoch: 1 }),
  query: async () => ({
    sources: ['musicbrainz', 'vocadb', 'theaudiodb', 'discogs'].map((provider) => ({
      provider,
      identification: [{ provider, kind: 'artist' }],
      enrichment: []
    }))
  })
}
window.auditMusic = {
  libraryScanStatus: computed(() => ({
    jobId: scan.value?.jobId ?? null,
    mode: null,
    state: scan.value?.state === 'interrupted' ? 'paused' : (scan.value?.state ?? 'idle'),
    current: scan.value?.checkedFiles ?? 0,
    total: scan.value?.checkedFiles ?? 0,
    parsedFileCount: scan.value?.parsedFiles ?? 0,
    skippedUnchanged: Math.max(0, (scan.value?.checkedFiles ?? 0) - (scan.value?.parsedFiles ?? 0)),
    error: scan.value?.error ?? '',
    databaseProgress: scan.value ?? undefined
  })),
  async scanLibraryDirectories({ directories, reason }) {
    return call('scan', { directories, reason })
  },
  pauseLibraryScan: () => call('pause'),
  resumeLibraryScan: () => call('resume'),
  cancelLibraryScan: () => call('cancel')
}
let nextPick
window.api = {
  dialog: {
    openFolder: async (opts) => {
      if (opts?.deferImport !== true) throw Error('eager picker')
      const p = nextPick
      nextPick = null
      return p
    }
  }
}
window.importFixture = {
  open: () => {
    shown.value = true
  },
  setSettings: (s) => {
    settings.value = s
  },
  setPick: (p) => (nextPick = p),
  info: () => {
    const d = document.querySelector('.import-dialog')
    const rect = (el) => {
      const b = el?.getBoundingClientRect()
      return b && [b.x, b.y, b.width, b.height]
    }
    return JSON.parse(
      JSON.stringify({
        open: shown.value,
        dialog: rect(d),
        scroll: (() => {
          const e = document.querySelector('.dialog-content')
          return e && { top: e.scrollTop, height: e.scrollHeight, viewport: e.clientHeight }
        })(),
        text: d?.innerText,
        selected: Array.from(document.querySelectorAll('.folder-item input:checked')).map((n) =>
          n.getAttribute('aria-label')
        ),
        display: Array.from(document.querySelectorAll('.folder-path')).map((n) => n.textContent),
        controls: Array.from(d?.querySelectorAll('button,input') ?? []).map((n) => ({
          label: n.getAttribute('aria-label') || n.textContent.trim(),
          disabled: n.disabled,
          bounds: rect(n)
        })),
        scan: scan.value,
        settings: settings.value
      })
    )
  }
}
createApp({
  render: () => h(ImportDialog, { show: shown.value, onClose: () => (shown.value = false) })
}).mount('#app')
