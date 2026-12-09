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
  fs.writeFileSync(
    entry,
    "import {createApp,h} from 'vue';import Panel from '@renderer/components/music-genres/GenreWorkspacePanel.vue';createApp({render:()=>h(Panel)}).mount('#app')"
  )
  await build({
    configFile: false,
    logLevel: 'error',
    root: ref,
    plugins: [
      {
        name: 'isolated-genre-transport',
        enforce: 'pre',
        resolveId(id) {
          if (id.endsWith('/coreConnection.ts')) return '\0genres-port'
        },
        load(id) {
          if (id === '\0genres-port')
            return `import {ref} from 'vue';const wire=window.genreWire,state=ref({epoch:'fixture',genresRevision:1});window.genreRevision=rev=>state.value={...state.value,genresRevision:rev};export const useCoreConnection=()=>({state,query:(op,args)=>wire.invoke(op,args),command:async(op,args)=>{const v=await wire.invoke(op,args);window.genreRevision(v.revision);return v}})`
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
      lib: { entry, name: 'GenrePanelReference', formats: ['iife'], fileName: 'panel' }
    }
  })
  req('esbuild').buildSync({
    entryPoints: [path.join(ref, 'src/main/library/libraryDatabaseGenres.ts')],
    bundle: true,
    platform: 'node',
    format: 'cjs',
    target: 'es2022',
    outfile: path.join(out, 'source-service.cjs')
  })
  fs.copyFileSync(
    path.join(__dirname, 'fixtures/genre-panel-data.json'),
    path.join(out, 'fixture.json')
  )
  fs.copyFileSync(path.join(root, 'assets/base.css'), path.join(out, 'base.css'))
  fs.copyFileSync(
    path.join(__dirname, 'fixtures/genre-panel-capture.cjs'),
    path.join(out, 'capture.cjs')
  )
  const files = fs.readdirSync(path.join(out, 'bundle'))
  fs.writeFileSync(
    path.join(out, 'index.html'),
    `<!doctype html><html data-theme="dark"><meta charset=utf-8><link rel=stylesheet href=base.css><link rel=stylesheet href="bundle/${files.find((f) => f.endsWith('.css'))}"><style>*{box-sizing:border-box}body{margin:0;background:#121214;color:#eee;font:14px "Segoe UI","Microsoft YaHei UI",sans-serif}main{max-width:990px;margin:0 auto;padding:16px 32px 60px}h1{margin:6px 0 14px;font-family:Georgia,serif;font-size:36px}</style><main><h1>流派</h1><div id=app></div></main><script>window.genreWire={invoke:(op,args)=>require('electron').ipcRenderer.invoke('genres',op,args)}</script><script src="bundle/${files.find((f) => f.endsWith('.js'))}"></script></html>`
  )
  const env = { ...process.env }
  delete env.ELECTRON_RUN_AS_NODE
  execFileSync(req('electron'), ['--no-sandbox', path.join(out, 'capture.cjs')], {
    cwd: out,
    env,
    windowsHide: true,
    timeout: 120000,
    stdio: 'inherit'
  })
}
main().catch((e) => {
  console.error(e)
  process.exitCode = 1
})
