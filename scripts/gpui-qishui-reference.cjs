'use strict'
// The original LoginPage and the pinned Qishui package; all service responses are isolated.
const fs = require('node:fs'),
  path = require('node:path'),
  { createRequire } = require('node:module'),
  { pathToFileURL } = require('node:url'),
  { execFileSync } = require('node:child_process')
async function run() {
  const [src, out, archives] = process.argv.slice(2).map((x) => path.resolve(x)),
    req = createRequire(path.join(src, 'package.json'))
  fs.mkdirSync(out, { recursive: false })
  const entry = path.join(out, 'renderer.mjs')
  fs.copyFileSync(path.join(__dirname, 'fixtures/account-qr-renderer.mjs'), entry)
  fs.appendFileSync(
    entry,
    `
import SettingsForm from '@renderer/components/settings-page/PluginSettingsFormView.vue'
import { normalizePluginSettingsForm, pluginSettingsFormValues } from '@renderer/components/settings-page/pluginSettingsForm.ts'
window.mountSettings = raw => {
  const form = normalizePluginSettingsForm(raw)
  if (!form) throw Error('The original renderer rejected the form')
  const node = document.createElement('div')
  document.querySelector('#app').replaceChildren(node)
  createApp({render:()=>h(SettingsForm,{form,values:pluginSettingsFormValues(form),idPrefix:'qishui',busy:false,pending:false})}).mount(node)
}
`
  )
  fs.writeFileSync(
    path.join(out, 'index.html'),
    `<!doctype html><html lang="zh-CN" data-theme="dark"><meta charset="utf-8"><style>body{margin:0}#app{width:100vw;height:100vh;overflow:auto;padding:24px;box-sizing:border-box;background:var(--te-app-bg,#f4f4f7);color:var(--te-neutral-900,#152033)}</style><div id="app"></div><script>window.qaErrors=[];window.onerror=(e)=>window.qaErrors.push(String(e));window.onunhandledrejection=(e)=>window.qaErrors.push(String(e.reason));window.wire=(n,p)=>require('electron').ipcRenderer.invoke('qr-account',n,p)</script><script type="module" src="./renderer.mjs"></script></html>`
  )
  const { build } = await import(pathToFileURL(req.resolve('vite'))),
    vue = (await import(pathToFileURL(req.resolve('@vitejs/plugin-vue')))).default
  await build({
    root: out,
    configFile: false,
    base: './',
    logLevel: 'error',
    plugins: [vue()],
    resolve: {
      alias: {
        '@renderer': path.join(src, 'src/renderer/src'),
        '@source-shared': path.join(src, 'src/shared'),
        vue: req.resolve('vue'),
        pinia: req.resolve('pinia'),
        qrcode: req.resolve('qrcode/lib/browser.js')
      },
      dedupe: ['vue', 'pinia']
    },
    define: {
      __TWILIGHT_AUTOMIX_EVALUATION__: 'false',
      'process.env.NODE_ENV': '"production"',
      'process.env': '{}'
    },
    build: {
      outDir: path.join(out, 'bundle'),
      emptyOutDir: true,
      rollupOptions: { input: path.join(out, 'index.html') }
    }
  })
  fs.copyFileSync(
    path.join(__dirname, 'fixtures/qishui-reference.cjs'),
    path.join(out, 'capture.cjs')
  )
  const env = {
    ...process.env,
    NODE_PATH: path.join(src, 'node_modules'),
    TWILIGHT_QISHUI_REFERENCE: archives
  }
  delete env.ELECTRON_RUN_AS_NODE
  execFileSync(req('electron'), ['--no-sandbox', path.join(out, 'capture.cjs')], {
    cwd: out,
    env,
    stdio: 'inherit',
    windowsHide: true,
    timeout: 180000
  })
}
run().catch((e) => {
  console.error(e)
  process.exitCode = 1
})
