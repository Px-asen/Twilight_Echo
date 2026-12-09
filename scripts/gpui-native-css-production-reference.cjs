'use strict'
// Apply the same authored project to the original mounted SettingsPage component.
const fs = require('node:fs'), path = require('node:path')
const { execFileSync } = require('node:child_process')
const { buildReference } = require('./gpui-lyrics-settings-reference.cjs')
const { stageDefaultTheme, applyDefaultTheme } = require('./gpui-settings-source-theme.cjs')
async function main() {
  const reference = path.resolve(process.argv[2]), out = path.resolve(process.argv[3])
  if (fs.existsSync(out)) throw Error('Output directory must be new')
  const req = await buildReference(reference, out)
  stageDefaultTheme(reference, out, 'pureWhite')
  const source = fs.readFileSync(path.join(__dirname, '../crates/twilight-app/src/appearance_css_probe.rs'), 'utf8')
  const css = source.match(/const CSS:[\s\S]*?r#"([\s\S]*?)"#;/)?.[1]
  if (!css) throw Error('Native CSS probe contract moved')
  const entry = path.join(out, 'compiler.mjs'), bundle = path.join(out, 'compiler.cjs')
  fs.writeFileSync(entry, `export {createWorkshopProject,compileWorkshopTheme} from ${JSON.stringify(path.join(reference, 'src/shared/themeWorkshop.ts'))}`)
  req('esbuild').buildSync({entryPoints:[entry],bundle:true,platform:'node',format:'cjs',outfile:bundle})
  const {createWorkshopProject,compileWorkshopTheme} = require(bundle)
  const project=createWorkshopProject('00000000-0000-0000-0000-000000000069','Native CSS production parity')
  project.base.css=css
  fs.writeFileSync(path.join(out,'project.json'),JSON.stringify(project,null,2))
  fs.writeFileSync(path.join(out,'compiled.css'),compileWorkshopTheme(project).css)
  const runner=path.join(out,'capture.cjs')
  fs.writeFileSync(runner,`
const {app,BrowserWindow}=require('electron'),fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict');
app.setPath('userData',path.join(__dirname,'profile'));app.disableHardwareAcceleration();app.commandLine.appendSwitch('force-device-scale-factor','1');app.commandLine.appendSwitch('disable-renderer-backgrounding');
app.whenReady().then(async()=>{
 const win=new BrowserWindow({show:false,focusable:false,skipTaskbar:true,frame:false,width:1264,height:727,useContentSize:true,webPreferences:{offscreen:true,contextIsolation:false,backgroundThrottling:false}});win.webContents.setAudioMuted(true);
 const js=s=>win.webContents.executeJavaScript(s),wait=()=>new Promise(r=>setTimeout(r,250)),records=[];
 await win.loadFile(path.join(__dirname,'index.html'));await js("prepareSettingsEvidence('pureWhite','general','solid')");await js(${JSON.stringify(applyDefaultTheme(out))});await js('document.fonts.ready');
 const snap=async(name)=>{await wait();assert(!win.isVisible()&&!win.isFocused());const computed=await js('(()=>{const c=getComputedStyle(document.querySelector("#general"));const s=getComputedStyle(document.querySelector("#general select"));return {background:c.backgroundColor,border:c.borderTopWidth,radius:c.borderTopLeftRadius,padding:c.paddingTop,select:{background:s.backgroundColor,color:s.color,padding:s.paddingTop,radius:s.borderTopLeftRadius}}})()');fs.writeFileSync(path.join(__dirname,name+'.png'),(await win.webContents.capturePage()).toPNG());records.push({name,computed});return computed};
 await snap('electron-default-general');
 await js('(()=>{let style=document.createElement("style");style.id="authored-css";style.textContent='+JSON.stringify(fs.readFileSync(path.join(__dirname,'compiled.css'),'utf8'))+';document.head.append(style)})()');
 const applied=await snap('electron-css-production-general');assert.equal(applied.background,'rgb(44, 80, 68)');assert.equal(applied.border,'3px');assert.equal(applied.radius,'17px');assert.equal(applied.padding,'20px');assert.equal(applied.select.background,'rgb(255, 255, 255)');
 await js('document.getElementById("authored-css").textContent+=".settings-preview-page #general select{background:#263b55!important;color:#e4edf7!important;padding:9px!important;border-radius:7px!important}"');const important=await snap('electron-css-important-controls');assert.equal(important.select.background,'rgb(38, 59, 85)');assert.equal(important.select.padding,'9px');assert.equal(important.select.radius,'7px');
 await js('document.getElementById("authored-css").remove()');const restored=await snap('electron-restored-general');assert.deepEqual(restored,records[0].computed);
 fs.writeFileSync(path.join(__dirname,'receipt.json'),JSON.stringify({hidden:true,component:'original SettingsPage.vue',records},null,2));win.destroy();app.quit();
}).catch(error=>{console.error(error);app.exit(1)});
`)
  const env={...process.env};delete env.ELECTRON_RUN_AS_NODE
  execFileSync(req('electron'),['--no-sandbox',runner],{cwd:out,env,windowsHide:true,stdio:'inherit',timeout:60000})
}
main().catch(error=>{console.error(error);process.exitCode=1})
