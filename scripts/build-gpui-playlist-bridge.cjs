'use strict'
// Bundle the pinned MIT package without changing its parser, settings form or import lifecycle.
// Node filesystem/path/environment imports are confined to one reviewed native adapter.
const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')
const { createHash } = require('node:crypto')
const { build } = require('esbuild')
const root = path.resolve(__dirname, '..')
const packageRoot = path.resolve(process.argv[2])
const target = path.join(root, 'crates/twilight-plugins/src/runtime/playlist_bridge_program.mjs')
const pins = JSON.parse(fs.readFileSync(path.join(path.dirname(target), 'playlist_bridge_pins.json')))
for (const [file, digest] of Object.entries(pins)) {
  assert.equal(createHash('sha256').update(fs.readFileSync(path.join(packageRoot, file))).digest('hex'), digest, file)
}
const fsShim = `
async function call(op,path){const r=JSON.parse(await globalThis.__playlist_bridge_call(op,String(path)));if(!r.ok)throw Error(r.error);return r.value}
const stats=s=>({...s,isFile:()=>s.file,isDirectory:()=>s.directory,isSymbolicLink:()=>s.symlink});
export default {
 async stat(path){return stats(await call('stat',path))},
 async readdir(path){return (await call('readdir',path)).map(stats)},
 async readFile(path,encoding){const bytes=Buffer.from(await call('read',path),'base64');return encoding?bytes.toString(encoding):bytes}
};`
async function main() {
  const result = await build({
    absWorkingDir: root, entryPoints: [path.join(packageRoot, 'index.mjs')], bundle: true,
    format: 'esm', platform: 'neutral', target: 'es2020', write: false, legalComments: 'none', minifyWhitespace: true,
    external: ['node:crypto'],
    banner: { js: fs.readFileSync(path.join(path.dirname(target), 'playlist_bridge_codecs.mjs'), 'utf8').replace(/^\/\* eslint-disable @typescript-eslint\/no-unused-vars[^\n]*\n/m, '') },
    plugins: [{ name: 'playlist-bridge-confined-host', setup(builder) {
      builder.onResolve({ filter: /^node:fs\/promises$/ }, () => ({ path: 'fs', namespace: 'playlist-host' }))
      builder.onResolve({ filter: /^node:path$/ }, () => ({ path: 'path', namespace: 'playlist-host' }))
      builder.onResolve({ filter: /^node:os$/ }, () => ({ path: 'os', namespace: 'playlist-host' }))
      builder.onResolve({ filter: /^node:url$/ }, () => ({ path: 'url', namespace: 'playlist-host' }))
      builder.onLoad({ filter: /.*/, namespace: 'playlist-host' }, ({ path: name }) => ({
        contents: name === 'fs' ? fsShim : name === 'os' ? 'export default {}' : name === 'url' ?
          `export {fileURLToPath} from ${JSON.stringify(path.join(root, 'src/shared/portablePath.ts'))};` :
          `import path,{configurePortablePathPlatform} from ${JSON.stringify(path.join(root, 'src/shared/portablePath.ts'))};configurePortablePathPlatform({isWindows:true,cwd:()=>globalThis.__playlist_bridge_expand('.')});export default path;`,
        loader: 'js', resolveDir: root
      }))
      builder.onLoad({ filter: /[\\/]lib[\\/]config\.mjs$/ }, (args) => {
        let source = fs.readFileSync(args.path, 'utf8')
        const a = source.indexOf('export function expandDirectoryEntry(entry) {')
        const b = source.indexOf('/** `D:', a)
        assert(a >= 0 && b > a)
        source = source.slice(0, a) + `export function expandDirectoryEntry(entry){return globalThis.__playlist_bridge_expand(String(entry??'').trim())}\n\n` + source.slice(b)
        return { contents: source, loader: 'js' }
      })
      builder.onLoad({ filter: /[\\/]lib[\\/]scan\.mjs$/ }, (args) => {
        const source = fs.readFileSync(args.path, 'utf8')
        const entry = 'export async function scanPlaylistFiles(roots, options = {}) {'
        assert(source.includes(entry))
        // The original background import calls through ten async frames before its first
        // I/O. Release that synchronous C stack before regex/path work under QuickJS's
        // bounded 384 KiB stack; the scanner's Promise contract and result stay the same.
        return { contents: source.replace(entry, entry + '\n  await Promise.resolve()'), loader: 'js' }
      })
    } }]
  })
  const output = '// Generated from identical reviewed com.github.iris-sci.playlist-bridge 2.0.0/2.0.1 modules (MIT).\n' +
    '/* eslint-disable @typescript-eslint/no-empty-function -- Preserves the original package no-op logger defaults. */\n' +
    '// Rebuild: node scripts/build-gpui-playlist-bridge.cjs <verified extracted package>\n' + result.outputFiles[0].text
  if (process.argv.includes('--check')) assert.equal(fs.readFileSync(target, 'utf8'), output)
  else fs.writeFileSync(target, output)
}
main().catch((error) => { console.error(error); process.exitCode = 1 })
