const {buildReference}=require('./gpui-lyrics-settings-reference.cjs')
const fs=require('node:fs'),path=require('node:path'),{execFileSync}=require('node:child_process')
const {pathToFileURL}=require('node:url')
async function main(){
 const [ref,out]=process.argv.slice(2).map(s=>path.resolve(s));fs.mkdirSync(out,{recursive:true})
 const profile=fs.mkdtempSync(path.join(out,'original-db-'))
 const fixture=path.resolve(__dirname,'../crates/twilight-db/tests/fixtures/personal/electron-v2.json')
 const gen=path.join(out,'preview-source.mjs')
 fs.writeFileSync(gen,`import fs from 'node:fs';import {LibraryDatabase} from ${JSON.stringify(pathToFileURL(path.join(ref,'src/main/library/libraryDatabase.ts')).href)};import {previewRestoreFromDatabase} from ${JSON.stringify(pathToFileURL(path.join(ref,'src/main/persistence/personalBackup.ts')).href)};
 import {createPreferencesPlaylistRepository} from ${JSON.stringify(pathToFileURL(path.join(ref,'src/core/playlists/preferencesRepository.ts')).href)};
 const db=new LibraryDatabase(${JSON.stringify(path.join(profile,'music-library.sqlite'))});try {await createPreferencesPlaylistRepository({database:db,legacy:{load:async()=>null},now:()=>Date.now()}).load();const doc=JSON.parse(fs.readFileSync(${JSON.stringify(fixture)},'utf8'));const preview=await previewRestoreFromDatabase(${JSON.stringify(profile)},doc,{},db); fs.writeFileSync(${JSON.stringify(path.join(out,'source-preview-data.json'))},JSON.stringify({...preview,id:'isolated-preview'}))}finally{db.close()}`)
 execFileSync(process.execPath,['--disable-warning=ExperimentalWarning','--disable-warning=MODULE_TYPELESS_PACKAGE_JSON','--experimental-strip-types',gen],{stdio:'inherit'})
 const data=fs.readFileSync(path.join(out,'source-preview-data.json'),'utf8')
 const req=await buildReference(ref,out,{recoveryCore:`export function useCoreConnection(){return{state:{value:{phase:'ready',epoch:'fixture'}},status:{value:null},attach:async()=>{},query:async(name)=>name==='extensions.experiences'?[]:null,command:async(name)=>name==='backup.preview'||name==='backup.repreview'?${data}:name==='backup.export'||name==='backup.stage'?true:null}}`})
 const html=path.join(out,'index.html');fs.writeFileSync(html,fs.readFileSync(html,'utf8').replace("async()=>method==='listInstalled'","async()=>method==='getStatus'&&_service==='diagnostics'?{debug:null,error:null}:method==='listInstalled'"))
 const runner=path.join(out,'capture-backup.cjs')
 fs.writeFileSync(runner,`
 const {app,BrowserWindow}=require('electron'),fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict');
 app.setPath('userData',fs.mkdtempSync(path.join(__dirname,'offscreen-')));app.disableHardwareAcceleration();app.commandLine.appendSwitch('force-device-scale-factor','1');app.commandLine.appendSwitch('disable-renderer-backgrounding');app.commandLine.appendSwitch('disable-background-timer-throttling');
 app.whenReady().then(async()=>{const win=new BrowserWindow({show:false,focusable:false,skipTaskbar:true,frame:false,width:1264,height:727,useContentSize:true,webPreferences:{offscreen:true,backgroundThrottling:false,contextIsolation:false}});win.webContents.setAudioMuted(true);
 const js=s=>win.webContents.executeJavaScript(s),wait=()=>new Promise(r=>setTimeout(r,180));
 await win.loadFile(path.join(__dirname,'index.html'));await js('document.fonts.ready');await js("prepareSettingsEvidence('dark','system','solid')");await js('document.documentElement.removeAttribute("style")');
 const anchor=()=>js("document.querySelector('#setting-personal-backup').scrollIntoView({block:'center'})");
 const snap=async n=>{await wait();assert(!win.isVisible()&&!win.isFocused());fs.writeFileSync(path.join(__dirname,'electron-'+n+'.png'),(await win.webContents.capturePage()).toPNG());fs.writeFileSync(path.join(__dirname,'source-'+n+'.json'),JSON.stringify(await js("({visible:false,text:(document.querySelector('.restore-dialog')??document.querySelector('#setting-personal-backup')).innerText})")))}
 const click=label=>js("Array.from(document.querySelectorAll('button')).find(b=>b.checkVisibility()&&b.innerText.trim()==="+JSON.stringify(label)+").click()")
 await anchor();await snap('panel');await js("document.querySelector('#setting-personal-backup .export-options summary').click()");await anchor();await snap('options');await js("document.querySelector('#setting-personal-backup .export-options summary').click()");
 await js("document.querySelector('.legacy-review summary').click()");await click('读取旧正文清单');await anchor();await snap('legacy');await js("document.querySelector('.legacy-review summary').click()");
 await click('选择备份并预览');await snap('preview');await js("(()=>{const s=document.querySelector('.restore-dialog select');s.value='use-backup';s.dispatchEvent(new Event('change',{bubbles:true}));document.querySelector('.restore-dialog .buttons').scrollIntoView({block:'end'})})()");await snap('dirty');
 await click('更新预览');await wait();await click('确认，在下次启动时恢复');await anchor();await snap('staged');win.destroy();app.quit()}).catch(e=>{console.error(e);app.exit(1)})`)
 const env={...process.env};delete env.ELECTRON_RUN_AS_NODE;execFileSync(req('electron'),['--no-sandbox',runner],{windowsHide:true,cwd:out,env,stdio:'inherit',timeout:70000})
}
async function readback() {
  const [ref,out]=process.argv.slice(2,4).map(p=>path.resolve(p))
  const source=async name=>import(pathToFileURL(path.join(ref,name)).href)
  const {LibraryDatabase}=await source('src/main/library/libraryDatabase.ts')
  const {parsePersonalBackup,previewRestoreFromDatabase,stagePersonalRestoreFromDatabase,applyPendingPersonalRestoreFromDatabase}=await source('src/main/persistence/personalBackup.ts')
  const {createPreferencesPlaylistRepository}=await source('src/core/playlists/preferencesRepository.ts')
  const result=JSON.parse(fs.readFileSync(path.join(out,'result.json'),'utf8'))
  const doc=parsePersonalBackup(fs.readFileSync(result.restart,'utf8'))
  const first=parsePersonalBackup(fs.readFileSync(result.export,'utf8'))
  const profile=fs.mkdtempSync(path.join(out,'original-readback-')),file=path.join(profile,'music-library.sqlite')
  let db=new LibraryDatabase(file)
  try{
    await createPreferencesPlaylistRepository({database:db,legacy:{load:async()=>null},now:()=>Date.now()}).load()
    const options={domains:Object.keys(doc.data),mappings:[],conflict:'use-backup'}
    const preview=await previewRestoreFromDatabase(profile,doc,{},db,options)
    await stagePersonalRestoreFromDatabase(profile,doc,options,[],db,{},preview.music.revision)
    await applyPendingPersonalRestoreFromDatabase(profile,db)
    db.close();db=new LibraryDatabase(file)
    while(db.catalogStatus().localPending)db.catalogAdvance()
    const rows=db.sql.prepare("SELECT provider,track_id,recording_id FROM catalog_sources WHERE track_id='fixture-song' AND provider='local'").all()
    const rec=rows[0]?.recording_id
    const ratings=db.ratingsDetail(rec),pref=db.preferencesDetail(rec),music=db.musicBackupExport(180*1024*1024)
    const tags=music.records.tags.map(t=>t.name)
    const assert=require('node:assert/strict')
    assert.equal(ratings.value?.steps,7);assert.equal(pref.value?.state,'ban');assert(tags.includes('After dark'))
    const report={passed:true,profile,file,nativeExport:first.version,nativeReexport:doc.version,sourceReopened:true,rows,steps:ratings.value.steps,preference:pref.value.state,tags,portableRecordCounts:Object.fromEntries(Object.entries(music.records).filter(([,r])=>r.length).map(([k,r])=>[k,r.length]))}
    fs.writeFileSync(path.join(out,'source-readback.json'),JSON.stringify(report,null,2))
  }finally{db.close()}
}
(process.argv.includes('--readback')?readback():main()).catch(e=>{console.error(e);process.exitCode=1})
