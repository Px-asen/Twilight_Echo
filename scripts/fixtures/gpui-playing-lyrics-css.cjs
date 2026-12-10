'use strict'
const fs=require('node:fs'),assert=require('node:assert/strict'),original=require('./compiler.cjs'),{seed}=require('./compact-contract.cjs')
const variants={
 baseline:'',
 normal:'.lyric-row{padding:3px;background-color:#ffb3cc;color:#e3274f}.lyric-text{font-size:11px;color:#ee3344}.lyric-translation{font-size:9px}',
 authored:`.playing-music .lyrics-column{--lyrics-test-ink:#f6e4bf}
.playing-music .lyrics-list{max-width:510px!important}
.playing-music button.lyric-row{padding:18px 24px!important;border-radius:14px!important;border:1px solid #6f8e90!important;background-color:rgba(17,35,48,.52)!important}
.playing-music button.lyric-row.active{background-color:rgba(54,54,89,.8)!important;border-color:#bcb5d4!important}
.playing-music .lyric-text{font-size:21px!important;line-height:1.45!important;letter-spacing:.3px!important;color:var(--lyrics-test-ink)!important}
.playing-music .lyric-row.active .lyric-text{font-size:25px!important;color:#fff0cd!important}
.playing-music .lyric-translation{font-size:16px!important;line-height:1.4!important;color:#b9e7d0!important}
.playing-music .lyric-romanization{font-size:14px!important;line-height:1.3!important;color:#d4bfe9!important}
.playing-music .lyric-row:hover{border-color:#edd6a5!important;background-color:rgba(84,59,105,.82)!important}
.playing-music .lyric-voice--background .lyric-text{color:#a5dcee!important}
.playing-music .lyric-voice-translation{color:#c4e4c6!important}
@media(max-width:760px){.playing-music .lyrics-list{max-width:420px!important}.playing-music button.lyric-row{padding:14px 16px!important}.playing-music .lyric-text{font-size:18px!important}.playing-music .lyric-row.active .lyric-text{font-size:21px!important}}
html[data-theme='dark'] .playing-music .lyric-row.active{background-color:#3e3455!important}`,
 variables:'.playing-music .lyrics-column{--te-playback-lyric-text:#c6dce7;--te-playback-lyric-active-text:#fff0bd;--te-playback-lyric-translation:#b1dbc7;--te-playback-lyric-translation-active:#d3f3df;--te-playback-lyric-romanization:#bea5d4;--te-playback-lyric-romanization-active:#e2cef5}.playing-music .lyric-row.active{--te-playback-lyric-active-text:#f5c8de}',
 replaced:'.playing-music .lyric-text{font-size:29px!important;line-height:1.55!important;letter-spacing:-.3px!important;color:#c5e2f5!important}.playing-music .lyric-translation{font-size:18px!important;line-height:1.6!important}.playing-music .lyrics-list{max-width:420px!important}'
}
exports.prepareProject=p=>{p.name='歌词CSS与滚动跟随';p.base.css='';p.base.structured=undefined;p.base.editor=undefined;p.base.variables={};p.editor=undefined;p.tokens={pureWhite:{},dark:{}};p.values={pureWhite:{},dark:{}};p.css='';return p}
exports.importAsset=()=>{throw Error('Lyrics CSS fixture has no asset import')}
exports.run=async({win,js,wait,sleep,file,settings,playback,projection,unknown,rendererErrors})=>{
 const records=[],projects={},before=JSON.stringify(settings),inputs=[]
 const ui=async sel=>{await js(`(()=>{const e=document.querySelector(${JSON.stringify(sel)});if(!e||e.disabled)throw Error('missing enabled '+${JSON.stringify(sel)});e.click()})()`);await sleep(280)}
 const button=async(label,scope='document')=>{await js(`(()=>{const e=[...${scope}.querySelectorAll('button,summary')].find(e=>e.getClientRects().length&&getComputedStyle(e).visibility!=='hidden'&&e.textContent.trim()===${JSON.stringify(label)});if(!e||e.disabled)throw Error('missing '+${JSON.stringify(label)});e.click()})()`);await sleep(300)}
 const input=async(sel,value,event='change')=>{await js(`(()=>{const e=document.querySelector(${JSON.stringify(sel)});if(!e||e.disabled)throw Error('missing input');e.value=${JSON.stringify(value)};e.dispatchEvent(new Event(${JSON.stringify(event)},{bubbles:true}))})()`);await sleep(350)}
 const close=async()=>{if(await js('!!document.querySelector(".workshop-workspace:popover-open")'))await ui('[data-workshop-context-close]')}
 const stored=()=>{const profile=fs.readdirSync(file('.')).find(n=>n.startsWith('profile-')),folder=file(profile+'/appearance-workshop');if(!fs.existsSync(folder))return null;return fs.readdirSync(folder).filter(n=>/^[a-f0-9-]{36}\.json$/.test(n)).map(n=>JSON.parse(fs.readFileSync(folder+'/'+n))).sort((a,b)=>b.revision-a.revision)[0]||null}
 const saved=async predicate=>{for(let i=0;i<80;i++){const p=stored();if(p&&predicate(p))return p;await sleep(100)}throw Error('Saved project predicate failed')}
 const point=async(sel,fraction=.5)=>js(`(()=>{const e=document.querySelector(${JSON.stringify(sel)});if(!e)throw Error('missing '+${JSON.stringify(sel)});const r=e.getBoundingClientRect();return{x:Math.round(r.x+r.width*${fraction}),y:Math.round(r.y+r.height/2)}})()`)
 const move=async sel=>{win.webContents.sendInputEvent({type:'mouseMove',...(sel?await point(sel):{x:20,y:130})});await sleep(300)}
 const clickAt=async p=>{for(const type of ['mouseMove','mouseDown','mouseUp'])win.webContents.sendInputEvent({type,...p,button:'left',clickCount:1});await sleep(450)}
 const click=async sel=>clickAt(await point(sel))
 const seek=async seconds=>{const p=await point('.progress-slider',seconds/playback.duration);await clickAt(p);await sleep(1800);inputs.push({kind:'progressSeek',requested:seconds,actual:playback.position,point:p});assert(Math.abs(playback.position-seconds)<.6,'actual progress seek failed')}
 const style=async key=>{await js(`(()=>{let e=document.getElementById('lyrics-css-original');if(!e){e=document.createElement('style');e.id='lyrics-css-original';document.head.append(e)}e.textContent=${JSON.stringify(original.compileWorkshopTheme(projects[key]).css)}})()`);await sleep(1700)}
 const tone=async value=>{await js('window.shellWire("switchTone",'+JSON.stringify(value)+').then(window.compactFixture.settings)');await sleep(1800)}
 const describe=()=>{
  const desc=e=>{const c=getComputedStyle(e),r=e.getBoundingClientRect();return{tag:e.tagName.toLowerCase(),classes:e.className,text:e.textContent.trim(),rect:[r.x,r.y,r.width,r.height],color:c.color,background:c.backgroundColor,image:c.backgroundImage,border:c.borderTopColor,borderWidth:c.borderTopWidth,radius:c.borderTopLeftRadius,font:c.fontSize,fontWeight:c.fontWeight,lineHeight:c.lineHeight,tracking:c.letterSpacing,padding:[c.paddingTop,c.paddingRight,c.paddingBottom,c.paddingLeft],margin:[c.marginTop,c.marginRight,c.marginBottom,c.marginLeft],gap:c.gap,opacity:c.opacity,transform:c.transform,filter:c.filter,display:c.display,visibility:c.visibility,hover:e.matches(':hover'),focus:e.matches(':focus'),focusVisible:e.matches(':focus-visible'),disabled:!!e.disabled,current:e.getAttribute('aria-current'),label:e.getAttribute('aria-label'),inline:e.getAttribute('style')}}
  const page=document.querySelector('.playing-music'),selectors=['.lyrics-column','.lyrics-head','.lyrics-scroll','.lyrics-list','.lyric-row','.lyric-row-content','.lyric-text','.lyric-translation','.lyric-romanization','.lyric-voice','.lyric-voice-translation','.lyric-voice-romanization','.lyric-word']
  return{viewport:[innerWidth,innerHeight],theme:document.documentElement.dataset.theme,motion:document.documentElement.dataset.teMotion,selectors:Object.fromEntries(selectors.map(s=>[s,[...page.querySelectorAll(s)].map(desc)])),focused:desc(document.activeElement),time:page.querySelector('.time-chip')?.textContent.trim(),source:window.shellDiagnostics().store}
 }
 const capture=async(name,key,keep=false)=>{if(!keep)await move(null);await sleep(300);assert(!win.isVisible()&&!win.isFocused());const computed=await js('('+describe.toString()+')()'),projected=projection();assert(computed.selectors['.lyric-row'].length>0,'no real lyric rows');assert(Math.abs(computed.source.clock-playback.position)<.01,'renderer playback clock is stale');assert.equal(computed.source.queue.occurrenceId,projected.queue.occurrenceId,'renderer occurrence is stale');assert.equal(computed.source.player,projected.track.title,'renderer title is stale');const record={name,projectKey:key,computed,playback:{...playback},projection:projected};records.push(record);fs.writeFileSync(file(name+'.json'),JSON.stringify(record,null,2));fs.writeFileSync(file(name+'.png'),(await win.webContents.capturePage()).toPNG());fs.writeFileSync(file('playing-lyrics-css-cases.json'),JSON.stringify({variants,projects,seed,records,inputs},null,2));return record}
 const rowPoint=async text=>js(`(()=>{const e=[...document.querySelectorAll('.playing-music .lyric-row')].find(e=>e.textContent.includes(${JSON.stringify(text)}));if(!e)throw Error('row missing');const r=e.getBoundingClientRect(),v=e.closest('.lyrics-scroll').getBoundingClientRect();if(r.y+r.height/2<v.y||r.y+r.height/2>v.bottom)throw Error('row outside viewport');return{x:Math.round(r.x+r.width/2),y:Math.round(r.y+r.height/2)}})()`)
 try{
  await js('window.previewBoundary=true');await ui('.appearance-btn');await wait('document.querySelector(".appearance-page")');await ui('[aria-label="主题选项"]');await button('高级工具');await button('项目与发布');await close();await saved(()=>true)
  for(const key of Object.keys(variants)){await ui('[data-creator-part="inner-panel"]');await wait('document.querySelector(".workshop-context-bar")');await button('更多','document.querySelector(".workshop-context-bar")');await input('[aria-label="调整分组"]','高级 CSS');await input('[aria-label="高级 CSS"]',variants[key],'input');projects[key]=await saved(p=>p.css===variants[key]);await close()}
  await ui('.appearance-btn');await wait('!document.querySelector(".appearance-creation-actions")');await ui('.back-btn');await wait('!document.querySelector(".appearance-page")')
  await tone('pureWhite');win.setContentSize(1264,727);await click('.player-cover-slot');await wait('document.querySelectorAll(".playing-music .lyric-row").length>=10');await sleep(1800)
  await style('baseline');const baseline=await capture('baseline','baseline');assert.equal(playback.position,12.75);assert(baseline.computed.selectors['.lyric-translation'].length>0);assert(baseline.computed.selectors['.lyric-romanization'].length>0)
  await style('normal');await capture('normal-loses','normal')
  await style('authored');await capture('authored','authored')
  const destination=await rowPoint('18 destination');win.webContents.sendInputEvent({type:'mouseMove',...destination});await sleep(350);await capture('row-hover','authored',true)
  await clickAt(destination);await sleep(1800);assert.equal(playback.position,18);inputs.push({kind:'lyricRowClick',text:'18 destination',actual:playback.position,point:destination});const anchored=await capture('seek-18','authored')
  const beforeBrowse=playback.position,p=await point('.lyrics-scroll');win.webContents.sendInputEvent({type:'mouseWheel',...p,deltaX:0,deltaY:-250,canScroll:true});await sleep(450);const away=await capture('browse-away','authored');assert.equal(playback.position,beforeBrowse)
  await sleep(5400);const followed=await capture('browse-returned','authored');assert.equal(playback.position,beforeBrowse)
  const currentY=record=>record.computed.selectors['.lyric-row'].find(r=>r.current==='true').rect[1]
  assert(Math.abs(currentY(away)-currentY(anchored))>10,'wheel did not move the real lyric row');assert(Math.abs(currentY(followed)-currentY(anchored))<2,'five-second recovery did not return to follow position')
  inputs.push({kind:'wheelBrowse',deltaY:-250,retained:beforeBrowse,anchorY:currentY(anchored),awayY:currentY(away),returnedY:currentY(followed),away:away.computed.selectors['.lyric-row'].map(r=>r.rect),returned:followed.computed.selectors['.lyric-row'].map(r=>r.rect)})
  await style('replaced');await capture('same-window-replaced','replaced')
  await style('variables');await capture('local-variables','variables')
  await style('authored');await tone('dark');await capture('authored-dark','authored')
  win.setContentSize(600,900);await tone('pureWhite');await capture('authored-600','authored')
  win.setContentSize(1264,727);await tone('dark');await tone('pureWhite');await style('baseline');await capture('restored','baseline')
  await click('.next-button');await wait('document.querySelector(".playing-music .lyric-word")');await seek(3);const duet=await capture('duet-baseline','baseline')
  await style('authored');await capture('duet-authored','authored')
  await seek(5.2);const ended=await capture('duet-support-ended','authored')
  const supporting=record=>record.computed.selectors['.lyric-voice'].filter(r=>r.classes.includes('lyric-voice--supporting-visible')).length
  assert(supporting(duet)>0,'TTML response did not enter');assert.equal(supporting(ended),0,'TTML response did not leave')
  await click('.next-button');await wait('[...document.querySelectorAll(".playing-music .lyric-row")].some(e=>e.disabled)');await style('baseline');const plain=await capture('untimed','baseline');const oldPosition=playback.position;await clickAt(await rowPoint('untimed line'));await sleep(300);assert.equal(playback.position,oldPosition);assert(plain.computed.selectors['.lyric-row'].every(r=>r.disabled));await capture('untimed-no-seek','baseline')
  await click('.previous-button');await click('.previous-button');await wait('document.querySelector(".playing-music .lyric-romanization")');await seek(12.75);await capture('returned-lrc','baseline')
  // The shared host collects every console level under rendererErrors. Reading
  // rects of the original controller's content-visibility:hidden rows produces
  // this Chromium diagnostic; keep it separately and reject all other messages.
  const expectedMessage=e=>e==='Rendering was performed in a subtree hidden by content-visibility.'||e==='Rendering was performed in a subtree hidden by content-visibility. Further messages will be suppressed.'
  const expectedConsole=rendererErrors.filter(expectedMessage)
  const errors=rendererErrors.filter(e=>!expectedMessage(e))
  await js('document.getElementById("lyrics-css-original").remove()');assert.equal(JSON.stringify(settings),before);assert.deepEqual(unknown,[]);assert.deepEqual(errors,[])
  fs.writeFileSync(file('receipt.json'),JSON.stringify({hidden:true,physicalAudio:false,originalRenderer:true,originalParserAndController:true,originalPresentationService:true,settingsUnchanged:true,records,inputs,unknown,rendererErrors:errors,expectedConsole,checks:{stateCount:records.length,editorSaveReadback:true,sourceCompilerOnProduction:true,timedRowSeek:18,browseRetainsClock:true,browseReturnDelayMs:5400,untimedDisabled:true,translationAndRomanization:true,duet:true},installation:'Original Workshop save/compile/render. Native separately verifies actual Workshop Apply, reopen and uninstall.'},null,2))
 }catch(error){fs.writeFileSync(file('failure.json'),JSON.stringify({error:String(error),states:records.map(r=>r.name),text:await js('document.body.innerText')},null,2));throw error}
}
