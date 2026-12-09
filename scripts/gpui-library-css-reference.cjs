'use strict'
// Build only original services and reuse its complete renderer in a fresh profile.
const fs = require('node:fs'), path = require('node:path')
const { createRequire } = require('node:module'), { execFileSync } = require('node:child_process')
const [source, base, output] = process.argv.slice(2, 5).map(p => path.resolve(p))
const req = createRequire(path.join(source, 'package.json'))
fs.mkdirSync(path.dirname(output), { recursive: true })
fs.mkdirSync(output)
for (const name of ['service.cjs', 'tracks.json', 'workshop-service.cjs', 'gpui-workshop-blur-checker.json']) {
  fs.copyFileSync(path.join(base, name), path.join(output, name))
}
req('esbuild').buildSync({
  stdin: { contents: 'export {createWorkshopProject,compileWorkshopTheme} from ' + JSON.stringify(path.join(source, 'src/shared/themeWorkshop.ts')), resolveDir: source },
  bundle: true, platform: 'node', target: 'es2022', format: 'cjs', outfile: path.join(output, 'compiler.cjs')
})
fs.copyFileSync(path.join(__dirname, 'fixtures/gpui-library-css.cjs'), path.join(output, 'advanced-exercise.cjs'))
if(process.argv[5]) {
  const previous=path.resolve(process.argv[5])
  fs.copyFileSync(path.join(previous,'library-css-cases.json'),path.join(output,'reuse-preview.json'))
  fs.writeFileSync(path.join(output,'reuse-preview-origin.txt'),previous)
}
let host = fs.readFileSync(path.join(base, 'capture.cjs'), 'utf8')
const invoke = "await require('./advanced-exercise.cjs').run({win,js,wait,sleep,file,settings})"
if (!host.includes(invoke)) throw Error('Workshop source host exercise contract moved')
host = host.replace(invoke, "await require('./advanced-exercise.cjs').run({win,js,wait,sleep,file,settings,tracks,queue,playback,db,snap})")
const request = 'async function core(n, p) {'
if (!host.includes(request)) throw Error('Original core boundary moved')
host = host.replace(request, `let cssSequence=0;const cssQueueLog=[];
async function core(n, p) {
 if(n==='queue.fromQuery') {const q=db.createLibraryQueue(p.query,p.selectedId);const page=db.readLibraryQueue(q.id,0,100);cssQueueLog.push({query:p.query,selected:p.selectedId,index:q.index,ids:page.items.map(x=>x.track?.id??x.trackId??x.id)});fs.writeFileSync(file('queue-log.json'),JSON.stringify(cssQueueLog,null,2));return q;}
`)
host = host.replace("sequence: queueRowsHost?.seq ?? keyboardHost?.seq ?? heroHost?.seq ?? 0,", 'sequence: ++cssSequence,')
fs.writeFileSync(path.join(output, 'capture.cjs'), host)
const env = { ...process.env, NODE_PATH: path.join(source, 'node_modules'), TWILIGHT_GPUI_DEFAULT_HOME_PROBE: 'library' }
delete env.ELECTRON_RUN_AS_NODE
execFileSync(req('electron'), ['--no-sandbox', path.join(output, 'capture.cjs'), '--toolbar-declared'], {
  cwd: output, env, windowsHide: true, stdio: 'inherit', timeout: 240000
})
