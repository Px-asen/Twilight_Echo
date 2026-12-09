'use strict'
// Reuse the already-built shipping renderer and real repositories from the
// accepted full-shell oracle; only its host actions and capture sequence change.
const fs=require('node:fs'),path=require('node:path'),{createRequire}=require('node:module'),{execFileSync}=require('node:child_process')
const [source,base,output]=process.argv.slice(2,5).map(p=>path.resolve(p))
const assetExercise=process.argv[5]==='assets'
const chromeExercise=process.argv[5]==='chrome'
const req=createRequire(path.join(source,'package.json'))
fs.mkdirSync(output,{recursive:false})
for(const name of ['service.cjs','tracks.json'])fs.copyFileSync(path.join(base,name),path.join(output,name))
let host=fs.readFileSync(path.join(__dirname,'fixtures/gpui-preset-shell-electron.cjs'),'utf8')
host=host.replace("win.loadFile(file('bundle/fixture.html'))",'win.loadFile('+JSON.stringify(path.join(base,'bundle/fixture.html'))+')')
if(assetExercise) {
  const {PNG}=require('pngjs'),png=new PNG({width:48,height:48})
  for(let y=0;y<48;y++) for(let x=0;x<48;x++) {
    const rgba=(Math.floor(x/8)+Math.floor(y/8))%2?[45,24,112,255]:[221,39,128,255]
    png.data.set(rgba,4*(y*48+x))
  }
  fs.writeFileSync(path.join(output,'probe.png'),PNG.sync.write(png))
  host=host.replace("app.setPath('userData', profile)",`app.setPath('userData',profile)
    const {protocol}=require('electron'), assetCopies=new Map()
    protocol.registerSchemesAsPrivileged(['background','theme-asset'].map(scheme=>({scheme,privileges:{standard:true,secure:true,supportFetchAPI:true,corsEnabled:true}})))
  `)
  host=host.replace("    session.defaultSession.webRequest.onBeforeRequest(",`    for(const scheme of ['background','theme-asset'])protocol.handle(scheme,req=>{
      const u=new URL(req.url),name=decodeURIComponent(u.pathname).split('/').pop()||u.hostname
      if(name!=='probe.png') return new Response(null,{status:404})
      const bytes=assetCopies.get(scheme)
      return bytes?new Response(bytes,{headers:{'Content-Type':'image/png'}}):new Response(null,{status:404})
    })
    session.defaultSession.webRequest.onBeforeRequest(`)
  host=host.replace('async function port(n, a) {',`async function port(n, a) {
    if(n==='settings.importBackgroundImage'){
      const bytes=Buffer.from(a[1]);assert(bytes.equals(fs.readFileSync(file('probe.png'))));
      assetCopies.set('background',bytes);return 'background://probe.png'
    }
    if(n==='themes.importAsset'&&a[1]==='image'){
      assetCopies.set('theme-asset',fs.readFileSync(file('probe.png')))
      return {id:'probe-icon',path:'icons/probe.png',type:'image'}
    }
  `)
}
host=host.replace("async function port(n, a) {",`async function port(n,a) {
  if(n==='themes.save')return themes.saveProfile(a[0],a[1]);
  if(n==='themes.delete')return themes.deleteProfile(a[0],a[1]);
  if(n==='themes.validateAssets')return {valid:true,issues:[]};
  if(n==='themeWorkshop.list')return [];
  if(n==='themeWorkshop.capabilities')return {native:true};
  if(n==='fonts.listInstalled')return [];
`)
host=host.replace("if(process.env.TWILIGHT_GPUI_TRACK_INFO)settings.musicIdentification.setup='declined';", "Object.assign(settings.playerBar,{mode:'compact',modeSource:'user',visibility:'visible'});")
host=host.replace("await js('document.fonts.ready.then(()=>true)')",`await js('document.fonts.ready.then(()=>true)');
    await require('./appearance-exercise.cjs').run({win,js,wait,sleep,file,settings,settingsSnapshot});win.destroy();db.close();app.quit();return;
`)
fs.writeFileSync(path.join(output,'capture.cjs'),host)
fs.copyFileSync(path.join(__dirname,assetExercise?'fixtures/gpui-appearance-assets.cjs':chromeExercise?'fixtures/gpui-chrome-reference.cjs':'fixtures/gpui-appearance-reference.cjs'),path.join(output,'appearance-exercise.cjs'))
const env={...process.env,TWILIGHT_GPUI_DEFAULT_HOME_PROBE:'library'}
for(const key of ['ELECTRON_RUN_AS_NODE','TWILIGHT_GPUI_MANUAL_SINGLE','TWILIGHT_GPUI_MANUAL_MEMBERS','TWILIGHT_GPUI_QUEUE_ROWS','TWILIGHT_GPUI_TRACK_INFO','TWILIGHT_GPUI_KEYBOARD','TWILIGHT_GPUI_COMPACT_CONTRACT'])delete env[key]
execFileSync(req('electron'),['--no-sandbox',path.join(output,'capture.cjs')],{cwd:output,env,windowsHide:true,stdio:'inherit',timeout:150000})
