'use strict'
const fs=require('node:fs'),path=require('node:path'),{createRequire}=require('node:module'),{execFileSync}=require('node:child_process')
const [source,base,output]=process.argv.slice(2,5).map(p=>path.resolve(p)),req=createRequire(path.join(source,'package.json'))
fs.mkdirSync(output,{recursive:false})
for(const name of ['service.cjs','tracks.json'])fs.copyFileSync(path.join(base,name),path.join(output,name))
fs.copyFileSync(path.join(__dirname,'fixtures/gpui-home-shelves-electron.cjs'),path.join(output,'shelves.cjs'))
let host=fs.readFileSync(path.join(__dirname,'fixtures/gpui-preset-shell-electron.cjs'),'utf8')
host=host.replace("if (defaultHome === 'shelves')","if (defaultHome === 'library')")
host=host.replace("win.loadFile(file('bundle/fixture.html'))",'win.loadFile('+JSON.stringify(path.join(base,'bundle/fixture.html'))+')')
const marker="await js('document.fonts.ready.then(()=>true)')"
assertMarker()
function assertMarker(){if(!host.includes(marker))throw Error('Original reference host marker moved')}
host=host.replace(marker,`${marker};
const records=[];
const point=async(selector)=>js('(()=>{const r=document.querySelector('+JSON.stringify(selector)+').getBoundingClientRect();return{x:Math.round(r.x+r.width/2),y:Math.round(r.y+r.height/2)}})()');
const move=async(selector)=>{win.webContents.sendInputEvent({type:'mouseMove',...(selector?await point(selector):{x:10,y:42})});await sleep(350)};
const click=async(selector)=>{const p=await point(selector);win.webContents.sendInputEvent({type:'mouseMove',...p});for(const type of ['mouseDown','mouseUp'])win.webContents.sendInputEvent({type,...p,button:'left',clickCount:1});await sleep(350)};
const align=async(selector)=>{await js('(()=>{const h=document.querySelector(".home"),e=document.querySelector('+JSON.stringify(selector)+');h.scrollTop+=e.getBoundingClientRect().top-80})()');await sleep(350)};
const capture=async(name)=>{
 assert(!win.isVisible()&&!win.isFocused());
 const state=await js('('+(()=>{
  const d=e=>{if(!e)return null;const c=getComputedStyle(e),r=e.getBoundingClientRect();return {rect:[r.x,r.y,r.width,r.height],text:e.textContent.trim(),fontFamily:c.fontFamily,fontSize:c.fontSize,fontWeight:c.fontWeight,lineHeight:c.lineHeight,letterSpacing:c.letterSpacing,color:c.color,background:c.background,borderRadius:c.borderRadius,margin:c.margin,padding:c.padding,gap:c.gap,shadow:c.boxShadow,transform:c.transform,opacity:c.opacity,disabled:e.disabled??null}};
  const pick=(e,selectors)=>Object.fromEntries(selectors.map(s=>[s,d(e.querySelector(s))]));
  return {viewport:[innerWidth,innerHeight],footprint:pick(document,['.footprint-grid','.chart-panel','.chart-panel .panel-head','.cal-panel','.cal-panel .panel-head','.cal-weekdays','.cal-grid','.cal-foot','.cal-month','.cal-summary']),rows:[...document.querySelectorAll('.chart-row')].map(e=>({id:e.dataset.teTrackId,row:d(e),...pick(e,['.chart-rank','.chart-cover','.chart-title','.chart-sub','.chart-bar','.chart-plays'])})),days:[...document.querySelectorAll('.cal-cell')].map(d),albums:[...document.querySelectorAll('.gallery-tile')].map(e=>({tile:d(e),...pick(e,['.gallery-cover','.gallery-name','.gallery-artist','.gallery-count','.gallery-play'])})),headers:[...document.querySelectorAll('.content-block .block-head')].map(e=>({head:d(e),title:d(e.querySelector('h3')),more:d(e.querySelector('.block-more'))}))};
 }).toString()+')()');
 fs.writeFileSync(file('electron-'+name+'.png'),(await win.webContents.capturePage()).toPNG());fs.writeFileSync(file('source-'+name+'.json'),JSON.stringify(state,null,2));records.push({name,state});
};
const setup=async()=>{await js('document.fonts.ready.then(()=>true)');await js('window.shellWire("settings.update",{playerBar:{mode:"standard",modeSource:"user",visibility:"visible"}}).then(window.compactFixture.settings)');if(await js('document.querySelector(".side-menu")?.classList.contains("open")'))await click('.menu-btn');win.setContentSize(1264,900);await sleep(400)};
if(process.env.TWILIGHT_HOME_LOWER_INTERACTIONS==='1'){
 await shelfHost.seed();await new Promise(resolve=>{win.webContents.once('did-finish-load',resolve);win.webContents.reload()});await wait('document.querySelector(".chart-row")?.dataset.teTrackId==="a12"');await setup();await align('.gallery-grid');await move(null);
 const down=async(selector)=>{await move(selector);win.webContents.sendInputEvent({type:'mouseDown',...await point(selector),button:'left',clickCount:1});await sleep(350)};
 const release=async()=>{win.webContents.sendInputEvent({type:'mouseMove',x:10,y:42});win.webContents.sendInputEvent({type:'mouseUp',x:10,y:42,button:'left',clickCount:1});await sleep(350)};
 await down('.gallery-tile:nth-child(2)');await capture('album-press');await release();await capture('album-release-outside');
 const more='.content-block:has(.gallery-grid) .block-more';await move(more);await capture('more-hover');await down(more);await capture('more-press');await release();await capture('more-release-outside');assert.equal(shelfHost.log.length,0);
}else{
await setup();await align('.footprint-grid');await move(null);await capture('fallback');
await shelfHost.seed();await new Promise(resolve=>{win.webContents.once('did-finish-load',resolve);win.webContents.reload()});await wait('document.querySelector(".chart-row")?.dataset.teTrackId==="a12"');await setup();
for(const tone of ['pureWhite','dark']){
 await js('window.shellWire("switchTone",'+JSON.stringify(tone)+').then(window.compactFixture.settings)');await sleep(400);await align('.footprint-grid');await move(null);await capture(tone+'-footprint');
 await move('.chart-row:nth-child(2)');await capture(tone+'-rank-hover');
 await align('.gallery-grid');await move(null);await capture(tone+'-albums');await move('.gallery-tile:nth-child(2)');await capture(tone+'-album-hover');
}
await js('window.shellWire("switchTone","pureWhite").then(window.compactFixture.settings)');await sleep(350);await align('.cal-panel');await click('.cal-nav-btn[title=上个月]');await move(null);await capture('october');assert.equal(await js('document.querySelector(".cal-summary").textContent'),'1 天在听 · 共 30 分钟');await click('.cal-nav-btn[title=下个月]');
for(const width of [860,700,500]){win.setContentSize(width,900);await sleep(350);await align('.footprint-grid');await move(null);await capture('width-'+width+'-rank');await align('.cal-panel');await move(null);await capture('width-'+width+'-calendar');await align('.gallery-grid');await move(null);await capture('width-'+width+'-albums')}
win.setContentSize(1264,900);await sleep(350);await align('.footprint-grid');await click('.chart-row:nth-child(2)');assert.equal(shelfHost.log.at(-1)?.selected,'a3');assert.equal(shelfHost.log.at(-1)?.index,2);assert.deepEqual(shelfHost.log.at(-1)?.ids,tracks.map(t=>t.id));records.push({name:'rank-playback',queue:shelfHost.log.at(-1)});
await align('.gallery-grid');await click('.gallery-tile');assert.deepEqual(shelfHost.log.at(-1)?.ids,['a1','a2','a5','a8','a11']);assert.equal(shelfHost.log.at(-1)?.query.sort,'trackNumber');records.push({name:'album-playback',queue:shelfHost.log.at(-1)});
}
fs.writeFileSync(file('receipt.json'),JSON.stringify({hidden:true,records},null,2));await shelfHost.statistics.shutdown();win.destroy();db.close();app.quit();return;
`)
fs.writeFileSync(path.join(output,'capture.cjs'),host)
const env={...process.env,NODE_PATH:path.join(source,'node_modules'),TWILIGHT_GPUI_DEFAULT_HOME_PROBE:'library'};delete env.ELECTRON_RUN_AS_NODE
execFileSync(req('electron'),['--no-sandbox',path.join(output,'capture.cjs')],{cwd:output,env,windowsHide:true,stdio:'inherit',timeout:120000})
