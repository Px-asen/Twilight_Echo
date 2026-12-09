'use strict'
const fs=require('node:fs'),path=require('node:path'),{createRequire}=require('node:module'),{execFileSync}=require('node:child_process')
const [source,base,output]=process.argv.slice(2,5).map(p=>path.resolve(p))
const req=createRequire(path.join(source,'package.json'))
fs.mkdirSync(output,{recursive:false})
for(const name of ['service.cjs','tracks.json'])fs.copyFileSync(path.join(base,name),path.join(output,name))
fs.copyFileSync(path.join(__dirname,'fixtures/gpui-home-copy-cases.json'),path.join(output,'copy-cases.json'))
let host=fs.readFileSync(path.join(__dirname,'fixtures/gpui-preset-shell-electron.cjs'),'utf8')
host=host.replace("win.loadFile(file('bundle/fixture.html'))",'win.loadFile('+JSON.stringify(path.join(base,'bundle/fixture.html'))+')')
const marker="await js('document.fonts.ready.then(()=>true)')"
if(!host.includes(marker))throw Error('Original host marker moved')
host=host.replace(marker,`${marker};
const records=[];
const selectors=['.feature-card','.hero-copy','.hero-eyebrow','.hero-title','.hero-artist','.hero-meta','.hero-audio-meta','.hero-actions','.transport-play.is-labelled','.hero-secondary'];
const mouse=async(selector)=>{const r=await js('(()=>{const b=document.querySelector('+JSON.stringify(selector)+').getBoundingClientRect();return{x:Math.round(b.x+b.width/2),y:Math.round(b.y+b.height/2)}})()');win.webContents.sendInputEvent({type:'mouseMove',...r});for(const type of ['mouseDown','mouseUp'])win.webContents.sendInputEvent({type,...r,button:'left',clickCount:1});await sleep(500)};
const capture=async(name)=>{
win.webContents.sendInputEvent({type:'mouseMove',x:630,y:15});await sleep(350);assert(!win.isVisible()&&!win.isFocused());
const state=await js('('+((selectors)=>Object.fromEntries(selectors.map(sel=>{const e=document.querySelector(sel);if(!e)return[sel,null];const c=getComputedStyle(e),r=e.getBoundingClientRect();return[sel,{rect:[r.x,r.y,r.width,r.height],color:c.color,background:c.backgroundColor,fontFamily:c.fontFamily,fontSize:c.fontSize,fontWeight:c.fontWeight,lineHeight:c.lineHeight,letterSpacing:c.letterSpacing,gap:c.gap,marginTop:c.marginTop,padding:c.padding,text:e.textContent.trim()}]}))).toString()+')('+JSON.stringify(selectors)+')');
fs.writeFileSync(file('electron-'+name+'.png'),(await win.webContents.capturePage()).toPNG());records.push({name,state});
};
for(const tone of ['pureWhite','dark']){
await js('window.shellWire("switchTone",'+JSON.stringify(tone)+').then(window.compactFixture.settings)');
await js('window.shellWire("settings.update",{playerBar:{mode:"standard",modeSource:"user",visibility:"visible"}}).then(window.compactFixture.settings)');await sleep(500);
for(const open of [true,false]){
if(await js('document.querySelector(".side-menu")?.classList.contains("open")')!==open)await mouse('.menu-btn');
await capture(tone+'-'+(open?'navigation':'wide'));
}}
await js('window.shellWire("switchTone","pureWhite").then(window.compactFixture.settings)');
if(!await js('document.querySelector(".side-menu")?.classList.contains("open")'))await mouse('.menu-btn');
let sequence=100;
for(const value of JSON.parse(fs.readFileSync(file('copy-cases.json'),'utf8'))){
Object.assign(tracks[0],{title:value.title,artist:value.artist,album:value.album});
await js('window.compactFixture.publish('+JSON.stringify({...snap(),sequence:sequence++})+')');
await wait('document.querySelector(".hero-title")?.textContent==='+JSON.stringify(value.title));
await capture(value.id);
const title=records.at(-1).state['.hero-title'];assert(Math.abs(title.rect[3]-parseFloat(title.lineHeight)*2)<1,'Long title must use two lines');
}
fs.writeFileSync(file('receipt.json'),JSON.stringify({hidden:true,records},null,2));win.destroy();db.close();app.quit();return;
`)
fs.writeFileSync(path.join(output,'capture.cjs'),host)
const env={...process.env,NODE_PATH:path.join(source,'node_modules'),TWILIGHT_GPUI_DEFAULT_HOME_PROBE:'library'};delete env.ELECTRON_RUN_AS_NODE
execFileSync(req('electron'),['--no-sandbox',path.join(output,'capture.cjs')],{cwd:output,env,windowsHide:true,stdio:'inherit',timeout:60000})
