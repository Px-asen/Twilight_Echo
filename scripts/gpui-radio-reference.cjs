'use strict'
// Original RadioPodcastPage, radio store, directory client, persistence and native decoder.
// The in-process IPC port talks only to the supplied loopback mirror and isolated profile.
const fs = require('node:fs'),
  path = require('node:path'),
  { createRequire } = require('node:module'),
  { pathToFileURL } = require('node:url'),
  { execFileSync } = require('node:child_process')
async function main() {
  const [source, out] = process.argv.slice(2).map((p) => path.resolve(p))
  fs.mkdirSync(out, { recursive: false })
  const req = createRequire(path.join(source, 'package.json')),
    abs = (p) => JSON.stringify(path.join(source, p).replaceAll('\\', '/'))
  const es = req('esbuild')
  await es.build({
    stdin: {
      contents: `import ${abs('src/adapters-node/index.ts')};export {searchRadioBrowserStations} from ${abs('src/core/streams/radioBrowserClient.ts')};export {CorePlaybackSession} from ${abs('src/core/playback/session.ts')};export {LibraryDatabase} from ${abs('src/main/library/libraryDatabase.ts')};export {CoreStreamsService} from ${abs('src/core/streams/service.ts')};export {RadioMediaService} from ${abs('src/core/streams/radioMediaService.ts')}`,
      resolveDir: source
    },
    platform: 'node',
    target: 'node22',
    format: 'esm',
    outfile: path.join(out, 'streams.mjs'),
    bundle: true,
    packages: 'external'
  })
  const { build } = await import(pathToFileURL(req.resolve('vite')).href)
  const vue = (await import(pathToFileURL(req.resolve('@vitejs/plugin-vue')).href)).default
  const entry = path.join(out, 'original.mjs')
  fs.writeFileSync(
    entry,
    `
import {createApp, h} from 'vue'
import NoticeHost from ${abs('src/renderer/src/components/AppNoticeHost.vue')}
import {useAppNoticeStore} from ${abs('src/renderer/src/stores/useAppNoticeStore.ts')}
import Page from ${abs('src/renderer/src/components/RadioPodcastPage.vue')}
import ${abs('src/renderer/src/assets/main.css')}
import {resolveAppAccentColor} from ${abs('src/shared/appAccent.ts')}
import {TWILIGHT_DEFAULT_THEME,themeTokensToCssVariables,createThemeAccentTokenOverrides} from ${abs('src/shared/theme.ts')}
import {useCoreConnection} from 'fixture-core'
window.setPodcastAccent=(key)=>{const base=TWILIGHT_DEFAULT_THEME.variants.dark.tokens;const overrides=createThemeAccentTokenOverrides(resolveAppAccentColor(key),'dark',base['surface.app']);for (const [k,v] of Object.entries(themeTokensToCssVariables({...base,...overrides}))) document.documentElement.style.setProperty(k,v)}
window.setPodcastAccent('blue')
window.noticeHistoryPanel=(open)=>useAppNoticeStore().setCenterOpen(open);const core=useCoreConnection();window.refreshCoreSnapshot=()=>core.attach();await core.attach();createApp({render:()=>h('div',[h(Page),h(NoticeHost)])}).mount('#app')
`.replace(
      "await core.attach();createApp({render:()=>h('div',[h(Page),h(NoticeHost)])}).mount('#app')",
      "core.attach().then(()=>createApp({render:()=>h('div',[h(Page),h(NoticeHost)])}).mount('#app'))"
    )
  )
  const virtual = {
    core: `import {ref} from 'vue';const state=ref(null);const call=async(method,name,p)=>{const r=await window.fixture.call(method,name,JSON.parse(JSON.stringify(p))); state.value={phase:'fixture',streams:r.status,queue:null};return r.value};export const useCoreConnection=()=>({state,attach:()=>call('snapshot','',{}),command:(n,p)=>call('command',n,p),query:(n,p)=>call('query',n,p),subscribe:()=>()=>{}})`,
    player: `import { ref } from 'vue';import { useCoreConnection } from 'fixture-core';import {createCorePlayerQueue} from ${abs('src/renderer/src/stores/player/corePlayerQueue.ts')};const track=ref(null);export function usePlayerStore(){return {...createCorePlayerQueue(useCoreConnection(),e=>console.error(e)),currentTrack:track};}`,
    downloads: `import {ref} from 'vue'; const tasks=ref([]); export const useDownloadTasks=()=>({tasks})`,
    emptyTasks: `export default {render:()=>null}`,
    loc: `export const useDomTrackLocator=()=>{}`
  }
  await build({
    configFile: false,
    root: source,
    plugins: [
      {
        name: 'isolated-radio-host',
        enforce: 'pre',
        resolveId(id) {
          const x = id.replaceAll('\\\\', '/')
          if (
            x === 'fixture-core' ||
            /\/stores\/coreConnection(?:\.ts)?$/.test(x) ||
            /\.\/coreConnection\.ts$/.test(x)
          )
            return '\0core'
          if (x.includes('/stores/usePlayerStore')) return '\0player'

          if (x.includes('/stores/useDownloadTasks')) return '\0downloads'
          if (x.endsWith('/TaskCenter.vue') || x.endsWith('/DownloadResultActions.vue'))
            return '\0emptyTasks'
          if (x.includes('/composables/useDomTrackLocator')) return '\0loc'
        },
        load(id) {
          if (id.startsWith('\0') && virtual[id.slice(1)]) return virtual[id.slice(1)]
        }
      },
      vue()
    ],
    resolve: {
      alias: {
        vue: req.resolve('vue/dist/vue.esm-bundler.js'),
        '@renderer': path.join(source, 'src/renderer/src')
      }
    },
    define: { 'process.env.NODE_ENV': '"production"' },
    build: {
      outDir: path.join(out, 'bundle'),
      emptyOutDir: false,
      lib: { entry, name: 'PodcastRef', formats: ['iife'], fileName: 'original' }
    }
  })
  const names = fs.readdirSync(path.join(out, 'bundle'))
  fs.writeFileSync(
    path.join(out, 'index.html'),
    `<!doctype html><html lang="zh-CN" data-theme="dark"><meta charset="utf-8"><link rel="stylesheet" href="bundle/${names.find((n) => n.endsWith('.css'))}"><style>body{margin:0;background:#18191b;color:#eee;font:14px/1.5 system-ui,Microsoft YaHei,sans-serif}#app{height:100vh;overflow:auto}</style><div id="app"></div><script src="bundle/${names.find((n) => n.endsWith('.js') || n.endsWith('.cjs'))}"></script></html>`
  )
  fs.writeFileSync(
    path.join(out, 'preload.cjs'),
    "const {ipcRenderer,contextBridge}=require('electron');contextBridge.exposeInMainWorld('fixture',{call:(m,n,p)=>ipcRenderer.invoke('radio-fixture',m,n,p)})"
  )
  fs.copyFileSync(
    path.join(__dirname, 'fixtures/radio-original-window.cjs'),
    path.join(out, 'capture.cjs')
  )
  fs.copyFileSync(
    path.join(__dirname, 'fixtures/radio-original-session.cjs'),
    path.join(out, 'session.cjs')
  )
  execFileSync(req('electron'), ['--no-sandbox', path.join(out, 'capture.cjs')], {
    windowsHide: true,
    stdio: 'inherit',
    timeout: 85000,
    env: {
      ...process.env,
      TWILIGHT_ORIGINAL_AUDIO: path.join(source, 'resources/audio-engine/twilight_audio_node.node'),
      PATH: path.join(source, 'resources/audio-engine') + ';' + process.env.PATH,
      NO_PROXY: 'localhost,127.0.0.1'
    }
  })
}
main().catch((e) => {
  console.error(e)
  process.exitCode = 1
})
