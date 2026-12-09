'use strict'
// Run the complete original renderer with its original database and playlist services.
const fs = require('node:fs'), path = require('node:path')
const { createRequire } = require('node:module'), { execFileSync } = require('node:child_process')
const [source, base, output] = process.argv.slice(2, 5).map(p => path.resolve(p))
const req = createRequire(path.join(source, 'package.json'))
fs.mkdirSync(path.dirname(output), { recursive: true }); fs.mkdirSync(output)
for (const name of ['service.cjs', 'workshop-service.cjs', 'gpui-workshop-blur-checker.json', 'compiler.cjs']) {
  fs.copyFileSync(path.join(base, name), path.join(output, name))
}
const old = JSON.parse(fs.readFileSync(path.join(base, 'library-css-cases.json'), 'utf8'))
fs.writeFileSync(path.join(output, 'base-project.json'), JSON.stringify(old.projects.baseline, null, 2))
fs.copyFileSync(path.join(__dirname, 'fixtures/gpui-album-css.cjs'), path.join(output, 'advanced-exercise.cjs'))
if(process.argv[5])fs.writeFileSync(path.join(output,'reuse-source.txt'),path.resolve(process.argv[5]))
req('esbuild').buildSync({ stdin: { contents: [
  ['CorePlaylistService', 'src/core/playlists/service.ts'],
  ['CorePlaylistSubmission', 'src/core/playlists/submission.ts'],
  ['createPreferencesPlaylistRepository', 'src/core/playlists/preferencesRepository.ts'],
  ['createLogicalTrackModel', 'src/shared/logicalTrackModel.ts']
].map(([name, file]) => 'export {' + name + '} from ' + JSON.stringify(path.join(source, file))).join('\n'), resolveDir: source },
bundle: true, platform: 'node', target: 'es2022', format: 'cjs', outfile: path.join(output, 'album-services.cjs') })
const tracks = JSON.parse(fs.readFileSync(path.join(base, 'tracks.json'))).map(row => [...row.slice(0, 2), 'Mira Chen', 'Glass Hours', ...row.slice(4)])
fs.writeFileSync(path.join(output, 'tracks.json'), JSON.stringify(tracks, null, 2))
const cover = 'data:image/png;base64,' + fs.readFileSync(path.join(__dirname, 'fixtures/local-record-jacket.png')).toString('base64')
let host = fs.readFileSync(path.join(base, 'capture.cjs'), 'utf8')
const replace = (a, b) => { if (!host.includes(a)) throw Error('Original host contract moved: ' + a); host = host.replace(a, b) }
replace("    addedAt: 1764057600000 + i", "    releaseDate: '2020-05-12', genre: 'Ambient;Electronic', track: i+1,\n    addedAt: 1764057600000 + i")
replace('    cover: null,', '    cover: ' + JSON.stringify(cover) + ',')
replace('items: (p.ids || []).map((id) => ({ id, cover: null }))', 'items: (p.ids || []).map((id) => ({ id, cover: tracks.find(t=>t.id===id)?.cover??null }))')
replace('let compactContract', 'let albumCssHost;\nlet compactContract')
replace('playlistsRevision: queueRowsHost?.playlistRevision() ?? 0,', 'playlistsRevision: albumCssHost?.playlistRevision() ?? 0,')
replace('async function core(n, p) {', 'async function core(n, p) {\n if(albumCssHost?.handles(n)) return albumCssHost.command(n,p);')
replace('    themes = new s.ThemeLibraryRepository', "    albumCssHost=await require('./advanced-exercise.cjs').create({s:{...s,...require('./album-services.cjs')},tracks,db,snap,profile,window:()=>win,file});\n    themes = new s.ThemeLibraryRepository")
replace('    if(process.env.TWILIGHT_GPUI_TRACK_INFO', "    settings.musicIdentification.setup='declined';\n    if(process.env.TWILIGHT_GPUI_TRACK_INFO")
replace('.run({win,js,wait,sleep,file,settings,tracks,queue,playback,db,snap})', '.run({win,js,wait,sleep,file,settings,tracks,queue,playback,db,snap,host:albumCssHost})')
fs.writeFileSync(path.join(output, 'capture.cjs'), host)
const env = { ...process.env, NODE_PATH: path.join(source, 'node_modules'), TWILIGHT_GPUI_DEFAULT_HOME_PROBE: 'library' }
delete env.ELECTRON_RUN_AS_NODE
execFileSync(req('electron'), ['--no-sandbox', path.join(output, 'capture.cjs'), '--toolbar-declared'], { cwd: output, env, windowsHide: true, stdio: 'inherit', timeout: 240000 })
