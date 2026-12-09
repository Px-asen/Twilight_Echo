'use strict'
const fs = require('node:fs'), path = require('node:path'), {createRequire} = require('node:module'), {execFileSync} = require('node:child_process')
const [source, base, output] = process.argv.slice(2, 5).map(p => path.resolve(p))
const req = createRequire(path.join(source, 'package.json'))
fs.mkdirSync(output, {recursive: false})
for (const name of ['service.cjs', 'tracks.json']) fs.copyFileSync(path.join(base, name), path.join(output, name))
let host = fs.readFileSync(path.join(__dirname, 'fixtures/gpui-preset-shell-electron.cjs'), 'utf8')
host = host.replace("win.loadFile(file('bundle/fixture.html'))", 'win.loadFile(' + JSON.stringify(path.join(base, 'bundle/fixture.html')) + ')')
const marker = "await js('document.fonts.ready.then(()=>true)')"
if (!host.includes(marker)) throw Error('Original host marker moved')
host = host.replace(marker, `${marker};
const records=[];
const select=(i)=>'.figure:nth-child('+i+')';
const point=async(selector)=>js('(()=>{const r=document.querySelector('+JSON.stringify(selector)+').getBoundingClientRect();return{x:Math.round(r.x+r.width/2),y:Math.round(r.y+r.height/2)}})()');
const move=async(selector)=>{win.webContents.sendInputEvent({type:'mouseMove',...await point(selector)});await sleep(300)};
const click=async(selector)=>{const p=await point(selector);win.webContents.sendInputEvent({type:'mouseMove',...p});for(const type of ['mouseDown','mouseUp'])win.webContents.sendInputEvent({type,...p,button:'left',clickCount:1});await sleep(500)};
const capture=async(name)=>{
assert(!win.isVisible()&&!win.isFocused());
const state=await js('('+(()=>{
 const describe=e=>{const c=getComputedStyle(e),r=e.getBoundingClientRect();return {rect:[r.x,r.y,r.width,r.height],text:e.textContent.trim(),fontFamily:c.fontFamily,fontSize:c.fontSize,fontWeight:c.fontWeight,lineHeight:c.lineHeight,letterSpacing:c.letterSpacing,fontFeatures:c.fontFeatureSettings,fontVariantNumeric:c.fontVariantNumeric,color:c.color,background:c.background,backgroundColor:c.backgroundColor,border:c.border,padding:c.padding,gap:c.gap,transform:c.transform,outline:c.outline,outlineOffset:c.outlineOffset,transition:c.transition}};
 return {viewport:[innerWidth,innerHeight],active:document.activeElement?.className,figures:[...document.querySelectorAll('.figure')].map(e=>({card:describe(e),icon:describe(e.querySelector('.figure-icon')),value:describe(e.querySelector('strong')),label:describe(e.querySelector('.figure-copy span')),arrow:describe(e.querySelector('.figure-arrow')),hover:e.matches(':hover'),focusVisible:e.matches(':focus-visible')})),container:describe(document.querySelector('.home-inner')),grid:describe(document.querySelector('.figures'))};
}).toString()+')()');
fs.writeFileSync(file('electron-'+name+'.png'),(await win.webContents.capturePage()).toPNG());records.push({name,state});
};
await js('window.shellWire("settings.update",{playerBar:{mode:"standard",modeSource:"user",visibility:"visible"}}).then(window.compactFixture.settings)');
if(!await js('document.querySelector(".side-menu")?.classList.contains("open")'))await click('.menu-btn');
for(const tone of ['pureWhite','dark']){
 await js('window.shellWire("switchTone",'+JSON.stringify(tone)+').then(window.compactFixture.settings)');await sleep(350);
 win.webContents.sendInputEvent({type:'mouseMove',x:630,y:15});await sleep(300);await capture(tone+'-normal');
 await move(select(2));await capture(tone+'-hover');
}
await js('window.shellWire("switchTone","pureWhite").then(window.compactFixture.settings)');
win.webContents.sendInputEvent({type:'mouseMove',x:630,y:15});
await js('document.querySelector(".figure").focus()');
win.webContents.sendInputEvent({type:'keyDown',keyCode:'Tab'});win.webContents.sendInputEvent({type:'keyUp',keyCode:'Tab'});await sleep(200);await capture('keyboard-focus');
await js('document.activeElement.blur()');
if(await js('document.querySelector(".side-menu")?.classList.contains("open")'))await click('.menu-btn');
for(const width of [860,700,600]){
 win.setContentSize(width,900);await sleep(350);
 await js('(()=>{const h=document.querySelector(".home"),f=document.querySelector(".figures");h.scrollTop+=f.getBoundingClientRect().top-h.getBoundingClientRect().top-80})()');
 win.webContents.sendInputEvent({type:'mouseMove',x:300,y:15});await sleep(350);await capture('width-'+width);
}
win.setContentSize(1264,727);await sleep(350);
if(!await js('document.querySelector(".side-menu")?.classList.contains("open")'))await click('.menu-btn');
for(const index of [1,2,3]){
 await click(select(index));
 const route=await js('({title:document.querySelector("h1")?.textContent,classes:[...document.querySelectorAll("main,.main-content > *")].map(e=>e.className),text:document.querySelector(".main-content")?.textContent.slice(0,250)})');
 records.push({name:'route-'+index,route});
 await click('.menu-nav > .menu-item');
 await wait('document.querySelectorAll(".figure").length===3');
}
fs.writeFileSync(file('receipt.json'),JSON.stringify({hidden:true,records},null,2));win.destroy();db.close();app.quit();return;
`)
fs.writeFileSync(path.join(output, 'capture.cjs'), host)
const env = {...process.env, NODE_PATH: path.join(source, 'node_modules'), TWILIGHT_GPUI_DEFAULT_HOME_PROBE: 'library'}
delete env.ELECTRON_RUN_AS_NODE
execFileSync(req('electron'), ['--no-sandbox', path.join(output, 'capture.cjs')], {cwd:output,env,windowsHide:true,stdio:'inherit',timeout:60000})
