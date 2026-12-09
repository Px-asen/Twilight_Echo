'use strict'
const fs = require('node:fs'), path = require('node:path'), { createRequire } = require('node:module'), { execFileSync } = require('node:child_process')
const [source, base, output] = process.argv.slice(2, 5).map(p => path.resolve(p))
const req = createRequire(path.join(source, 'package.json'))
fs.mkdirSync(output, { recursive: false })
for (const name of ['service.cjs', 'tracks.json']) fs.copyFileSync(path.join(base, name), path.join(output, name))
let host = fs.readFileSync(path.join(__dirname, 'fixtures/gpui-preset-shell-electron.cjs'), 'utf8')
host = host.replace('let shelfHost', 'let shelfHost; const densityQueues=[]')
host = host.replace('if (shelfHost?.handles(n)) return await shelfHost.read(n, p)', `if(n==='queue.fromQuery'){const q=db.createLibraryQueue(p.query,p.selectedId);const page=db.readLibraryQueue(q.id,0,100);densityQueues.push({query:p.query,selected:p.selectedId,index:q.index,ids:page.items.map(x=>x.track?.id??x.trackId??x.id)});return q;}if (shelfHost?.handles(n)) return await shelfHost.read(n, p)`)
const profile = { schemaVersion: 2, id: 'gpui-home-density', name: '紧凑首页验收', description: '', baseThemeId: 'builtin:twilight-echo-default', createdAt: '2026-11-25T06:30:00.000Z', updatedAt: '2026-11-25T06:30:00.000Z', overrides: { pureWhite: {}, dark: {} }, modes: { library: { density: 'compact' } } }
const boot = "ipcMain.handle('oracleshell', async (_, n, ...args) => port(n, args))"
if (!host.includes(boot)) throw Error('Theme repository boot moved')
host = host.replace(boot, `const densityProfile=${JSON.stringify(profile)};const savedDensity=await themes.saveProfile(densityProfile,(await themes.load()).revision);await themes.setActive({kind:'user',id:densityProfile.id},savedDensity.revision);fs.writeFileSync(file('theme-profile.json'),JSON.stringify(densityProfile,null,2));${boot}`)
host = host.replace("win.loadFile(file('bundle/fixture.html'))", 'win.loadFile(' + JSON.stringify(path.join(base, 'bundle/fixture.html')) + ')')
const marker = "await js('document.fonts.ready.then(()=>true)')"
if (!host.includes(marker)) throw Error('Home entry moved')
host = host.replace(marker, `${marker};
const records=[];
const point=async q=>js('(()=>{const e=document.querySelector('+JSON.stringify(q)+');if(!e)throw Error("missing "+'+JSON.stringify(q)+');const r=e.getBoundingClientRect();return{x:Math.round(r.x+r.width/2),y:Math.round(r.y+r.height/2)}})()');
const click=async q=>{const p=await point(q);for(const type of ['mouseMove','mouseDown','mouseUp'])win.webContents.sendInputEvent({type,...p,button:'left',clickCount:1});await sleep(400)};
const clear=async()=>{win.webContents.sendInputEvent({type:'mouseMove',x:10,y:20});await sleep(250)};
const align=async q=>{await js('(()=>{const h=document.querySelector(".home");'+(q?'const e=document.querySelector('+JSON.stringify(q)+');h.scrollTop+=e.getBoundingClientRect().top-80':'h.scrollTop=0')+'})()');await sleep(350);await clear()};
const capture=async name=>{
 assert(!win.isVisible()&&!win.isFocused());
 const state=await js('('+(()=>{
  const d=e=>{if(!e)return null;const r=e.getBoundingClientRect(),s=getComputedStyle(e);return{rect:[r.x,r.y,r.width,r.height],text:e.textContent.trim(),padding:s.padding,gap:s.gap,gridTemplateColumns:s.gridTemplateColumns,fontSize:s.fontSize,lineHeight:s.lineHeight}};
  return {viewport:[innerWidth,innerHeight],density:document.documentElement.dataset.teLibraryDensity,theme:window.shellDiagnostics().store.theme.id,sidebar:document.querySelector('.side-menu')?.classList.contains('open'),home:d(document.querySelector('.home-inner')),sections:[...document.querySelector('.home-inner').children].map(d),hero:d(document.querySelector('.feature-card')),recent:d(document.querySelector('.fresh-grid')),gallery:d(document.querySelector('.gallery-grid')),cards:[...document.querySelectorAll('.fresh-tile')].map(e=>({id:e.dataset.teTrackId,card:d(e),cover:d(e.querySelector('.fresh-cover')),name:d(e.querySelector('.fresh-name')),artist:d(e.querySelector('.fresh-artist'))})),albums:[...document.querySelectorAll('.gallery-tile')].map(e=>({tile:d(e),cover:d(e.querySelector('.gallery-cover')),name:d(e.querySelector('.gallery-name')),artist:d(e.querySelector('.gallery-artist'))}))};
 }).toString()+')()');
 fs.writeFileSync(file('electron-'+name+'.png'),(await win.webContents.capturePage()).toPNG());fs.writeFileSync(file('source-'+name+'.json'),JSON.stringify(state,null,2));records.push({name,state});
};
await js('window.shellWire("settings.update",{playerBar:{mode:"standard",modeSource:"user",visibility:"visible"}}).then(window.compactFixture.settings)');
if(await js('document.querySelector(".side-menu")?.classList.contains("open")'))await click('.menu-btn');
for(const [tone,width] of [['pureWhite',1264],['dark',1264],['pureWhite',1180],['pureWhite',760],['pureWhite',600]]){
 await js('window.shellWire("switchTone",'+JSON.stringify(tone)+').then(window.compactFixture.settings)');win.setContentSize(width,900);await sleep(450);
 for(const [part,q] of [['top',null],['recent','.content-block:has(.fresh-grid)'],['albums','.content-block:has(.gallery-grid)']]){await align(q);await capture(tone+'-'+width+'-'+part)}
}
win.setContentSize(1264,900);await sleep(400);await click('.menu-btn');
for(const [part,q] of [['recent','.content-block:has(.fresh-grid)'],['albums','.content-block:has(.gallery-grid)']]){await align(q);await capture('sidebar-'+part)}
await align('.content-block:has(.fresh-grid)');await click('.fresh-tile:nth-child(2)');assert.equal(densityQueues.at(-1)?.selected,'a11');assert.deepEqual(densityQueues.at(-1)?.ids,tracks.map(t=>t.id));
await align('.content-block:has(.gallery-grid)');await click('.gallery-tile');assert.deepEqual(densityQueues.at(-1)?.ids,['a1','a2','a5','a8','a11']);
const saved=await themes.load();assert.equal(saved.data.profiles.find(p=>p.id===densityProfile.id).modes.library.density,'compact');
await themes.setActive({kind:'builtin',id:'builtin:twilight-echo-default'},saved.revision);
await new Promise(resolve=>{win.webContents.once('did-finish-load',resolve);win.webContents.reload()});await wait('document.querySelector(".fresh-grid")');await js('document.fonts.ready.then(()=>true)');await sleep(500);
if(await js('document.querySelector(".side-menu")?.classList.contains("open")'))await click('.menu-btn');
for(const [part,q] of [['recent','.content-block:has(.fresh-grid)'],['albums','.content-block:has(.gallery-grid)']]){await align(q);await capture('restored-'+part)}
assert.equal(records[0].state.density,'compact');assert.equal(records.at(-1).state.density,'comfortable');
fs.writeFileSync(file('receipt.json'),JSON.stringify({hidden:true,profile:densityProfile,records,queues:densityQueues,stored:saved,restored:(await themes.load()).data.activeTheme},null,2));win.destroy();db.close();app.quit();return;
`)
fs.writeFileSync(path.join(output, 'capture.cjs'), host)
const env = { ...process.env, NODE_PATH: path.join(source, 'node_modules'), TWILIGHT_GPUI_DEFAULT_HOME_PROBE: 'library' }; delete env.ELECTRON_RUN_AS_NODE
execFileSync(req('electron'), ['--no-sandbox', path.join(output, 'capture.cjs')], { cwd: output, env, windowsHide: true, stdio: 'inherit', timeout: 120000 })
