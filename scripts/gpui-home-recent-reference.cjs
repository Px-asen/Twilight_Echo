'use strict'
const fs=require('node:fs'),path=require('node:path'),{createRequire}=require('node:module'),{execFileSync}=require('node:child_process')
const [source,base,output]=process.argv.slice(2,5).map(p=>path.resolve(p))
const req=createRequire(path.join(source,'package.json'))
fs.mkdirSync(output,{recursive:false})
for(const name of ['service.cjs','tracks.json'])fs.copyFileSync(path.join(base,name),path.join(output,name))
let host=fs.readFileSync(path.join(__dirname,'fixtures/gpui-preset-shell-electron.cjs'),'utf8')
host=host.replace('let shelfHost','let shelfHost; const recentQueueLog=[]')
host=host.replace('if (shelfHost?.handles(n)) return await shelfHost.read(n, p)',`if(n==='queue.fromQuery') { const q=db.createLibraryQueue(p.query,p.selectedId);const page=db.readLibraryQueue(q.id,0,100);recentQueueLog.push({query:p.query,selected:p.selectedId,index:q.index,ids:page.items.map(x=>x.track?.id??x.trackId??x.id)});return q;} if (shelfHost?.handles(n)) return await shelfHost.read(n, p)`)
host=host.replace("win.loadFile(file('bundle/fixture.html'))",'win.loadFile('+JSON.stringify(path.join(base,'bundle/fixture.html'))+')')
const marker="await js('document.fonts.ready.then(()=>true)')"
if(!host.includes(marker))throw Error('Original host marker moved')
host=host.replace(marker,`${marker};
const records=[];
const point=async(selector)=>js('(()=>{const r=document.querySelector('+JSON.stringify(selector)+').getBoundingClientRect();return{x:Math.round(r.x+r.width/2),y:Math.round(r.y+r.height/2)}})()');
const click=async(selector)=>{const p=await point(selector);win.webContents.sendInputEvent({type:'mouseMove',...p});for(const type of ['mouseDown','mouseUp'])win.webContents.sendInputEvent({type,...p,button:'left',clickCount:1});await sleep(400)};
const align=async()=>{await js('(()=>{const h=document.querySelector(".home"),e=document.querySelector(".fresh-grid").closest(".content-block");h.scrollTop+=e.getBoundingClientRect().top-80})()');await sleep(350)};
const capture=async(name)=>{
 assert(!win.isVisible()&&!win.isFocused());
 const state=await js('('+(()=>{
  const d=e=>{const c=getComputedStyle(e),r=e.getBoundingClientRect();return {rect:[r.x,r.y,r.width,r.height],text:e.textContent.trim(),fontFamily:c.fontFamily,fontSize:c.fontSize,fontWeight:c.fontWeight,lineHeight:c.lineHeight,letterSpacing:c.letterSpacing,color:c.color,background:c.background,borderRadius:c.borderRadius,margin:c.margin,padding:c.padding,gap:c.gap,shadow:c.boxShadow,transform:c.transform,opacity:c.opacity}};
  const grid=document.querySelector('.fresh-grid'),block=grid.closest('.content-block');
  return {viewport:[innerWidth,innerHeight],grid:d(grid),heading:d(block.querySelector('h3')),more:d(block.querySelector('.block-more')),cards:[...grid.children].map(e=>({id:e.dataset.teTrackId,card:d(e),cover:d(e.querySelector('.fresh-cover')),name:d(e.querySelector('.fresh-name')),artist:d(e.querySelector('.fresh-artist')),format:d(e.querySelector('.fresh-format')),play:d(e.querySelector('.fresh-play')),hover:e.matches(':hover')}))};
 }).toString()+')()');
 fs.writeFileSync(file('electron-'+name+'.png'),(await win.webContents.capturePage()).toPNG());records.push({name,state});
};
await js('window.shellWire("settings.update",{playerBar:{mode:"standard",modeSource:"user",visibility:"visible"}}).then(window.compactFixture.settings)');
if(!await js('document.querySelector(".side-menu")?.classList.contains("open")'))await click('.menu-btn');
for(const tone of ['pureWhite','dark']){
 await js('window.shellWire("switchTone",'+JSON.stringify(tone)+').then(window.compactFixture.settings)');await sleep(400);await align();
 win.webContents.sendInputEvent({type:'mouseMove',x:10,y:42});await sleep(300);await capture(tone+'-normal');
 win.webContents.sendInputEvent({type:'mouseMove',...await point('.fresh-tile:nth-child(2)')});await sleep(350);await capture(tone+'-hover');
}
await js('window.shellWire("switchTone","pureWhite").then(window.compactFixture.settings)');
if(await js('document.querySelector(".side-menu")?.classList.contains("open")'))await click('.menu-btn');
for(const width of [1264,860,700,500]){
 win.setContentSize(width,900);await sleep(300);await align();win.webContents.sendInputEvent({type:'mouseMove',x:10,y:42});await sleep(300);await capture('width-'+width);
}
win.setContentSize(1264,727);await sleep(300);await align();await click('.fresh-tile:nth-child(2)');
assert.equal(recentQueueLog.at(-1)?.selected,'a11');assert.equal(recentQueueLog.at(-1)?.index,10);assert.deepEqual(recentQueueLog.at(-1)?.ids,tracks.map(t=>t.id));
records.push({name:'click-playback',queue:recentQueueLog.at(-1)});
await click('.content-block:has(.fresh-grid) .block-more');
const route=await js('({songs:!!document.querySelector(".song-list"),collection:!!document.querySelector(".collection-library"),text:document.querySelector(".main-content")?.textContent.slice(0,120)})');
assert(route.songs&&!route.collection,'all songs route');
records.push({name:'all-songs-route',route});
fs.writeFileSync(file('receipt.json'),JSON.stringify({hidden:true,records},null,2));win.destroy();db.close();app.quit();return;
`)
fs.writeFileSync(path.join(output,'capture.cjs'),host)
const env={...process.env,NODE_PATH:path.join(source,'node_modules'),TWILIGHT_GPUI_DEFAULT_HOME_PROBE:'library'};delete env.ELECTRON_RUN_AS_NODE
execFileSync(req('electron'),['--no-sandbox',path.join(output,'capture.cjs')],{cwd:output,env,windowsHide:true,stdio:'inherit',timeout:60000})
