'use strict'
const fs = require('node:fs'), path = require('node:path')
const { createRequire } = require('node:module'), { execFileSync } = require('node:child_process')
const { pathToFileURL } = require('node:url')
const [source, base, casesFile, output] = process.argv.slice(2, 6).map(p => path.resolve(p))
const req = createRequire(path.join(source, 'package.json'))
const cases = JSON.parse(fs.readFileSync(casesFile, 'utf8'))
const longManual = process.argv.includes('--long-manual')
const prepareOnly = process.argv.includes('--prepare-only')
assertCases()
fs.mkdirSync(path.dirname(output), {recursive:true}); fs.mkdirSync(output)
fs.copyFileSync(path.join(base,'tracks.json'),path.join(output,'tracks.json'))
fs.writeFileSync(path.join(output,'playlist-css-cases.json'),JSON.stringify(cases,null,2))
for (const [original, name] of [
  ['gpui-manual-members-reference.cjs','queue-rows.cjs'],
  ['gpui-manual-single-reference.cjs','manual-single.cjs'],
  ['gpui-playlist-library-reference.cjs','shelf-library-base.cjs'],
  ['gpui-playlist-library-cards.json','shelf-cards.json'],
  ['gpui-playlist-css-reference.cjs','shelf-library.cjs'],
  ['gpui-playlist-css-long-reference.cjs','playlist-css-long.cjs']
]) fs.copyFileSync(path.join(__dirname,'fixtures',original),path.join(output,name))
if(longManual){
  const target=path.join(output,'queue-rows.cjs'),manual=fs.readFileSync(target,'utf8')
  const start=manual.indexOf('    async exercise({win,js,wait,sleep,file}){'),end=manual.lastIndexOf('  });return host')
  if(start<0||end<start)throw Error('Original 408-member host exercise contract moved')
  fs.writeFileSync(target,manual.slice(0,start)+"    async exercise({win,js,wait,sleep,file}){await require('./playlist-css-long.cjs').exercise({win,js,wait,sleep,file,saved,tracks:all})}\n"+manual.slice(end))
}
const modules = {
  LibraryDatabase:'main/library/libraryDatabase', metadataPolicyView:'core/library/entityMetadataProvider',
  CoreStatisticsService:'core/listening/service', recordListeningSeconds:'core/listening/model',
  ThemeLibraryRepository:'main/themes/themeLibraryRepository', createDefaultThemeLibraryDocument:'shared/theme',
  TWILIGHT_DEFAULT_THEME:'shared/theme', createDefaultSettings:'core/settings/normalization', projectCoreTrack:'core/projections',
  createThemePlayerBarSettingsPatch:'core/settings/windowInheritance', createInheritedThemeSettingsPatch:'core/settings/windowInheritance',
  CorePlaylistService:'core/playlists/service', createLogicalTrackModel:'shared/logicalTrackModel',
  CorePlaylistSubmission:'core/playlists/submission', createPreferencesPlaylistRepository:'core/playlists/preferencesRepository',
  CoreMetadataService:'core/library/metadataService', CorePlaylistSourceEdits:'core/playlists/sourceEdits',
  WorkshopRepository:'main/themes/workshopRepository'
}
req('esbuild').buildSync({
  stdin:{contents:Object.entries(modules).map(([name,file])=>'export {'+name+'} from '+JSON.stringify(path.join(source,'src',file+'.ts'))).join(';'),resolveDir:source},
  bundle:true,platform:'node',target:'es2022',format:'cjs',external:['electron','node:*'],
  define:{'import.meta.url':JSON.stringify(pathToFileURL(path.join(output,'service.cjs')).href)},
  outfile:path.join(output,'service.cjs')
})
req('esbuild').buildSync({
  stdin:{contents:`import {createWorkshopTrial} from ${JSON.stringify(path.join(source,'src/renderer/src/components/theme-workshop/workshopTrial.ts'))};import {compileWorkshopProject} from ${JSON.stringify(path.join(source,'src/shared/themeWorkshop.ts'))};const runtime=createWorkshopTrial(document,()=>{});window.playlistTrial={start(project,tone){runtime.start(project,compileWorkshopProject(project),tone)},stop:runtime.stop};`,resolveDir:source},
  bundle:true,platform:'browser',format:'iife',outfile:path.join(output,'playlist-trial.js')
})
let host=fs.readFileSync(path.join(__dirname,'fixtures/gpui-preset-shell-electron.cjs'),'utf8').replaceAll('\r\n','\n')
if(!host.startsWith("'use strict'\n"))throw Error('Original shell bootstrap contract moved')
// Refresh Electron's module search paths before the first copied service load.
host=host.replace("'use strict'", "'use strict'\nprocess.env.NODE_PATH = "+JSON.stringify(path.join(source,'node_modules'))+"; require('node:module').Module._initPaths()")
const load="win.loadFile(file('bundle/fixture.html'))", port='async function port(n, a) {'
if(!host.includes(load)||!host.includes(port))throw Error('Original shell fixture contract moved')
host=host.replace(load,'win.loadFile('+JSON.stringify(path.join(base,'bundle/fixture.html'))+')')
host=host.replace(port,`let pendingPlaylistFolder;
async function port(n, a) {
 if(n==='dialog.openFolder')return new Promise(resolve=>{if(pendingPlaylistFolder)throw Error('duplicate folder request');pendingPlaylistFolder=resolve});
 if(n==='fixture.playlistRepairRelease'){if(!pendingPlaylistFolder)throw Error('folder request is not pending');pendingPlaylistFolder(null);pendingPlaylistFolder=undefined;return true;}
`)
const failure='    console.error(e.stack || e)'
if(!host.includes(failure))throw Error('Original shell failure contract moved')
host=host.replace(failure,`    fs.writeFileSync(file('failure.json'),JSON.stringify({completed:false,error:String(e.stack||e),hidden:win?!win.isVisible()&&!win.isFocused():null},null,2));
    if(win&&!win.isDestroyed())try{fs.writeFileSync(file('failure.png'),(await win.webContents.capturePage()).toPNG())}catch(captureError){console.error('Failure screenshot:',captureError)}
${failure}`)
fs.writeFileSync(path.join(output,'capture.cjs'),host)
const env={...process.env,NODE_PATH:path.join(source,'node_modules')}
for(const name of Object.keys(env))if(name.startsWith('TWILIGHT_GPUI_'))delete env[name]
Object.assign(env,{TWILIGHT_GPUI_QUEUE_ROWS:'1',TWILIGHT_GPUI_MANUAL_MEMBERS:'1',TWILIGHT_GPUI_MANUAL_SINGLE:'1',TWILIGHT_GPUI_PLAYLIST_SHELF:'1'})
if(longManual){delete env.TWILIGHT_GPUI_MANUAL_SINGLE;delete env.TWILIGHT_GPUI_PLAYLIST_SHELF}
delete env.ELECTRON_RUN_AS_NODE
if(prepareOnly)console.log(JSON.stringify({prepared:true,output,renderer:path.join(base,'bundle/fixture.html'),cases:cases.length,savedProjects:cases.every(item=>item.project?.css===item.css),executed:false}))
else execFileSync(req('electron'),['--no-sandbox',path.join(output,'capture.cjs')],{cwd:output,env,windowsHide:true,stdio:'inherit',timeout:360000})
function assertCases(){
  if(!Array.isArray(cases)||!cases.length)throw Error('Saved playlist CSS cases absent')
  const names=new Set()
  for(const item of cases){
    if((!prepareOnly&&item.project?.css!==item.css)||!['shelf','manual'].includes(item.page)||!Number.isInteger(item.width))throw Error('Missing original UI-saved project/page/width: '+item.name)
    if(names.has(item.name))throw Error('Duplicate playlist CSS case: '+item.name)
    names.add(item.name)
  }
  if(longManual&&!names.has('manual-row-height'))throw Error('Saved manual-row-height case absent')
}
