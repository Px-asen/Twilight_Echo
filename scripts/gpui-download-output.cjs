'use strict'
const fs = require('node:fs'),
  path = require('node:path'),
  http = require('node:http'),
  { execFileSync, spawn } = require('node:child_process'),
  { pathToFileURL } = require('node:url')
const { buildReference } = require('./gpui-lyrics-settings-reference.cjs'),
  { flac, lyrics, cover } = require('./fixtures/download-output.cjs')
async function main() {
  const [mode, src0, out0] = process.argv.slice(2),
    src = path.resolve(src0),
    out = path.resolve(out0)
  fs.mkdirSync(out)
  const source = flac(),
    fixture = path.join(out, 'package')
  fs.mkdirSync(fixture)
  fs.writeFileSync(path.join(fixture, 'sample.flac'), source)
  fs.writeFileSync(path.join(fixture, 'cover.png'), cover())
  if (mode === 'native') {
    const server = http.createServer((q, r) => {
      if (q.url === 'http://jacket.example/output.png') {
        const bytes = cover()
        r.writeHead(200, { 'content-type': 'image/png', 'content-length': bytes.length })
        r.end(bytes)
        return
      }
      if (q.url === '/slow.flac') {
        r.writeHead(200, { 'content-type': 'audio/flac', 'content-length': source.length })
        r.write(source.subarray(0, 10))
        setTimeout(() => r.end(source.subarray(10)), 850)
        return
      }
      if (q.url !== '/audio.flac') {
        r.writeHead(404).end()
        return
      }
      r.writeHead(200, { 'content-type': 'audio/flac', 'content-length': source.length })
      r.end(source)
    })
    await new Promise((r) => server.listen(0, '127.0.0.1', r))
    const url = 'http://127.0.0.1:' + server.address().port + '/audio.flac'
    fs.writeFileSync(path.join(fixture, 'proxy-port'), String(server.address().port))
    try {
      fs.writeFileSync(
        path.join(fixture, 'plugin.json'),
        JSON.stringify({
          id: 'com.example.output-fixture',
          version: '1.0.0',
          name: '下载输出验收',
          description: 'Synthetic recording delivered on loopback',
          author: 'QA',
          license: 'MIT',
          type: ['provider'],
          main: 'index.mjs',
          engines: { twilightEcho: '>=0.20.0' },
          apiVersion: 4,
          permissions: ['network', 'settings', 'library:read']
        })
      )
      fs.writeFileSync(
        path.join(fixture, 'index.mjs'),
        `export async function activate(c){await c.twilight.providers.register({id:'outputfixture',name:'下载输出验收',capabilities:['download','lyrics'],createDownload:async r=>({jobId:r.track.id,status:'ready',actualQuality:'hi-res'}),getDownloadStatus:async()=>({status:'ready'}),getDownloadFile:async id=>({url:String(id).endsWith('slow')?${JSON.stringify(url.replace('/audio.flac', '/slow.flac'))}:${JSON.stringify(url)},fileName:'来自音源.flac',fileSize:String(id).endsWith('broken')?${source.length + 1}:${source.length}}),cancelDownload:async()=>true,getLyrics:async()=>{await c.settings.set('lyricsCalls',Number(await c.settings.get('lyricsCalls')||0)+1);return ${JSON.stringify(lyrics)}}})}`
      )
      const child = spawn(
        path.resolve(
          process.env.TWILIGHT_DOWNLOAD_PROBE_EXE || 'target/debug/examples/download_output.exe'
        ),
        [fixture, path.join(out, 'native')],
        { env: process.env, windowsHide: true, stdio: 'inherit' }
      )
      const code = await new Promise((r, j) => {
        child.on('exit', r)
        child.on('error', j)
      })
      if (code !== 0) throw Error('native exit ' + code)
    } finally {
      await new Promise((r) => server.close(r))
    }
    return
  }
  if (mode !== 'reference') throw Error('expected native or reference')
  const req = await buildReference(src, out, {
    entrySuffix: 'window.setTestDownloadFolder=p=>{settings.value.downloadFolder=p}'
  })
  const entry =
    'import ' +
    JSON.stringify(path.join(src, 'src/adapters-node/index.ts')) +
    ';export {ProviderDownloadManager} from ' +
    JSON.stringify(path.join(src, 'src/core/downloads/providerDownloadManager.ts'))
  req('esbuild').buildSync({
    stdin: { contents: entry, resolveDir: src },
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
  fs.copyFileSync(
    path.join(__dirname, 'fixtures/download-output-electron.cjs'),
    path.join(out, 'capture.cjs')
  )
  fs.writeFileSync(path.join(out, 'lyrics.json'), JSON.stringify(lyrics))
  const env = { ...process.env, NODE_PATH: path.join(src, 'node_modules') }
  delete env.ELECTRON_RUN_AS_NODE
  execFileSync(req('electron'), ['--no-sandbox', path.join(out, 'capture.cjs')], {
    cwd: out,
    env,
    stdio: 'inherit',
    windowsHide: true,
    timeout: 120000
  })
}
main().catch((e) => {
  console.error(e)
  process.exitCode = 1
})
