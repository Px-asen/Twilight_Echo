'use strict'
const fs=require('node:fs'),path=require('node:path'),{createRequire}=require('node:module'),{execFileSync}=require('node:child_process')
const [source,base,output]=process.argv.slice(2,5).map(p=>path.resolve(p))
const req=createRequire(path.join(source,'package.json'))
fs.mkdirSync(output,{recursive:false})
for(const name of ['service.cjs','tracks.json'])fs.copyFileSync(path.join(base,name),path.join(output,name))
const normal='.side-menu{background:#f00}.player-bar{background:#0f0}.side-menu .menu-item{background:#00f}'
const custom=`.app-shell .side-menu{background:#20384b!important;border:2px solid #79a4b2!important;border-radius:18px!important}
.side-menu .menu-item{background:#344c60!important;color:#e4edf7!important;border-radius:9px!important}
.side-menu .menu-item:hover{background:#7152a3!important}
.side-menu .menu-item.active{background:#17615d!important}
.player-bar{background:#324255!important;border:2px solid #8da6bd!important;border-radius:21px!important}
.player-bar .btn-play{background:#82532b!important;border:2px solid #eec58b!important;color:#fff!important}
.player-bar .player-title{color:#a7e8e1!important;font-size:15px!important}`
fs.writeFileSync(path.join(output,'inputs.json'),JSON.stringify({normal,custom},null,2))
let host=fs.readFileSync(path.join(__dirname,'fixtures/gpui-preset-shell-electron.cjs'),'utf8')
host=host.replace("app.setPath('userData', profile)", "app.setPath('userData', profile);app.disableHardwareAcceleration()")
host=host.replace('console.error(e.stack || e)', "fs.writeFileSync(file('error.txt'),String(e.stack||e));console.error(e.stack || e)")
host=host.replace("win.loadFile(file('bundle/fixture.html'))",'win.loadFile('+JSON.stringify(path.join(base,'bundle/fixture.html'))+')')
const marker="await js('document.fonts.ready.then(()=>true)')"
if(!host.includes(marker))throw Error('Host insertion marker moved')
host=host.replace(marker,`${marker};
const inputs=JSON.parse(fs.readFileSync(file('inputs.json'))),records=[];
const style=async css=>{await js('(()=>{let s=document.getElementById("shell-css");if(!s){s=document.createElement("style");s.id="shell-css";document.head.append(s)}s.textContent='+JSON.stringify(css)+'})()');await sleep(600)};
const mouse=async(selector,click=false)=>{const r=await js('(()=>{const b=document.querySelector('+JSON.stringify(selector)+').getBoundingClientRect();return{x:Math.round(b.x+b.width/2),y:Math.round(b.y+b.height/2)}})()');win.webContents.sendInputEvent({type:'mouseMove',...r});if(click){win.webContents.sendInputEvent({type:'mouseDown',...r,button:'left',clickCount:1});win.webContents.sendInputEvent({type:'mouseUp',...r,button:'left',clickCount:1})}await sleep(350)};
const capture=async name=>{assert(!win.isVisible()&&!win.isFocused());const state=await js('(()=>{const sels=[".side-menu",".side-menu .menu-item",".side-menu .menu-item.active",".player-bar",".player-bar .btn-play",".player-bar .player-title"];return Object.fromEntries(sels.map(sel=>{const e=document.querySelector(sel);if(!e)return[sel,null];const c=getComputedStyle(e),r=e.getBoundingClientRect();return[sel,{rect:[r.x,r.y,r.width,r.height],text:e.textContent,classes:e.className,background:c.backgroundColor,color:c.color,border:c.borderTopWidth,radius:c.borderTopLeftRadius,fontSize:c.fontSize}]}))})()');fs.writeFileSync(file('electron-'+name+'.png'),(await win.webContents.capturePage()).toPNG());records.push({name,state});};
if(!await js('document.querySelector(".side-menu")?.classList.contains("open")'))await mouse('.menu-btn',true);
await js('window.shellWire("settings.update",{playerBar:{mode:"standard",modeSource:"user",visibility:"visible"}}).then(window.compactFixture.settings)');await sleep(500);
win.webContents.sendInputEvent({type:'mouseMove',x:630,y:15});await capture('default-standard');
await style(inputs.normal);await capture('normal-specificity');
await style(inputs.custom);await capture('custom-standard');
await mouse('.side-menu .menu-group-toggle');await capture('navigation-hover');
await mouse('.side-menu .menu-group-toggle',true);win.webContents.sendInputEvent({type:'mouseMove',x:630,y:15});await sleep(300);await capture('navigation-selected');
await mouse('.side-menu .menu-group-toggle',true);win.webContents.sendInputEvent({type:'mouseMove',x:630,y:15});await sleep(300);
for(const mode of ['mini','compact']){await js('window.shellWire("settings.update",{playerBar:{mode:'+JSON.stringify(mode)+',modeSource:"user",visibility:"visible"}}).then(window.compactFixture.settings)');await sleep(500);await capture('custom-'+mode)}
await style('');await js('window.shellWire("settings.update",{playerBar:{mode:"standard",modeSource:"user",visibility:"visible"}}).then(window.compactFixture.settings)');await sleep(350);await capture('restored');
fs.writeFileSync(file('receipt.json'),JSON.stringify({hidden:true,records},null,2));win.destroy();db.close();app.quit();return;
`)
fs.writeFileSync(path.join(output,'capture.cjs'),host)
const env={...process.env,NODE_PATH:path.join(source,'node_modules'),TWILIGHT_GPUI_DEFAULT_HOME_PROBE:'library'};delete env.ELECTRON_RUN_AS_NODE
execFileSync(req('electron'),['--no-sandbox',path.join(output,'capture.cjs')],{cwd:output,env,windowsHide:true,stdio:'inherit',timeout:60000})
