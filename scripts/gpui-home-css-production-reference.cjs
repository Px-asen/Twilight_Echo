'use strict'
const fs=require('node:fs'),path=require('node:path'),{createRequire}=require('node:module'),{execFileSync}=require('node:child_process')
const [source,base,casesFile,output]=process.argv.slice(2,6).map(p=>path.resolve(p))
fs.mkdirSync(path.dirname(output),{recursive:true});fs.mkdirSync(output)
for(const name of ['service.cjs','tracks.json'])fs.copyFileSync(path.join(base,name),path.join(output,name))
const cases=JSON.parse(fs.readFileSync(casesFile,'utf8')).filter(c=>process.argv[6]==='controls' ? c.state!=='empty' : ['baseline','ancestor-and-tag','variables','local-variable','type-and-spacing','restored'].includes(c.name))
let host=fs.readFileSync(path.join(__dirname,'fixtures/gpui-preset-shell-electron.cjs'),'utf8')
host=host.replace("win.loadFile(file('bundle/fixture.html'))",'win.loadFile('+JSON.stringify(path.join(base,'bundle/fixture.html'))+')')
const marker="await js('document.fonts.ready.then(()=>true)')"
if(!host.includes(marker))throw Error('Original home entry moved')
host=host.replace(marker,`${marker};
const records=[];
await js('window.shellWire("settings.update",{playerBar:{mode:"standard",modeSource:"user",visibility:"visible"}}).then(window.compactFixture.settings)');
if(await js('document.querySelector(".side-menu")?.classList.contains("open")')){await js('document.querySelector(".menu-btn").click()');await sleep(300)}
for(const item of ${JSON.stringify(cases)}){
 await js('(()=>{let s=document.getElementById("home-css-production");if(!s){s=document.createElement("style");s.id="home-css-production";document.head.append(s)}s.textContent='+JSON.stringify(item.css)+'})()');await sleep(450);
 win.webContents.sendInputEvent({type:'mouseMove',x:10,y:20});await sleep(120);assert(!win.isVisible()&&!win.isFocused());
 const state=await js('('+${JSON.stringify((()=>{
  const desc=e=>{if(!e)return null;const r=e.getBoundingClientRect(),s=getComputedStyle(e);return{rect:[r.x,r.y,r.width,r.height],color:s.color,background:s.backgroundColor,font:s.fontSize,lineHeight:s.lineHeight,tracking:s.letterSpacing,text:e.textContent.trim()}}
  return{viewport:[innerWidth,innerHeight],nodes:Object.fromEntries(['home','feature-card','hero-inner','hero-copy','hero-track-info','hero-title','hero-artist','hero-meta','hero-album','hero-audio-meta','figures','hero-actions','transport-play','transport-play-label','hero-secondary'].map(n=>[n,desc(document.querySelector('.'+n))]))}
 }).toString())}+')()');
 fs.writeFileSync(file(item.name+'.png'),(await win.webContents.capturePage()).toPNG());fs.writeFileSync(file(item.name+'.json'),JSON.stringify(state,null,2));records.push({name:item.name,state});
}
await js('document.getElementById("home-css-production").remove()');
fs.writeFileSync(file('receipt.json'),JSON.stringify({hidden:true,records,restored:true,method:'Original complete Home renderer; exact authored CSS from saved Workshop cases'},null,2));win.destroy();db.close();app.quit();return;
`)
fs.writeFileSync(path.join(output,'capture.cjs'),host)
const req=createRequire(path.join(source,'package.json')),env={...process.env,NODE_PATH:path.join(source,'node_modules'),TWILIGHT_GPUI_DEFAULT_HOME_PROBE:'library'};delete env.ELECTRON_RUN_AS_NODE
execFileSync(req('electron'),['--no-sandbox',path.join(output,'capture.cjs')],{cwd:output,env,windowsHide:true,stdio:'inherit',timeout:120000})
