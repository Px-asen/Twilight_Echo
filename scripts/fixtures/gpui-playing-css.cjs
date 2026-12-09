'use strict'
const fs=require('node:fs'),assert=require('node:assert/strict'),original=require('./compiler.cjs')
const variants={
 baseline:'',
 normal:'.track-title{color:#ee3344;font-size:19px}.time-chip{color:#ff0000;background-color:#ffd1dd}.visualizer-toggle-button{width:28px;background-color:#f8b8c8}',
 authored:`.playing-music{--playing-test-ink:#ffe1a8}
.playing-music .stage .cover-meta{background-color:rgba(15,23,42,.42)!important;border-radius:14px!important;padding:8px 14px!important}
.playing-music h1.track-title{color:var(--playing-test-ink)!important;font-size:30px!important;line-height:1.3!important;letter-spacing:.8px!important}
.playing-music p.track-title{color:#ff0000!important}
.playing-music p.track-artist{color:#c6e8da!important;font-size:17px!important}
.playing-music p.track-album{color:#d4c6f0!important}
.playing-music .cover-metadata-link:hover{color:#ffffff!important;background-color:rgba(109,63,126,.6)!important;text-decoration:underline!important}
.playing-music .cover-metadata-link:focus-visible{outline:2px solid #e4c294!important;outline-offset:3px!important}
.playing-music .cover-frame{border-radius:18px!important;box-shadow:0 12px 24px rgba(7,15,28,.3)!important}
.playing-music .cover-image{border-radius:inherit!important}
.playing-music button.visualizer-toggle-button{width:44px!important;height:44px!important;color:#ffe1a8!important;background-color:rgba(34,65,72,.88)!important;border-color:#8bbcaf!important;border-radius:12px!important}
.playing-music button.visualizer-toggle-button:hover{color:#ffffff!important;background-color:#6e4b7c!important;transform:none!important}
.playing-music button.visualizer-toggle-button:focus-visible{outline:2px solid #e4c294!important;outline-offset:3px!important}
.playing-music .playback-time .time-chip{color:#ffe1a8!important;background-color:rgba(34,65,72,.88)!important;border-color:#8bbcaf!important;border-radius:12px!important}
html[data-theme='dark'] .playing-music .time-chip{background-color:#4e315f!important}
@media(max-width:760px){.playing-music h1.track-title{font-size:25px!important}.playing-music .playback-time{right:20px!important}.playing-music button.visualizer-toggle-button{left:20px!important}}`,
 variables:`.playing-music{--te-playback-track-title:#fee0a2;--te-playback-track-artist:#b3e5d3;--te-playback-track-album:#d5c0ed;--te-playback-control-text:#ffdf9f;--te-playback-control-surface:rgba(64,43,83,.85);--te-playback-control-border:#a68cb8;--te-playback-control-hover-text:#ffffff;--te-playback-control-hover-surface:#725484;--te-playback-control-hover-border:#e4c7fa}
.playing-music .cover-meta{--te-playback-track-title:#c7f3df}`,
 replaced:`.playing-music h1.track-title{color:#b8defa!important;font-size:35px!important;letter-spacing:-.5px!important}.playing-music .time-chip{color:#d6ebff!important;background-color:#254b6d!important}.playing-music button.visualizer-toggle-button{color:#d6ebff!important;background-color:#254b6d!important}`
}
exports.prepareProject=p=>{p.name='播放页CSS入口';p.base.css='';p.base.structured=undefined;p.base.editor=undefined;p.base.variables={};p.editor=undefined;p.tokens={pureWhite:{},dark:{}};p.values={pureWhite:{},dark:{}};p.css='';return p}
exports.importAsset=()=>{throw Error('Playing CSS fixture has no asset import')}
exports.run=async({win,js,wait,sleep,file,settings,playback,projection,unknown,rendererErrors})=>{
 const records=[],projects={},before=JSON.stringify(settings)
 const ui=async sel=>{await js(`(()=>{const e=document.querySelector(${JSON.stringify(sel)});if(!e||e.disabled)throw Error('missing enabled '+${JSON.stringify(sel)});e.click()})()`);await sleep(280)}
 const button=async(label,scope='document')=>{await js(`(()=>{const e=[...${scope}.querySelectorAll('button,summary')].find(e=>e.getClientRects().length&&getComputedStyle(e).visibility!=='hidden'&&e.textContent.trim()===${JSON.stringify(label)});if(!e||e.disabled)throw Error('missing '+${JSON.stringify(label)});e.click()})()`);await sleep(300)}
 const input=async(sel,value,event='change')=>{await js(`(()=>{const e=document.querySelector(${JSON.stringify(sel)});if(!e||e.disabled)throw Error('missing input');e.value=${JSON.stringify(value)};e.dispatchEvent(new Event(${JSON.stringify(event)},{bubbles:true}))})()`);await sleep(350)}
 const close=async()=>{if(await js('!!document.querySelector(".workshop-workspace:popover-open")'))await ui('[data-workshop-context-close]')}
 const stored=()=>{const profile=fs.readdirSync(file('.')).find(n=>n.startsWith('profile-')),folder=file(profile+'/appearance-workshop');if(!fs.existsSync(folder))return null;return fs.readdirSync(folder).filter(n=>/^[a-f0-9-]{36}\.json$/.test(n)).map(n=>JSON.parse(fs.readFileSync(folder+'/'+n))).sort((a,b)=>b.revision-a.revision)[0]||null}
 const saved=async predicate=>{for(let i=0;i<80;i++){const p=stored();if(p&&predicate(p))return p;await sleep(100)}throw Error('Saved project predicate failed')}
 const point=async sel=>js(`(()=>{const e=document.querySelector(${JSON.stringify(sel)});if(!e)throw Error('missing '+${JSON.stringify(sel)});const r=e.getBoundingClientRect();return{x:Math.round(r.x+r.width/2),y:Math.round(r.y+r.height/2)}})()`)
 const move=async sel=>{win.webContents.sendInputEvent({type:'mouseMove',...(sel?await point(sel):{x:20,y:130})});await sleep(300)}
 const click=async sel=>{const p=await point(sel);for(const type of ['mouseMove','mouseDown','mouseUp'])win.webContents.sendInputEvent({type,...p,button:'left',clickCount:1});await sleep(350)}
 const style=async key=>{await js(`(()=>{let e=document.getElementById('playing-css-original');if(!e){e=document.createElement('style');e.id='playing-css-original';document.head.append(e)}e.textContent=${JSON.stringify(original.compileWorkshopTheme(projects[key]).css)}})()`);await sleep(500)}
 const tone=async value=>{await js('window.shellWire("switchTone",'+JSON.stringify(value)+').then(window.compactFixture.settings)');await sleep(1400)}
 const describe=()=>{
  const desc=e=>{if(!e)return null;const c=getComputedStyle(e),r=e.getBoundingClientRect();return{tag:e.tagName.toLowerCase(),classes:e.className,text:e.textContent.trim(),rect:[r.x,r.y,r.width,r.height],color:c.color,background:c.backgroundColor,image:c.backgroundImage,border:c.borderTopColor,borderWidth:c.borderTopWidth,radius:c.borderTopLeftRadius,font:c.fontSize,fontWeight:c.fontWeight,lineHeight:c.lineHeight,tracking:c.letterSpacing,padding:[c.paddingTop,c.paddingRight,c.paddingBottom,c.paddingLeft],margin:[c.marginTop,c.marginRight,c.marginBottom,c.marginLeft],gap:c.gap,shadow:c.boxShadow,outline:c.outline,outlineOffset:c.outlineOffset,transform:c.transform,hover:e.matches(':hover'),focus:e.matches(':focus'),focusVisible:e.matches(':focus-visible'),display:c.display,visibility:c.visibility}}
  const selectors=['.playing-music','.playback-cover-view','.stage','.layout','.cover-column','.cover-frame','.cover-image','.cover-meta','.track-title','.track-artist','.track-album','.cover-metadata-link','.visualizer-toggle-button','.playback-time','.time-chip']
  const page=document.querySelector('.playing-music');return{viewport:[innerWidth,innerHeight],theme:document.documentElement.dataset.theme,rootFont:getComputedStyle(document.documentElement).fontSize,selectors:Object.fromEntries(selectors.map(s=>[s,[...(s==='.playing-music'?document:page)?.querySelectorAll(s)??[]].map(desc)])),source:window.shellDiagnostics().store,focused:desc(document.activeElement)}
 }
 const capture=async(name,key,keep=false)=>{if(!keep)await move(null);await sleep(250);assert(!win.isVisible()&&!win.isFocused());const computed=await js('('+describe.toString()+')()');assert.equal(computed.selectors['.playing-music'].length,1);const record={name,projectKey:key,computed,playback:{...playback},projection:projection()};records.push(record);fs.writeFileSync(file(name+'.json'),JSON.stringify(record,null,2));fs.writeFileSync(file(name+'.png'),(await win.webContents.capturePage()).toPNG());fs.writeFileSync(file('playing-css-cases.json'),JSON.stringify({variants,projects,records},null,2));return record}
 try{
  await js('window.previewBoundary=true');await ui('.appearance-btn');await wait('document.querySelector(".appearance-page")');await ui('[aria-label="主题选项"]');await button('高级工具');await button('项目与发布');await close();await saved(()=>true)
  for(const key of Object.keys(variants)){await ui('[data-creator-part="inner-panel"]');await wait('document.querySelector(".workshop-context-bar")');await button('更多','document.querySelector(".workshop-context-bar")');await input('[aria-label="调整分组"]','高级 CSS');await input('[aria-label="高级 CSS"]',variants[key],'input');projects[key]=await saved(p=>p.css===variants[key]);await close()}
  await ui('.appearance-btn');await wait('!document.querySelector(".appearance-creation-actions")');await ui('.back-btn');await wait('!document.querySelector(".appearance-page")')
  await tone('pureWhite');win.setContentSize(1264,727);await click('.player-cover-slot');await wait('document.querySelector(".playing-music .layout--single")');await sleep(1400)
  await style('baseline');await capture('baseline','baseline')
  await style('normal');await capture('normal-loses','normal')
  await style('authored');await capture('authored','authored')
  await move('.playing-music .track-artist .cover-metadata-link');await capture('artist-hover','authored',true)
  await move('.visualizer-toggle-button');await capture('control-hover','authored',true)
  await move(null);await js('document.querySelector(".playing-music .track-artist .cover-metadata-link").focus()');win.webContents.sendInputEvent({type:'keyDown',keyCode:'Tab',modifiers:['shift']});win.webContents.sendInputEvent({type:'keyUp',keyCode:'Tab',modifiers:['shift']});await capture('control-focus','authored',true)
  await js('document.activeElement?.blur()');await tone('dark');await capture('authored-dark','authored')
  await tone('pureWhite');await style('variables');await capture('local-variables','variables')
  await style('replaced');await capture('same-window-replaced','replaced')
  await style('authored');win.setContentSize(600,900);await tone('dark');await tone('pureWhite');await capture('authored-600','authored')
  await move('.visualizer-toggle-button');await capture('control-hover-600','authored',true)
  win.setContentSize(1264,727);await tone('dark');await tone('pureWhite');await style('baseline');await capture('restored','baseline')
  await click('.visualizer-toggle-button');await wait('document.querySelector(".visualizer-toggle-button--close")');await sleep(1000);await capture('visualizer-open','baseline')
  await click('.visualizer-toggle-button--close');await wait('!document.querySelector(".visualizer-toggle-button--close")');await sleep(1400);await capture('visualizer-returned','baseline')
  // The shared host records every console level in rendererErrors. This exact
  // console.log is the original visualizer's successful startup announcement.
  const expectedConsole=rendererErrors.filter(e=>e==='Twilight Echo audio visualizer ready. Waiting for host data.')
  const errors=rendererErrors.filter(e=>e!=='Twilight Echo audio visualizer ready. Waiting for host data.')
  await js('document.getElementById("playing-css-original").remove()');assert.equal(playback.position,67.71);assert.equal(JSON.stringify(settings),before);assert.deepEqual(unknown,[]);assert.deepEqual(errors,[])
  fs.writeFileSync(file('receipt.json'),JSON.stringify({hidden:true,physicalAudio:false,originalRenderer:true,originalPresentationService:true,settingsUnchanged:true,records,unknown,rendererErrors:errors,expectedConsole,checks:{stateCount:records.length,editorSaveReadback:true,sourceCompilerOnProduction:true,visualizerRoundtrip:true,retainedPosition:67.71},installation:'Original saved Workshop CSS is compiled by compileWorkshopTheme onto its production PlayingMusic. Native verifies Workshop Apply and restoration separately.'},null,2))
 }catch(error){fs.writeFileSync(file('failure.json'),JSON.stringify({error:String(error),states:records.map(r=>r.name),text:await js('document.body.innerText')},null,2));throw error}
}
