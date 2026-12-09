'use strict'
// Chromium computes the original Workshop compiler's actual output. The settings
// specimen is extracted from the original Vue template; no native resolver runs here.
const fs = require('node:fs')
const path = require('node:path')
const { createRequire } = require('node:module')
const { execFileSync } = require('node:child_process')

async function main() {
  const [sourceArg, outputArg] = process.argv.slice(2)
  if (!sourceArg || !outputArg) throw Error('Usage: <Electron source> <new output>')
  const source = path.resolve(sourceArg), output = path.resolve(outputArg)
  fs.mkdirSync(output, { recursive: false })
  const req = createRequire(path.join(source, 'package.json'))
  const entry = path.join(output, 'compiler.mts')
  fs.writeFileSync(entry, `export {createWorkshopProject,compileWorkshopTheme} from ${JSON.stringify(path.join(source, 'src/shared/themeWorkshop.ts'))}`)
  const bundle = path.join(output, 'compiler.cjs')
  req('esbuild').buildSync({ entryPoints: [entry], bundle: true, platform: 'node', format: 'cjs', outfile: bundle })
  const { createWorkshopProject, compileWorkshopTheme } = require(bundle)
  const cases = []
  function add(name, base, draft, expected, configure) {
    const project = createWorkshopProject('00000000-0000-0000-0000-000000000069', name)
    project.base.css = base
    project.css = draft
    configure?.(project)
    const compiled = compileWorkshopTheme(project)
    cases.push({ name, project, compiled, expected })
    fs.writeFileSync(path.join(output, `${name}.css`), compiled.css)
  }
  add('forward-fallback', `
    :root { --te-app-bg:var(--later); --ink:var(--missing,var(--fallback)); --fallback:#dcedfe; --later:#123456; }
    .app-shell { background:var(--te-app-bg); color:var(--ink); }
    .settings-section { background:var(--none,var(--later)); border:3px solid var(--ink); border-radius:19px; }
  `, '', { shell: { backgroundColor: 'rgb(18, 52, 86)', color: 'rgb(220, 237, 254)' }, card: { backgroundColor: 'rgb(18, 52, 86)', borderTopWidth: '3px', borderTopLeftRadius: '19px' } })
  add('cycles-invalid-inheritance', `
    :root { --a:var(--b,#112233); --b:var(--a,#445566); --te-app-bg:var(--a,#246844); --te-settings-bg:#ff0000; --te-settings-bg:var(--missing); --empty: ; --parent:#177535; --inherited:var(--parent); }
    .app-shell { background:var(--te-app-bg); }
    .settings-section { --parent:#0000ff; background:var(--te-settings-bg,#abcdef); color:var(--inherited); }
    .primary-button { background:#ff0000; background:var(--empty,#0000ff); }
  `, '', { shell: { backgroundColor: 'rgb(36, 104, 68)' }, card: { backgroundColor: 'rgb(171, 205, 239)', color: 'rgb(23, 117, 53)' }, primary: { backgroundColor: 'rgba(0, 0, 0, 0)' } })
  add('compiled-parameters', `
    :root { --te-app-bg:#ff0000; --workshop-card:#ff0000; }
    .app-shell { background:var(--te-app-bg); }
    .settings-section { background:var(--workshop-card); border-radius:var(--radius); }
  `, `:root { --te-app-bg:#00ff00; --workshop-card:#00ff00; }`, { shell: { backgroundColor: 'rgb(18, 52, 86)' }, card: { backgroundColor: 'rgb(44, 77, 99)', borderTopLeftRadius: '23px' } }, p => {
    p.tokens.dark['surface.app'] = '#123456'
    p.base.variables['--radius'] = '23px'
    p.base.editor = { schemaVersion: 1, controls: [{ id: 'card', label: '卡片底色', group: '样式', type: 'color', variable: '--workshop-card', defaults: { pureWhite: '#aaccee', dark: '#112233' } }] }
    p.values.dark.card = '#2c4d63'
  })
  add('draft-important', ':root { --te-app-bg:#ff0000; } .app-shell {background:var(--te-app-bg)}', `
    html[data-theme='dark'] { --te-app-bg:#437865!important; }
    :where(.settings-page) .settings-section { background:#112233; }
    .settings-section { background:#654321; }
  `, { shell: { backgroundColor: 'rgb(67, 120, 101)' }, card: { backgroundColor: 'rgb(101, 67, 33)' } }, p => { p.tokens.dark['surface.app'] = '#123456' })
  add('tone-local-states', `
    :root { --panel:#eef4ed; --ink:#112233; }
    html[data-theme='dark'] { --panel:#162d38; --ink:#dcedfe; }
    .app-shell { background:var(--panel); color:var(--ink); }
    :is(.settings-page,.unused) > .settings-section { --panel:#2c5044; background:var(--panel); border:2px solid #92bd76; border-radius:17px; padding:20px; }
    .song-list { background:var(--panel); }
    .settings-section button { background:#445566; color:#ffffff; border:2px solid #abcdef; border-radius:13px; }
    .settings-section button:disabled { opacity:0.35; }
    .settings-section button:not(:disabled):hover { background:#7152a3; }
    .settings-section input:not([type]) { background:#263b55; color:#f0e4c1; border:2px solid #6688aa; border-radius:7px; padding:9px; }
  `, '', { shell: { backgroundColor: 'rgb(22, 45, 56)' }, card: { backgroundColor: 'rgb(44, 80, 68)', borderTopLeftRadius: '17px', paddingTop: '20px' }, sibling: { backgroundColor: 'rgb(22, 45, 56)' }, disabled: { opacity: '0.35' }, input: { backgroundColor: 'rgb(38, 59, 85)', paddingTop: '9px' } })
  add('cascade-layers', `
    @layer first, second;
    @layer first { :root { --normal:#112233; --priority:#215c35!important; } }
    @layer second { :root { --normal:#445566; --priority:#ff0000!important; } }
    :root { --normal:#163e68; --priority:#0000ff!important; }
    .app-shell { background:var(--normal); }
    .settings-section { background:var(--priority); }
  `, '', { shell: { backgroundColor: 'rgb(22, 62, 104)' }, card: { backgroundColor: 'rgb(33, 92, 53)' } })
  add('cycle-members-and-token-boundaries', `
    :root { --a:var(--b) var(--c); --b:var(--a); --c:var(--b,#ff0000); --good:#456789; --unused:var(--good,var(--loop)); --loop:var(--unused); --n:10; }
    .app-shell { background:var(--unused,#123456); }
    .settings-section { background:var(--c,#246844); border:5px solid #abcdef; border-width:var(--n)px; }
  `, '', { shell: { backgroundColor: 'rgb(69, 103, 137)' }, card: { backgroundColor: 'rgb(255, 0, 0)', borderTopWidth: '3px' } })
  fs.writeFileSync(path.join(output, 'cases.json'), JSON.stringify(cases, null, 2))
  const sourceTemplate = fs.readFileSync(path.join(source, 'src/renderer/src/components/theme-workshop/WorkshopPreviewScene.vue'), 'utf8')
  const specimen = sourceTemplate.match(/<div class="settings-section">[\s\S]*?<\/div>/)?.[0]
  if (!specimen) throw Error('Original settings specimen moved')
  fs.writeFileSync(path.join(output, 'index.html'), `<!doctype html><html data-theme="dark"><meta charset="utf-8"><title>Workshop CSS computed reference</title><style>
    *{box-sizing:border-box}html,body{margin:0;font:14px/1.5 system-ui,sans-serif}body{background:#121518;color:#eee}.app-shell{min-height:720px;padding:28px}.settings-page,.song-list{margin:20px 0}.settings-section{padding:20px}.settings-section h2{margin:0 0 18px}.settings-section label{display:flex;align-items:center;gap:12px;margin:10px 0}.settings-section button{margin-right:10px}button,input,select{font:inherit;padding:8px 14px}.song-list{padding:18px}.player-bar{padding:16px;border:1px solid #555}.fixture-title{font-size:12px;letter-spacing:1px;margin:0 0 16px}
    </style><style id="compiled"></style><div class="app-shell"><p class="fixture-title">WORKSHOP / 原版编译 CSS</p><section class="settings-preview-page settings-page">${specimen}</section><section class="song-list">局部样式隔离：曲目列表</section><div class="player-bar">播放栏 · 保持独立作用域</div></div></html>`)
  const runner = path.join(output, 'capture.cjs')
  fs.writeFileSync(runner, `
const {app,BrowserWindow}=require('electron'),fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict');
app.on('window-all-closed',()=>{});app.setPath('userData',path.join(__dirname,'profile'));app.disableHardwareAcceleration();app.commandLine.appendSwitch('force-device-scale-factor','1');app.commandLine.appendSwitch('disable-renderer-backgrounding');
app.whenReady().then(async()=>{
 const win=new BrowserWindow({show:false,focusable:false,skipTaskbar:true,frame:false,width:1080,height:720,useContentSize:true,webPreferences:{offscreen:true,contextIsolation:true,nodeIntegration:false,backgroundThrottling:false}});win.webContents.setAudioMuted(true);
 await win.loadFile(path.join(__dirname,'index.html'));await win.webContents.executeJavaScript('document.fonts.ready');
 const cases=JSON.parse(fs.readFileSync(path.join(__dirname,'cases.json'))),records=[];
 const js=s=>win.webContents.executeJavaScript(s),wait=()=>new Promise(r=>setTimeout(r,150));
 const snapshot=async(name)=>{
  await wait();assert(!win.isVisible()&&!win.isFocused());
  const computed=await js('(()=>{const selectors={root:"html",shell:".app-shell",card:".settings-section",sibling:".song-list",primary:".primary-button",disabled:"button:disabled",input:"input:not([type])",player:".player-bar"};const props=["backgroundColor","color","borderTopColor","borderTopWidth","borderTopLeftRadius","paddingTop","opacity"];return Object.fromEntries(Object.entries(selectors).map(([k,s])=>{const e=document.querySelector(s),c=getComputedStyle(e);return [k,{...Object.fromEntries(props.map(p=>[p,c[p]])),custom:Object.fromEntries(["--te-app-bg","--te-settings-bg","--a","--b","--empty","--parent","--inherited","--panel"].map(p=>[p,c.getPropertyValue(p).trim()]))}]}))})()');
  fs.writeFileSync(path.join(__dirname,'electron-'+name+'.png'),(await win.webContents.capturePage()).toPNG());records.push({name,computed});return computed;
 };
 for(const item of cases){await js('document.documentElement.dataset.theme="dark";document.getElementById("compiled").textContent='+JSON.stringify(item.compiled.css));await wait();const state=await snapshot(item.name);for(const [key,values]of Object.entries(item.expected))for(const [property,value]of Object.entries(values))assert.equal(state[key][property],value,item.name+' '+key+'.'+property);
  if(item.name==='cycles-invalid-inheritance'){assert.equal(state.root.custom['--a'],'');assert.equal(state.root.custom['--b'],'');assert.equal(state.root.custom['--te-settings-bg'],'');}
  if(item.name==='tone-local-states'){
   await js('document.documentElement.dataset.theme="pureWhite"');const light=await snapshot('tone-local-light');assert.equal(light.shell.backgroundColor,'rgb(238, 244, 237)');assert.equal(light.card.backgroundColor,'rgb(44, 80, 68)');assert.equal(light.sibling.backgroundColor,'rgb(238, 244, 237)');
   const b=await js('(()=>{const r=document.querySelector(".primary-button").getBoundingClientRect();return {x:Math.round(r.x+r.width/2),y:Math.round(r.y+r.height/2)}})()');win.webContents.sendInputEvent({type:'mouseMove',...b});const hover=await snapshot('tone-local-hover');assert.equal(hover.primary.backgroundColor,'rgb(113, 82, 163)');win.webContents.sendInputEvent({type:'mouseMove',x:2,y:2});
  }
 }
 fs.writeFileSync(path.join(__dirname,'receipt.json'),JSON.stringify({hidden:true,compiler:'original src/shared/themeWorkshopCompiler.ts',specimen:'original WorkshopPreviewScene.vue settings section',records},null,2));win.destroy();app.exit(0);
}).catch(e=>{console.error(e);app.exit(1)});
`)
  const env = { ...process.env }
  delete env.ELECTRON_RUN_AS_NODE
  execFileSync(req('electron'), ['--no-sandbox', runner], { cwd: output, env, windowsHide: true, stdio: 'inherit', timeout: 45000 })
  const receipt = JSON.parse(fs.readFileSync(path.join(output, 'receipt.json'), 'utf8'))
  if (receipt.records.length !== cases.length + 2) throw Error('Incomplete computed-style evidence')
  for (const record of receipt.records) if (!fs.existsSync(path.join(output, `electron-${record.name}.png`))) throw Error('Missing screenshot')
}
main().catch(error => { console.error(error); process.exitCode = 1 })
