'use strict'
const fs=require('node:fs'),path=require('node:path'),{createRequire}=require('node:module'),{execFileSync}=require('node:child_process')
const [source,base,output]=process.argv.slice(2,5).map(p=>path.resolve(p))
const req=createRequire(path.join(source,'package.json'))
fs.mkdirSync(output,{recursive:false})
for(const name of ['service.cjs','tracks.json'])fs.copyFileSync(path.join(base,name),path.join(output,name))
const modules={WorkshopRepository:'main/themes/workshopRepository',customThemeSnapshot:'main/themes/customThemeSnapshot',getBuiltInThemePreset:'shared/theme',workshopTemplate:'shared/themeWorkshopTemplates',workshopProjectSummary:'shared/themeWorkshop',diagnoseWorkshopProject:'shared/themeWorkshopDiagnostics',normalizeThemeEditor:'shared/themeWorkshop',createThemeAccentTokenOverrides:'shared/theme',THEME_ACCENT_PALETTES:'shared/theme'}
const entry=path.join(output,'workshop-service.mts')
fs.writeFileSync(entry,Object.entries(modules).map(([name,file])=>`export {${name}} from ${JSON.stringify(path.join(source,'src',file+'.ts'))}`).join(';'))
req('esbuild').buildSync({entryPoints:[entry],bundle:true,packages:'external',platform:'node',target:'es2022',format:'cjs',external:['electron','node:*'],define:{'import.meta.url':JSON.stringify(require('node:url').pathToFileURL(path.join(source,'package.json')).href)},outfile:path.join(output,'workshop-service.cjs')})
let host=fs.readFileSync(path.join(__dirname,'fixtures/gpui-preset-shell-electron.cjs'),'utf8')
host=host.replace("win.loadFile(file('bundle/fixture.html'))",'win.loadFile('+JSON.stringify(path.join(base,'bundle/fixture.html'))+')')
host=host.replace('async function port(n, a) {',`let appearanceWorkshop;
async function port(n,a) {
  if(n.startsWith('themeWorkshop.')){
    const ws=require('./workshop-service.cjs');
    appearanceWorkshop??=new ws.WorkshopRepository(path.join(profile,'appearance-workshop'));
    if(n==='themeWorkshop.list')return appearanceWorkshop.list().map(ws.workshopProjectSummary);
    if(n==='themeWorkshop.sources')return [];
    if(n==='themeWorkshop.get')return appearanceWorkshop.require(a[0]);
    if(n==='themeWorkshop.save')return appearanceWorkshop.save(a[0]);
    if(n==='themeWorkshop.create')return appearanceWorkshop.save(ws.workshopTemplate(require('node:crypto').randomUUID(),a[0]));
    if(n==='themeWorkshop.duplicate')return appearanceWorkshop.duplicate(a[0],a[1]);
    if(n==='themeWorkshop.remove')return appearanceWorkshop.remove(a[0],a[1]);
    if(n==='themeWorkshop.preflight')return ws.diagnoseWorkshopProject(appearanceWorkshop.require(a[0],a[1]));
    if(n==='themeWorkshop.createFromAppearance'){
      const input=a[0],profile=input.profile||(input.selection.kind==='builtin'?ws.getBuiltInThemePreset(input.selection.id):undefined);
      const project=await ws.customThemeSnapshot(require('node:crypto').randomUUID(),input,profile,undefined,async()=>{throw Error('unexpected external asset')});
      return appearanceWorkshop.save(process.argv.includes('--toolbar-declared') || ${['parameters','parameters-extra','palette-base'].includes(process.argv[5])} ? require('./advanced-exercise.cjs').prepareProject(project) : project);
    }
  }
  if(n==='themes.save')return themes.saveProfile(a[0],a[1]);
  if(n==='themes.delete')return themes.deleteProfile(a[0],a[1]);
  if(n==='themes.validateAssets')return {valid:true,issues:[]};
  if(n==='fonts.listInstalled')return [];
`)
if(['scenes','toolbar','parameters','parameters-extra','palette-base','group-return'].includes(process.argv[5])) {
  const marker='    db = new s.LibraryDatabase('
  if(!host.includes(marker))throw Error('Original fixture database initialization marker changed')
  host=host.replace(marker,"    Object.assign(settings.playerBar,{mode:'standard',modeSource:'theme',visibility:'visible'});\n"+marker)
}
if(process.argv[5]==='palette-base') {
  const ts=req('typescript')
  fs.writeFileSync(path.join(output,'source-theme-workshop.cjs'),ts.transpileModule(fs.readFileSync(path.join(source,'src/main/ipc/themeWorkshop.ts'),'utf8'),{compilerOptions:{module:ts.ModuleKind.CommonJS,target:ts.ScriptTarget.ES2022}}).outputText)
  host=host.replace("if(n==='themeWorkshop.list')", "if(n==='themeWorkshop.updateBase')return require('./advanced-exercise.cjs').updateBase(a[0],appearanceWorkshop);\n    if(n==='themeWorkshop.list')")
}
if(process.argv[5]==='parameters')fs.copyFileSync(path.join(__dirname,'fixtures/gpui-workshop-parameters.json'),path.join(output,'gpui-workshop-parameters.json'))
if(process.argv[5]==='parameters-extra'){
  fs.copyFileSync(path.join(__dirname,'fixtures/gpui-workshop-parameter-extras.json'),path.join(output,'gpui-workshop-parameter-extras.json'))
  host=host.replace("if(n==='themeWorkshop.list')", "if(n==='themeWorkshop.importAsset')return require('./advanced-exercise.cjs').importAsset(a[0]);\n    if(n==='themeWorkshop.list')")
}
if(process.argv[5]==='toolbar') {
  fs.copyFileSync(path.join(__dirname,'fixtures/gpui-workshop-blur-checker.json'),path.join(output,'gpui-workshop-blur-checker.json'))
  host=host.replace("if(n==='themeWorkshop.list')", "if(n==='themeWorkshop.importAsset')return require('./advanced-exercise.cjs').importAsset(a[0]);\n    if(n==='themeWorkshop.list')")
}
host=host.replace("await js('document.fonts.ready.then(()=>true)')",`await js('document.fonts.ready.then(()=>true)');
    await require('./advanced-exercise.cjs').run({win,js,wait,sleep,file,settings});win.destroy();db.close();app.quit();return;
`)
fs.writeFileSync(path.join(output,'capture.cjs'),host)
fs.copyFileSync(path.join(__dirname,process.argv[5]==='group-return'?'fixtures/gpui-appearance-group-return.cjs':process.argv[5]==='palette-base'?'fixtures/gpui-appearance-palette-base.cjs':process.argv[5]==='parameters-extra'?'fixtures/gpui-appearance-parameter-extras.cjs':process.argv[5]==='parameters'?'fixtures/gpui-appearance-parameters.cjs':process.argv[5]==='toolbar'?'fixtures/gpui-appearance-toolbar.cjs':process.argv[5]==='scenes'?'fixtures/gpui-appearance-scenes.cjs':process.argv[5]==='canvas'?'fixtures/gpui-appearance-canvas.cjs':process.argv[5]==='trial'?'fixtures/gpui-appearance-trial.cjs':'fixtures/gpui-appearance-advanced-reference.cjs'),path.join(output,'advanced-exercise.cjs'))
const env={...process.env,NODE_PATH:path.join(source,'node_modules'),TWILIGHT_GPUI_DEFAULT_HOME_PROBE:'library'}
for(const key of ['ELECTRON_RUN_AS_NODE','TWILIGHT_GPUI_MANUAL_SINGLE','TWILIGHT_GPUI_MANUAL_MEMBERS','TWILIGHT_GPUI_QUEUE_ROWS','TWILIGHT_GPUI_TRACK_INFO','TWILIGHT_GPUI_KEYBOARD','TWILIGHT_GPUI_COMPACT_CONTRACT'])delete env[key]
execFileSync(req('electron'),['--no-sandbox',path.join(output,'capture.cjs'),...['--toolbar-declared','--toolbar-layout','--toolbar-metrics'].filter(flag=>process.argv.includes(flag))],{cwd:output,env,windowsHide:true,stdio:'inherit',timeout:180000})
