'use strict'
// Original Vue notice host + real notice history; substitute only job feeds and services.
const fs = require('node:fs'),
  path = require('node:path'),
  assert = require('node:assert/strict')
const { createRequire } = require('node:module'),
  { pathToFileURL } = require('node:url'),
  { execFileSync } = require('node:child_process')
const { stageDefaultTheme, applyDefaultTheme } = require('./gpui-settings-source-theme.cjs')
async function prepare(ref, out) {
  fs.mkdirSync(out, { recursive: true })
  const req = createRequire(path.join(ref, 'package.json'))
  const { build } = await import(pathToFileURL(req.resolve('vite')).href)
  const vue = (await import(pathToFileURL(req.resolve('@vitejs/plugin-vue')).href)).default
  const src = path.join(ref, 'src/renderer/src'),
    entry = path.join(out, 'entry.mjs'),
    feeds = path.join(out, 'feeds.mjs')
  fs.writeFileSync(
    feeds,
    `import {ref} from 'vue';const empty=ref([]), stop=()=>()=>{};const core=ref({libraryLoudness:null});window.calls=[];
export function useCoreConnection(){return {state:core,query:async()=>({revision:1,items:[],total:0,offset:0,counts:{queued:0,running:0,retry_wait:0}}),command:async(k,v)=>{window.calls.push([k,v]);if(k==='library.loudness.cancel')core.value.libraryLoudness.status.state='cancelling'}}}
export function useMusicStore(){return {libraryScanStatus:ref({state:'idle'}),libraryMetadataEnrichmentStatus:ref({state:'idle'})}}
export function useAppUpdateStore(){return {state:ref({checking:false,progress:{phase:'idle'}}),connect:stop,error:ref(''),connectionError:ref('')}}
export function useDownloadTasks(){return {tasks:empty,connect:stop,error:ref('')}}
window.plan=(id,state,processed)=>core.value={libraryLoudness:{id,status:{state,processed,total:1,failed:0,currentTitle:''}}};`
  )
  fs.writeFileSync(
    entry,
    `import {createApp} from 'vue';import Host from ${JSON.stringify(path.join(src, 'components/AppNoticeHost.vue'))};import {useAppNoticeStore} from ${JSON.stringify(path.join(src, 'stores/useAppNoticeStore.ts'))};window.noticeStore=useAppNoticeStore();createApp(Host).mount('#app');window.noticeStore.centerOpen.value=true;`
  )
  await build({
    root: ref,
    configFile: false,
    logLevel: 'error',
    plugins: [
      {
        name: 'local-job-feeds',
        enforce: 'pre',
        resolveId(id) {
          if (
            /(?:useDownloadTasks|useMusicStore|useAppUpdateStore|coreConnection)(?:\.ts)?$/.test(id)
          )
            return feeds.replaceAll('\\', '/')
          if (/DownloadResultActions\.vue$/.test(id)) return '\0empty-job-list'
        },
        load(id) {
          if (id === '\0empty-job-list') return 'export default {render(){return null}}'
        }
      },
      vue()
    ],
    resolve: {
      alias: { vue: req.resolve('vue/dist/vue.runtime.esm-bundler.js'), '@renderer': src }
    },
    define: {
      __VUE_OPTIONS_API__: true,
      __VUE_PROD_DEVTOOLS__: false,
      'process.env.NODE_ENV': '"production"'
    },
    build: {
      outDir: path.join(out, 'bundle'),
      emptyOutDir: true,
      cssCodeSplit: false,
      lib: { entry, name: 'JobEvidence', formats: ['iife'], fileName: () => 'jobs.js' },
      rollupOptions: { output: { inlineDynamicImports: true } }
    }
  })
  const css = fs.readdirSync(path.join(out, 'bundle')).find((f) => f.endsWith('.css'))
  fs.writeFileSync(
    path.join(out, 'index.html'),
    `<!doctype html><html data-theme="dark" lang="zh-CN"><head><meta charset="utf-8"><link rel="stylesheet" href="bundle/${css}"><style>html,body,#app{margin:0;width:100%;height:100%;font-family:system-ui}</style></head><body><div id="app"></div><script>window.api=new Proxy({}, {get:()=>new Proxy({}, {get:(_,k)=>String(k).startsWith("on")?()=>()=>{}:async()=>null})});</script><script src="bundle/jobs.js"></script></body></html>`
  )
  stageDefaultTheme(ref, out)
  let env = { ...process.env }
  delete env.ELECTRON_RUN_AS_NODE
  execFileSync(req('electron'), ['--no-sandbox', __filename, out], {
    env,
    windowsHide: true,
    stdio: 'inherit',
    timeout: 45000
  })
}
async function capture(out) {
  const { app, BrowserWindow } = require('electron')
  app.setPath('userData', path.join(out, 'profile'))
  app.commandLine.appendSwitch('force-device-scale-factor', '1')
  app.commandLine.appendSwitch('disable-background-timer-throttling')
  app.commandLine.appendSwitch('disable-renderer-backgrounding')
  await app.whenReady()
  const w = new BrowserWindow({
    width: 1264,
    height: 727,
    frame: false,
    show: false,
    focusable: false,
    skipTaskbar: true,
    webPreferences: { offscreen: true, backgroundThrottling: false }
  })
  w.webContents.setAudioMuted(true)
  const js = (s) => w.webContents.executeJavaScript(s)
  const wait = () => new Promise((r) => setTimeout(r, 300))
  w.webContents.on('console-message', (_, l, m) => {
    if (l > 1) console.error(m)
  })
  await w.loadFile(path.join(out, 'index.html'))
  await js(applyDefaultTheme(out))
  await wait()
  async function snap(name) {
    await wait()
    assert(!w.isVisible() && !w.isFocused())
    let state = await js(
      `({records:[...document.querySelectorAll('.task-record')].map(e=>e.innerText),notice:window.noticeStore.noticeHistory.value.map(n=>({kind:n.kind,message:n.message})),calls:window.calls,badge:window.noticeStore.activeTaskCount.value})`
    )
    fs.writeFileSync(
      path.join(out, 'electron-' + name + '.png'),
      (await w.webContents.capturePage()).toPNG()
    )
    fs.writeFileSync(path.join(out, 'reference-' + name + '.json'), JSON.stringify(state, null, 2))
    return state
  }
  await snap('idle')
  await js("plan('run-one','running',0)")
  assert.equal((await snap('running')).badge, 1)
  await js(
    "const cancel=[...document.querySelectorAll('.task-record button')].find(b=>b.textContent.trim()==='取消');if(!cancel)throw Error('missing cancel');cancel.click()"
  )
  assert.equal((await snap('cancelling')).calls[0][1].id, 'run-one')
  await js("plan('run-one','cancelled',0)")
  assert.match((await snap('cancelled')).notice.at(-1).message, /已取消/)
  await js("plan('run-two','running',0)")
  await wait()
  await js("plan('run-two','completed',1)")
  assert.match((await snap('completed')).notice.at(-1).message, /已完成/)
  w.destroy()
  app.quit()
}
const args = process.argv.slice(process.versions.electron ? 1 : 2)
;(process.versions.electron
  ? capture(path.resolve(args.at(-1)))
  : prepare(...args.map((s) => path.resolve(s)))
).catch((e) => {
  console.error(e)
  if (process.versions.electron) require('electron').app.exit(1)
  else process.exitCode = 1
})
