'use strict'
const fs=require('node:fs'),path=require('node:path'),{createRequire}=require('node:module'),{execFileSync}=require('node:child_process')
const [source,base,output]=process.argv.slice(2,5).map(p=>path.resolve(p))
const motionOnly=['motion','motion-color'].includes(process.argv[5])
const motionColor=process.argv[5]==='motion-color'
fs.mkdirSync(path.dirname(output),{recursive:true});fs.mkdirSync(output)
for(const name of ['service.cjs','tracks.json'])fs.copyFileSync(path.join(base,name),path.join(output,name))
fs.copyFileSync(path.join(__dirname,'fixtures/gpui-home-hero-electron.cjs'),path.join(output,'hero.cjs'))
let host=fs.readFileSync(path.join(__dirname,'fixtures/gpui-preset-shell-electron.cjs'),'utf8')
host=host.replace("win.loadFile(file('bundle/fixture.html'))",'win.loadFile('+JSON.stringify(path.join(base,'bundle/fixture.html'))+')')
const marker="await js('document.fonts.ready.then(()=>true)')"
if(!host.includes(marker))throw Error('Original home entry moved')
host=host.replace(marker,`${marker};
const records=[],trace=[];
await wait("!!document.querySelector('.hero-progress-track')");
if(await js('document.querySelector(".side-menu")?.classList.contains("open")')){await js('document.querySelector(".menu-btn").click()');await sleep(250)}
const describe=()=>{
 const desc=(e,pseudo)=>{if(!e)return null;const r=e.getBoundingClientRect(),s=getComputedStyle(e,pseudo);return{rect:[r.x,r.y,r.width,r.height],color:s.color,background:s.backgroundColor,image:s.backgroundImage,transform:s.transform,transition:s.transitionDuration,easing:s.transitionTimingFunction,top:s.top,bottom:s.bottom,radius:s.borderTopLeftRadius,font:s.fontSize,lineHeight:s.lineHeight,tracking:s.letterSpacing,padding:s.padding,text:e.textContent.trim(),hover:e.matches(':hover'),active:e.matches(':active')}};
 return {viewport:[innerWidth,innerHeight],nodes:Object.fromEntries(['hero-progress','hero-progress-track','hero-time','hero-actions','transport-play','hero-secondary'].map(n=>[n,desc(document.querySelector('.'+n))])),trackBefore:desc(document.querySelector('.hero-progress-track'),'::before'),fill:desc(document.querySelector('.hero-progress-track span')),clock:window.shellDiagnostics().store.clock,queue:window.shellDiagnostics().store.queue};
};
const point=async(selector,fraction=.5)=>js('(()=>{const r=document.querySelector('+JSON.stringify(selector)+').getBoundingClientRect();return{x:Math.round(r.x+r.width*'+fraction+'),y:Math.round(r.y+r.height/2)}})()');
const move=async(selector,fraction=.5)=>{const p=selector?await point(selector,fraction):{x:1220,y:75};win.webContents.sendInputEvent({type:'mouseMove',...p});return p};
const input=(type,p)=>win.webContents.sendInputEvent({type,...p,button:'left',clickCount:1});
const shot=async(name,delay=240)=>{await sleep(delay);assert(!win.isVisible()&&!win.isFocused());const state=await js('('+describe.toString()+')()');fs.writeFileSync(file(name+'.png'),(await win.webContents.capturePage()).toPNG());fs.writeFileSync(file(name+'.json'),JSON.stringify(state,null,2));records.push({name,state});return state;};
const css=async(value)=>{await js('(()=>{let s=document.getElementById("home-transport-author");if(!s){s=document.createElement("style");s.id="home-transport-author";document.head.append(s)}s.textContent='+JSON.stringify(value)+'})()');};
const authored='.home{--te-player-bar-progress-track:#afc7b5!important;--te-player-bar-progress-fill:linear-gradient(90deg,#864467,#ad5a90)!important}.hero-progress{max-width:390px!important;margin-top:30px!important}.hero-time{font-size:16px!important;color:#28564e!important;letter-spacing:1px!important}';
if(!${motionOnly}){
await move(null);await shot('progress-baseline');
await move('.hero-progress-track');await shot('progress-hover');
const seek=await move('.hero-progress-track',.317);input('mouseDown',seek);input('mouseUp',seek);await wait('Math.abs(window.shellDiagnostics().store.clock-58.011)<.5');await move(null);await shot('progress-seek');
await css(authored);await shot('progress-authored');await move('.hero-progress-track');await shot('progress-authored-hover');
await css('');await move(null);await shot('progress-restored');
}
await js('window.shellWire("settings.update",{playerBar:{mode:"standard",modeSource:"user",visibility:"visible"}}).then(window.compactFixture.settings)');await wait("!!document.querySelector('.transport-play.is-labelled')");
if(${motionColor})await css('.home .transport-button.transport-play{color:#ffe3a1!important}.home .transport-button.transport-play:hover{color:#bcecff!important}');
await move(null);await shot('button-baseline');
const play=await move('.transport-play.is-labelled');await shot('button-hover');
input('mouseDown',play);await shot('button-pressed');
await move(null);input('mouseUp',{x:1220,y:75});await shot('button-released-outside');
if(${motionOnly}){
 const frames=[];let armed=false,start=0;
 const paint=(_e,_dirty,image)=>{if(armed)frames.push({at:Date.now()-start,image});};
 win.webContents.on('paint',paint);
 await js('(()=>{window.homeMotionSamples=[];window.homeMotionActive=true;const sample=()=>{const e=document.querySelector(".transport-play"),s=getComputedStyle(e),r=e.getBoundingClientRect();window.homeMotionSamples.push({at:performance.now(),transform:s.transform,color:s.color,background:s.backgroundColor,rect:[r.x,r.y,r.width,r.height]});if(window.homeMotionActive)requestAnimationFrame(sample)};requestAnimationFrame(sample)})()');
 start=Date.now();armed=true;
 win.webContents.sendInputEvent({type:'mouseMove',...play});await sleep(42);input('mouseDown',play);await sleep(42);
 const reversedAt=Date.now()-start;
 win.webContents.sendInputEvent({type:'mouseMove',x:1220,y:75});input('mouseUp',{x:1220,y:75});await sleep(350);
 armed=false;win.webContents.off('paint',paint);
 const samples=await js('(()=>{window.homeMotionActive=false;return window.homeMotionSamples})()');
 for(let i=0;i<frames.length;i++)fs.writeFileSync(file('motion-frame-'+String(i).padStart(2,'0')+'.png'),frames[i].image.toPNG());
 fs.writeFileSync(file('motion.json'),JSON.stringify({frames:frames.map(({at},i)=>({at,image:'motion-frame-'+String(i).padStart(2,'0')+'.png'})),samples,reversedAt},null,2));
 assert(samples.some(s=>s.transform.startsWith('matrix(')),'no actual transition frame');
 await shot('button-motion-restored');
}
assert.equal(await js('window.shellDiagnostics().store.queue.total'),12);
await css('');fs.writeFileSync(file('receipt.json'),JSON.stringify({completed:true,hidden:true,records,authored,trace:heroHost.seq,queuePreserved:true,source:'Original LocalDashboard and DashboardPlaybackProgress; process-local pointer events'},null,2));win.destroy();db.close();app.quit();return;
`)
fs.writeFileSync(path.join(output,'capture.cjs'),host)
const req=createRequire(path.join(source,'package.json')),env={...process.env,NODE_PATH:path.join(source,'node_modules'),TWILIGHT_GPUI_DEFAULT_HOME_PROBE:'hero-hidden'};delete env.ELECTRON_RUN_AS_NODE
execFileSync(req('electron'),['--no-sandbox',path.join(output,'capture.cjs')],{cwd:output,env,windowsHide:true,stdio:'inherit',timeout:120000})
