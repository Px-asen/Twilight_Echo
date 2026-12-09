const fs = require('node:fs'),
  path = require('node:path'),
  { createRequire } = require('node:module'),
  { pathToFileURL } = require('node:url'),
  { execFileSync } = require('node:child_process')
async function main() {
  const [ref, out] = process.argv.slice(2).map((p) => path.resolve(p))
  fs.mkdirSync(out, { recursive: true })
  const req = createRequire(path.join(ref, 'package.json')),
    root = path.join(ref, 'src/renderer/src'),
    entry = path.join(out, 'entry.mjs')
  const { build } = await import(pathToFileURL(req.resolve('vite'))),
    vue = (await import(pathToFileURL(req.resolve('@vitejs/plugin-vue')))).default
  const real = path.join(root, 'components/music-genres/genreBrowseView.ts')
  fs.writeFileSync(
    entry,
    "import {createApp,h} from 'vue';import Panel from '@renderer/components/music-genres/GenreBrowsePanel.vue';createApp({render:()=>h(Panel)}).mount('#app')"
  )
  await build({
    configFile: false,
    logLevel: 'error',
    root: ref,
    plugins: [
      {
        name: 'fixture-transport',
        enforce: 'pre',
        resolveId(id) {
          if (id.endsWith('/coreConnection.ts')) return '\0transport'
          if (id === './genreBrowseView.ts') return '\0presenter'
        },
        load(id) {
          if (id === '\0transport')
            return `import {ref} from 'vue';const state=ref({epoch:'fixture'});window.genreObserve=v=>state.value={...state.value,...v};export const useCoreConnection=()=>({state,query:(op,q)=>window.genreWire(op,q),command:(op,q)=>window.genreWire(op,q)})`
          if (id === '\0presenter')
            return `export * from ${JSON.stringify(real)};import {createGenreBrowseView as orig} from ${JSON.stringify(real)};export const createGenreBrowseView=api=>{const v=orig(api);window.genreView=v;return v}`
        }
      },
      vue()
    ],
    resolve: { alias: { '@renderer': root, vue: req.resolve('vue/dist/vue.esm-bundler.js') } },
    define: { 'process.env.NODE_ENV': '"production"' },
    build: {
      outDir: path.join(out, 'bundle'),
      emptyOutDir: false,
      minify: false,
      lib: { entry, name: 'OriginalGenreBrowse', formats: ['iife'], fileName: 'original' }
    }
  })
  const service = path.join(out, 'service-entry.mjs')
  fs.writeFileSync(
    service,
    `export {LibraryDatabase} from ${JSON.stringify(path.join(ref, 'src/main/library/libraryDatabase.ts'))};export {CoreUnifiedPlaybackService} from ${JSON.stringify(path.join(ref, 'src/core/catalog/unifiedPlayback.ts'))};export {versionSourceKey} from ${JSON.stringify(path.join(ref, 'src/shared/trackSourceIdentity.ts'))}`
  )
  req('esbuild').buildSync({
    entryPoints: [service],
    platform: 'node',
    format: 'cjs',
    bundle: true,
    target: 'es2022',
    define: {
      'import.meta.url': JSON.stringify(pathToFileURL(path.join(out, 'source-service.cjs')).href)
    },
    external: ['electron', 'node:*'],
    outfile: path.join(out, 'source-service.cjs')
  })
  fs.copyFileSync(
    path.join(__dirname, 'fixtures/genre-browse-data.json'),
    path.join(out, 'fixture.json')
  )
  fs.copyFileSync(path.join(root, 'assets/base.css'), path.join(out, 'base.css'))
  fs.copyFileSync(
    path.join(__dirname, 'fixtures/genre-browse-capture.cjs'),
    path.join(out, 'capture.cjs')
  )
  const files = fs.readdirSync(path.join(out, 'bundle'))
  fs.writeFileSync(
    path.join(out, 'index.html'),
    `<!doctype html><html data-theme=dark><meta charset=utf-8><link rel=stylesheet href=base.css><link rel=stylesheet href="bundle/${files.find((n) => n.endsWith('.css'))}"><style>*{box-sizing:border-box}body{margin:0;background:#171819;color:#eee;font:14px 'Segoe UI','Microsoft YaHei UI',sans-serif}main{width:min(1240px,100%);padding:20px 40px 72px;margin:auto}h1{font:600 38px Georgia,serif}</style><main><h1>流派</h1><div id=app></div></main><script>window.genreWire=(op,q)=>require('electron').ipcRenderer.invoke('genres',op,q)</script><script src="bundle/${files.find((n) => n.endsWith('.js'))}"></script></html>`
  )
  const env = { ...process.env }
  delete env.ELECTRON_RUN_AS_NODE
  execFileSync(req('electron'), ['--no-sandbox', path.join(out, 'capture.cjs')], {
    cwd: out,
    windowsHide: true,
    env,
    timeout: 140000,
    stdio: 'inherit'
  })
}
main().catch((e) => {
  console.error(e)
  process.exitCode = 1
})
