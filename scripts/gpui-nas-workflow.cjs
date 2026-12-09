'use strict'
const fs = require('node:fs'),
  path = require('node:path'),
  { spawn } = require('node:child_process'),
  { createRequire } = require('node:module'),
  { pathToFileURL } = require('node:url')
const { serve } = require('./fixtures/nas-webdav.cjs')
function launch(exe, args, env) {
  return new Promise((resolve, reject) => {
    const c = spawn(exe, args, { stdio: 'inherit', windowsHide: true, env })
    c.once('error', reject)
    c.once('exit', (code) => (code === 0 ? resolve() : reject(Error('process exit ' + code))))
  })
}
async function main() {
  const [mode, ref, outArg] = process.argv.slice(2),
    src = path.resolve(ref),
    out = path.resolve(outArg)
  fs.mkdirSync(out)
  const server = await serve()
  try {
    if (mode === 'native') {
      for (const phase of ['create', 'reopen', 'settled'])
        await launch(
          path.resolve('target/debug/examples/nas_workflow.exe'),
          [phase, out, String(server.port)],
          process.env
        )
    } else if (mode === 'reference') {
      const req = createRequire(path.join(src, 'package.json'))
      const mods = {
        CoreNetworkService: 'core/network/service.ts',
        createNetworkLibrary: 'core/network/networkLibrary.ts',
        createNetworkProfileStore: 'core/network/profileStore.ts',
        createWebDavAdapter: 'core/network/adapters/webdavAdapter.ts'
      }
      const core =
        'import ' +
        JSON.stringify(path.join(src, 'src/adapters-node/index.ts')) +
        ';' +
        Object.entries(mods)
          .map(
            ([name, f]) => 'export {' + name + '} from ' + JSON.stringify(path.join(src, 'src', f))
          )
          .join(';')
      req('esbuild').buildSync({
        stdin: { contents: core, resolveDir: src },
        bundle: true,
        format: 'cjs',
        platform: 'node',
        target: 'es2022',
        define: {
          'import.meta.url': JSON.stringify(pathToFileURL(path.join(src, 'package.json')).href)
        },
        external: ['node:*', 'electron'],
        outfile: path.join(out, 'core.cjs')
      })
      const { build } = await import(pathToFileURL(req.resolve('vite')).href),
        vue = (await import(pathToFileURL(req.resolve('@vitejs/plugin-vue')).href)).default
      const aliases = path.join(out, 'shell.mjs')
      fs.writeFileSync(
        aliases,
        `import {ref} from 'vue'; const network=ref(null),watchers=new Set(); const call=async(name,data)=>{const v=await window.wire(name,data);return v}; export const useCoreConnection=()=>({state:network,attach:async()=>{},query:call,command:call,onEvent:cb=>{watchers.add(cb);return ()=>watchers.delete(cb)},subscribe:cb=>{watchers.add(cb);return ()=>watchers.delete(cb)}});export const usePlayerStore=()=>({currentTrack:ref(null),enqueueTrack:t=>call('player.append',{track:t}),playTrack:(t,all)=>call('player.replace',{track:t,all})});export const useBackHandler=()=>undefined;export const useDomTrackLocator=()=>undefined`
      )
      fs.writeFileSync(
        path.join(out, 'entry.mjs'),
        `import {createApp} from 'vue';import Network from '@renderer/components/NetworkSourcesPage.vue';import '@renderer/assets/base.css';import '@renderer/assets/primeicons.css';createApp(Network).mount('#app')`
      )
      fs.writeFileSync(
        path.join(out, 'index.html'),
        `<!doctype html><html lang='zh-CN' data-theme='dark'><meta charset='utf-8'><style>body{margin:0;background:#101215;color:#eee}#app{padding:24px}</style><div id='app'></div><script>window.wire=(a,b)=>require('electron').ipcRenderer.invoke('nas',a,b==null?{}:JSON.parse(JSON.stringify(b)));window.allConfirm=[];window.allowNext=false;window.confirm=t=>{window.allConfirm.push(t);const ok=window.allowNext;window.allowNext=false;return ok}</script><script type='module' src='./entry.mjs'></script></html>`
      )
      await build({
        root: out,
        configFile: false,
        base: './',
        logLevel: 'error',
        plugins: [
          {
            name: 'nas-fixture',
            enforce: 'pre',
            resolveId(id) {
              if (
                /(?:^|\/)(?:coreConnection|usePlayerStore|useBackStack|useDomTrackLocator)(?:\.ts)?$/.test(
                  id
                )
              )
                return aliases
            }
          },
          vue()
        ],
        resolve: {
          alias: {
            '@renderer': path.join(src, 'src/renderer/src'),
            vue: req.resolve('vue'),
            pinia: req.resolve('pinia')
          },
          dedupe: ['vue', 'pinia']
        },
        build: {
          outDir: path.join(out, 'bundle'),
          rollupOptions: { input: path.join(out, 'index.html') }
        }
      })
      fs.copyFileSync(
        path.join(__dirname, 'fixtures/nas-reference.cjs'),
        path.join(out, 'capture.cjs')
      )
      const env = {
        ...process.env,
        NODE_PATH: path.join(src, 'node_modules'),
        TWILIGHT_NAS_PORT: String(server.port)
      }
      delete env.ELECTRON_RUN_AS_NODE
      await launch(req('electron'), ['--no-sandbox', path.join(out, 'capture.cjs')], env)
    } else throw Error('expected native or reference')
    const summary = server.report()
    if (summary.methods.DELETE || summary.methods.PUT) throw Error('Remote file mutation')
    fs.writeFileSync(path.join(out, 'server.json'), JSON.stringify(summary, null, 2))
  } finally {
    await server.close()
  }
}
main().catch((e) => {
  console.error(e)
  process.exitCode = 1
})
