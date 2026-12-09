'use strict'
const fs = require('node:fs'), path = require('node:path')
const { createRequire } = require('node:module'), { execFileSync } = require('node:child_process')
const [source, base, output] = process.argv.slice(2, 5).map(value => path.resolve(value))
const visual = ['visual','motion','keyframes'].includes(process.argv[5])
const req = createRequire(path.join(source, 'package.json'))
fs.mkdirSync(path.dirname(output), { recursive: true }); fs.mkdirSync(output)
for (const name of ['service.cjs', 'tracks.json', 'workshop-service.cjs', 'capture.cjs', 'compiler.cjs', 'album-services.cjs', 'base-project.json', 'album-exercise.cjs', 'gpui-workshop-blur-checker.json']) fs.copyFileSync(path.join(base, name), path.join(output, name))
for (const name of ['gpui-streaming-live-host.cjs', 'gpui-streaming-live-exercise.cjs']) fs.copyFileSync(path.join(__dirname, 'fixtures', name), path.join(output, name))
fs.copyFileSync(path.join(__dirname, 'fixtures/streaming-parts-data.cjs'), path.join(output, 'streaming-parts-data.cjs'))
fs.copyFileSync(path.join(__dirname, 'fixtures/streaming-entities-data.cjs'), path.join(output, 'streaming-entities-data.cjs'))
const modules = {
  CoreBrowseService: 'core/browse/service', CoreQueueSubmission: 'core/playback/queueSubmission',
  buildLibraryQueuePages: 'core/playback/libraryQueueBuild',
  CorePlayerPresentationService: 'core/playback/presentationService'
}
req('esbuild').buildSync({
  stdin: { contents: Object.entries(modules).map(([name, file]) => `export {${name}} from ${JSON.stringify(path.join(source, 'src', file + '.ts'))}`).join(';'), resolveDir: source, loader: 'ts' },
  bundle: true, platform: 'node', target: 'es2022', format: 'cjs', external: ['node:*'], outfile: path.join(output, 'streaming-services.cjs')
})
const { jacket } = require('./fixtures/streaming-artwork.cjs')
const covers = [0, 1, 2].map(index => 'data:image/png;base64,' + jacket(index).toString('base64'))
let provider = fs.readFileSync(path.join(__dirname, 'fixtures/discovery-provider/index.mjs'), 'utf8')
const jacketLine = "const jacket = (n) => (jacketRoot ? jacketRoot + '/cover/' + (n % 3) + '.png' : null)"
if (!provider.includes(jacketLine)) throw Error('Discovery fixture jacket adapter moved')
provider = provider.replace(jacketLine, `const jacket = (n) => ${JSON.stringify(covers)}[n % 3]`)
fs.writeFileSync(path.join(output, 'discovery-provider.mjs'), provider)
fs.writeFileSync(path.join(output, 'advanced-exercise.cjs'), "module.exports = {...require('./gpui-streaming-live-host.cjs'), ...require('./gpui-streaming-live-exercise.cjs')}\n")
let capture = fs.readFileSync(path.join(output, 'capture.cjs'), 'utf8')
const creation = 'tracks,db,snap,profile,window:()=>win,file}'
if (!capture.includes(creation)) throw Error('Reference host creation contract moved')
capture = capture.replace(creation, 'tracks,db,snap,profile,window:()=>win,file,queue,playback}')
const mute = '  mute: { muted: false'
if (!capture.includes(mute)) throw Error('Reference snapshot contract moved')
capture = capture.replace(mute, '  ...(albumCssHost?.snapshot?.() ?? {}),\n' + mute)
if (visual) {
  const seedEnd = '\nlet settings,'
  if (!capture.includes(seedEnd)) throw Error('Reference local track seed contract moved')
  // The native WAV fixture has no embedded artwork. Match the local track
  // in the player bar without touching the shared provider jackets.
  capture = capture.replace(seedEnd, '\ntracks.find(track => track.id === "a1").cover = null' + seedEnd)
}
fs.writeFileSync(path.join(output, 'capture.cjs'), capture)
if (process.argv[5] === 'actions') {
  const albumPath = path.join(output, 'album-exercise.cjs')
  const album = fs.readFileSync(albumPath, 'utf8')
  const resolver = 'const t=tracks.find(t=>t.id===input.id)'
  if (album.split(resolver).length !== 3) throw Error('Reference playlist resolver contract moved')
  fs.writeFileSync(albumPath, album.replaceAll(resolver, "const t=input.kind==='provider'?{...input.track,filePath:'',fileName:input.track.id,size:0,lyrics:null}:tracks.find(t=>t.id===input.id)"))
}
const env = { ...process.env, NODE_PATH: path.join(source, 'node_modules'), TWILIGHT_GPUI_DEFAULT_HOME_PROBE: 'library' }
if (process.argv[5] === 'supplement') env.TWILIGHT_GPUI_STREAMING_SUPPLEMENT = '1'
if (process.argv[5] === 'tail') env.TWILIGHT_GPUI_STREAMING_TAIL = '1'
if (process.argv[5] === 'parts') env.TWILIGHT_GPUI_STREAMING_PARTS = '1'
if (process.argv[5] === 'actions') env.TWILIGHT_GPUI_STREAMING_ACTIONS = '1'
if (process.argv[5] === 'entities') env.TWILIGHT_GPUI_STREAMING_ENTITIES = '1'
if (process.argv[5] === 'switcher') env.TWILIGHT_GPUI_STREAMING_SWITCHER = '1'
if (visual) env.TWILIGHT_GPUI_STREAMING_VISUAL = '1'
if(process.argv[5]==='motion'){env.TWILIGHT_GPUI_STREAMING_MOTION='1';fs.copyFileSync(path.join(__dirname,'fixtures/gpui-streaming-motion.cjs'),path.join(output,'gpui-streaming-motion.cjs'))}
if(process.argv[5]==='keyframes'){env.TWILIGHT_GPUI_STREAMING_KEYFRAMES='1';for(const n of ['streaming-keyframes-provider.cjs','gpui-streaming-keyframes.cjs'])fs.copyFileSync(path.join(__dirname,'fixtures',n),path.join(output,n))}
delete env.ELECTRON_RUN_AS_NODE
for (const key of Object.keys(env)) if (key.startsWith('TWILIGHT_GPUI_ALBUM_') || key.startsWith('TWILIGHT_GPUI_TITLEBAR_')) delete env[key]
execFileSync(req('electron'), ['--no-sandbox', path.join(output, 'capture.cjs'), '--toolbar-declared'], { cwd: output, env, windowsHide: true, stdio: 'inherit', timeout: 480000 })
