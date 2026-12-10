'use strict'
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict'),compiler=require('./compiler.cjs')
const variants={
 baseline:'',
 normal:'.title-bar-background{background-color:#ec5671}.menu-btn{color:#cc3344}.window-control-icon{width:25px}',
 authored:`.title-bar{--caption-ink:#315f65;--te-titlebar-feedback:#d6e7e8}
.title-bar .title-bar-background{background-color:#edf4f2!important;backdrop-filter:none!important}
.title-bar :is(.menu-btn,.back-btn,.login-btn,.settings-btn,.plugins-btn,.notification-btn,.control-btn){color:var(--caption-ink)!important}
.title-bar .title-bar-tools{--caption-ink:#755383}
.title-bar .menu-btn::before{background-color:#dbe8dd!important;border-radius:7px!important}
.title-bar .menu-btn:hover::before{background-color:#c3dcc9!important}
.title-bar .menu-btn:active::before{background-color:#93b7a1!important}
.title-bar button:focus-visible::before{outline:2px solid #b37632!important;outline-offset:1px!important}
.title-bar :is(.settings-btn,.plugins-btn)[aria-pressed='true']::before{background-color:#dbc8e9!important}
.title-bar .notification-btn[aria-expanded='true']::before{background-color:#d8c6e8!important}
.title-bar .control-btn.close:hover{background-color:#a33d65!important;color:white!important}
.title-bar .title-bar-icon{width:17px!important;height:17px!important;font-size:17px!important}
.title-bar .window-control-icon{width:15px!important;height:15px!important}
.title-bar .page-dock-action{color:#5e647e!important;background-color:#e0e4ef!important}
.title-bar .page-dock-action[aria-pressed='true']{background-color:#c7cde3!important}
.title-bar .page-dock-action:disabled{opacity:.3!important}
.title-bar .page-dock-action-label{font-size:11px!important}
html[data-theme='dark'] .title-bar .title-bar-background{background-color:#25333d!important}
html[data-theme='dark'] .title-bar{--caption-ink:#c4e1da}
html[data-theme='dark'] .title-bar .title-bar-tools{--caption-ink:#d8c5e4}
@media(max-width:760px){.title-bar .title-bar-background{background-color:#e9e1ef!important}}`,
 variables:'.title-bar{--te-titlebar-control-width:42px!important;--te-shell-control-text:#5f506e;--te-shell-control-hover:#d9cde5}.title-bar-start,.title-bar-tools,.title-bar-back{--te-titlebar-icon-size:20px!important}.title-bar-background{--te-titlebar-frosted-surface:#e8e0ed!important;backdrop-filter:none!important}',
 replaced:'.title-bar .title-bar-background{background-color:#e1edf5!important;backdrop-filter:none!important}.title-bar button{color:#3b6791!important}.title-bar .menu-btn::before{background-color:#c5deef!important;border-radius:12px!important}'
}
exports.create=async(...args)=>{
 const base=await require('./album-exercise.cjs').create(...args)
 const extra={'discord.getStatus':()=>({connected:false,enabled:false}),'settings.getCacheSize':()=>0}
 if(process.env.TWILIGHT_GPUI_TITLEBAR_SURFACES==='1')extra['extensions.list']=()=>[{pluginId:'caption-fixture',themes:[],ui:[{id:'sparkle',kind:'titleBarButton',title:'标题栏扩展'}]}]
 return{...base,handles:n=>n in extra||base.handles(n),command:(n,q)=>n in extra?extra[n](q):base.command(n,q)}
}
exports.prepareProject=p=>{p.name='标题栏CSS与窗口操作';p.base.css='';p.base.structured=undefined;p.base.editor=undefined;p.base.variables={};p.editor=undefined;p.tokens={pureWhite:{},dark:{}};p.values={pureWhite:{},dark:{}};p.css='';return p}
exports.importAsset=()=>{throw Error('Titlebar fixture has no assets')}
exports.run=async({win,js,wait,sleep,file,snap})=>{
 const records=[],projects={};let sourceKeyboardActivation=null
 const supplement=process.env.TWILIGHT_GPUI_TITLEBAR_SUPPLEMENT==='1'
 const motion=process.env.TWILIGHT_GPUI_TITLEBAR_MOTION==='1'
 const surfaces=process.env.TWILIGHT_GPUI_TITLEBAR_SURFACES==='1'
 const ui=async sel=>{await js(`(()=>{const e=document.querySelector(${JSON.stringify(sel)});if(!e||e.disabled)throw Error('missing enabled '+${JSON.stringify(sel)});e.click()})()`);await sleep(280)}
 const button=async(label,scope='document')=>{await js(`(()=>{const e=[...${scope}.querySelectorAll('button,summary')].find(e=>e.getClientRects().length&&getComputedStyle(e).visibility!=='hidden'&&e.textContent.trim()===${JSON.stringify(label)});if(!e||e.disabled)throw Error('missing '+${JSON.stringify(label)});e.click()})()`);await sleep(300)}
 const input=async(sel,value,event='change')=>{await js(`(()=>{const e=document.querySelector(${JSON.stringify(sel)});if(!e||e.disabled)throw Error('missing input');e.value=${JSON.stringify(value)};e.dispatchEvent(new Event(${JSON.stringify(event)},{bubbles:true}))})()`);await sleep(350)}
 const close=async()=>{if(await js('!!document.querySelector(".workshop-workspace:popover-open")'))await ui('[data-workshop-context-close]')}
 const stored=()=>{const profile=fs.readdirSync(file('.')).find(n=>n.startsWith('profile-')),folder=file(profile+'/appearance-workshop');if(!fs.existsSync(folder))return null;return fs.readdirSync(folder).filter(n=>/^[a-f0-9-]{36}\.json$/.test(n)).map(n=>JSON.parse(fs.readFileSync(folder+'/'+n))).sort((a,b)=>b.revision-a.revision)[0]||null}
 const saved=async predicate=>{for(let i=0;i<80;i++){const p=stored();if(p&&predicate(p))return p;await sleep(100)}throw Error('Saved project predicate failed')}
 const point=async sel=>js(`(()=>{const e=document.querySelector(${JSON.stringify(sel)});if(!e)throw Error('missing '+${JSON.stringify(sel)});const r=e.getBoundingClientRect();return{x:Math.round(r.x+r.width/2),y:Math.round(r.y+r.height/2)}})()`)
 const move=async sel=>{win.webContents.sendInputEvent({type:'mouseMove',...(sel?await point(sel):{x:15,y:60})});await sleep(220)}
 const click=async sel=>{const p=await point(sel);for(const type of ['mouseMove','mouseDown','mouseUp'])win.webContents.sendInputEvent({type,...p,button:'left',clickCount:1});await sleep(350)}
 const key=async code=>{for(const type of ['keyDown','keyUp'])win.webContents.sendInputEvent({type,keyCode:code});await sleep(200)}
 const style=async name=>{await js(`(()=>{let e=document.getElementById('titlebar-css-original');if(!e){e=document.createElement('style');e.id='titlebar-css-original';document.head.append(e)}e.textContent=${JSON.stringify(compiler.compileWorkshopTheme(projects[name]).css)}})()`);await sleep(400)}
 const describe=()=>{
  const props=c=>({color:c.color,background:c.backgroundColor,image:c.backgroundImage,border:c.borderTopColor,borderWidth:c.borderTopWidth,radius:c.borderTopLeftRadius,opacity:c.opacity,transform:c.transform,transition:c.transition,outline:c.outline,outlineOffset:c.outlineOffset,backdrop:c.backdropFilter,width:c.width,height:c.height,feedback:c.getPropertyValue('--te-titlebar-feedback'),press:[c.getPropertyValue('--te-lg-press-x'),c.getPropertyValue('--te-lg-press-y')],inset:[c.top,c.right,c.bottom,c.left]})
  const desc=e=>{const c=getComputedStyle(e),r=e.getBoundingClientRect();return{tag:e.tagName.toLowerCase(),classes:e.className,rect:[r.x,r.y,r.width,r.height],...props(c),pressed:e.getAttribute('aria-pressed'),expanded:e.getAttribute('aria-expanded'),disabled:!!e.disabled,hover:e.matches(':hover'),focus:e.matches(':focus'),focusVisible:e.matches(':focus-visible'),before:props(getComputedStyle(e,'::before')),after:props(getComputedStyle(e,'::after'))}}
  const selectors=['.title-bar','.title-bar-background','.title-bar-back','.title-bar-start','.title-bar-controls','.title-bar-tools','.title-bar-window-controls','.back-btn','.menu-btn','.login-btn','.dsp-btn','.zones-btn','.appearance-btn','.plugins-btn','.settings-btn:not(.dsp-btn):not(.zones-btn):not(.appearance-btn):not(.plugin-titlebar-btn)','.notification-btn','.control-btn.minimize','.control-btn.maximize','.control-btn.close','.title-bar-icon','.window-control-icon','.notification-dot','.page-dock','.page-dock-actions','.page-dock-action','.page-dock-action-label','.page-dock-divider']
  const root=getComputedStyle(document.documentElement),environment=Object.fromEntries(['--te-lg-context-rgb','--te-lg-context-material','--te-lg-context-label','--te-lg-context-rim','--te-lg-context-luminance','--te-local-bg','--te-app-bg'].map(name=>[name,root.getPropertyValue(name)]))
  return{viewport:[innerWidth,innerHeight],theme:document.documentElement.dataset.theme,environment,selectors:Object.fromEntries(selectors.map(s=>[s,[...document.querySelectorAll(s)].filter(e=>e.getClientRects().length&&!e.closest('[inert],[data-motion-snapshot]')).map(desc)])),menuOpen:document.querySelector('.side-menu')?.classList.contains('open'),active:document.activeElement?.className,page:window.shellDiagnostics?.().page}
 }
 const capture=async(name,projectKey,keep=false)=>{if(!keep)await move(null);await sleep(200);assert(!win.isVisible()&&!win.isFocused());const computed=await js('('+describe.toString()+')()');assert.equal(computed.selectors['.title-bar'].length,1);const record={name,projectKey,computed};records.push(record);fs.writeFileSync(file(name+'.json'),JSON.stringify(record,null,2));fs.writeFileSync(file(name+'.png'),(await win.webContents.capturePage()).toPNG());fs.writeFileSync(file('titlebar-css-cases.json'),JSON.stringify({variants,projects,records},null,2));return record}
 try{
  await js('(()=>{const fixed=Date.now(),start=performance.now();Date.now=()=>fixed+Math.floor(performance.now()-start);window.previewBoundary=true})()')
  const reuse=fs.existsSync(file('reuse-source.txt'))?fs.readFileSync(file('reuse-source.txt'),'utf8'):null
  if(reuse){
   const prior=JSON.parse(fs.readFileSync(path.join(reuse,'titlebar-css-cases.json'),'utf8'));assert.deepEqual(prior.variants,variants);Object.assign(projects,prior.projects)
   for(const record of prior.records){records.push({...record,reusedFrom:reuse});for(const ext of ['json','png'])fs.copyFileSync(path.join(reuse,record.name+'.'+ext),file(record.name+'.'+ext))}
   assert.equal(records.length,motion||surfaces?21:supplement?16:7)
  }else{
  await ui('.appearance-btn');await wait('document.querySelector(".appearance-page")');await ui('[aria-label="主题选项"]');await button('高级工具');await button('项目与发布');await close();await saved(()=>true)
  for(const name of Object.keys(variants)){await ui('[data-creator-part="inner-panel"]');await wait('document.querySelector(".workshop-context-bar")');await button('更多','document.querySelector(".workshop-context-bar")');await input('[aria-label="调整分组"]','高级 CSS');await input('[aria-label="高级 CSS"]',variants[name],'input');projects[name]=await saved(p=>p.css===variants[name]);await close()}
  await ui('.appearance-btn');await wait('!document.querySelector(".appearance-creation-actions")');await ui('.back-btn');await wait('!document.querySelector(".appearance-page")')
  }
  win.setContentSize(1180,727);await sleep(450)
  if(await js('document.querySelector(".side-menu")?.classList.contains("open")'))await click('.menu-btn')
  if(surfaces){
   await style('baseline')
   await js('window.shellWire("settings.update",{surfaceMaterial:"liquidGlass",appBackground:{global:{kind:"color",light:"#dce7ef",dark:"#18232f",customized:true,image:""},pages:Object.fromEntries(["local","settings","streaming","player"].map(page=>[page,{inherit:true}]))}}).then(window.compactFixture.settings)');await wait('document.querySelector(".title-bar-liquid")');await sleep(450)
   const sample=async(name,selector)=>{
    if(name.endsWith('-mid'))await js('new Promise((resolve,reject)=>{let frames=0;const step=()=>{const e=document.querySelector('+JSON.stringify(selector||'.title-bar')+');const animations=e?.getAnimations({subtree:true})??[];if(animations.some(a=>a.currentTime>5&&a.currentTime<Math.min(Number(a.effect.getTiming().duration)-5,120)))return resolve(true);if(++frames>30)return reject(Error("No live transition middle for '+name+'"));requestAnimationFrame(step)};requestAnimationFrame(step)})')
    const computed=await js('('+describe.toString()+')()');const time=await js('performance.now()');const animations=await js('(()=>{const e=document.querySelector('+JSON.stringify(selector||'.title-bar')+');return e?[...e.getAnimations({subtree:true})].map(a=>({property:a.transitionProperty,currentTime:a.currentTime,playState:a.playState})):[]})()');
    const record={name,projectKey:'baseline',computed,motion:{time,animations}};records.push(record)
    fs.writeFileSync(file(name+'.json'),JSON.stringify(record,null,2));fs.writeFileSync(file(name+'.png'),(await win.webContents.capturePage()).toPNG());fs.writeFileSync(file('titlebar-css-cases.json'),JSON.stringify({variants,projects,records},null,2))
   }
   await capture('liquid-rest','baseline')
   let p=await point('.menu-btn');p={x:p.x-12,y:p.y-8};for(const type of ['mouseMove','mouseDown'])win.webContents.sendInputEvent({type,...p,button:'left',clickCount:1});await sleep(180);await capture('liquid-menu-pressed','baseline',true)
   win.webContents.sendInputEvent({type:'mouseMove',x:150,y:65});win.webContents.sendInputEvent({type:'mouseUp',x:150,y:65,button:'left',clickCount:1});await sleep(200)
   p=await point('.control-btn.minimize');for(const type of ['mouseMove','mouseDown'])win.webContents.sendInputEvent({type,...p,button:'left',clickCount:1});await sleep(35);await sample('liquid-window-mid','.control-btn.minimize');await sleep(150);await sample('liquid-window-end','.control-btn.minimize')
   win.webContents.sendInputEvent({type:'mouseMove',x:150,y:65});win.webContents.sendInputEvent({type:'mouseUp',x:150,y:65,button:'left',clickCount:1});await sleep(35);await sample('liquid-window-release-mid','.control-btn.minimize');await sleep(260);await sample('liquid-window-release-end','.control-btn.minimize')
   await js('window.shellWire("settings.update",{surfaceMaterial:"standard"}).then(window.compactFixture.settings)');await sleep(450)
   const projection=snap();projection.audioRecovery={kind:'engine',phase:'failed',engineAvailable:false,windowsServicesAvailable:true,error:'caption fixture recovery error'}
   await js('window.compactFixture.publish('+JSON.stringify(projection)+')');await sleep(65);await sample('notice-dot-enter-mid','.notification-dot');await sleep(260);await sample('notice-dot-enter-end','.notification-dot')
   assert.equal(await js('!!document.querySelector(".notification-dot")'),true)
   p=await point('.notification-btn');for(const type of ['mouseMove','mouseDown','mouseUp'])win.webContents.sendInputEvent({type,...p,button:'left',clickCount:1});await sleep(55);await sample('notice-dot-leave-mid','.notification-dot');await sleep(260);await sample('notice-dot-leave-end','.notification-dot')
   assert.equal(await js('!!document.querySelector(".notification-dot")'),false)
   fs.writeFileSync(file('receipt.json'),JSON.stringify({completed:true,hidden:true,originalRenderer:true,surfaces:true,reusedSource:reuse,noticeThroughAudioRecoveryState:true,windowControlReleaseOutside:true,records},null,2));return
  }
  if(motion){
   await style('authored');await move(null)
   await js('(()=>{const b=document.querySelector(".menu-btn");window.captionMotionAt={};for(const event of ["pointerover","pointerout","pointerdown","pointerup"])b.addEventListener(event,()=>{window.captionMotionAt[event]=performance.now()})})()')
   const sample=async name=>{
    const value=await js('(()=>{const b=document.querySelector(".menu-btn"),before=getComputedStyle(b,"::before"),host=getComputedStyle(b);return {time:performance.now(),events:window.captionMotionAt,background:before.backgroundColor,opacity:host.opacity,color:host.color,animations:b.getAnimations({subtree:true}).map(a=>({property:a.transitionProperty,currentTime:a.currentTime,startTime:a.startTime,playState:a.playState}))}})()')
    const computed=await js('('+describe.toString()+')()');const record={name,projectKey:'authored',computed,motion:value};records.push(record)
    fs.writeFileSync(file(name+'.json'),JSON.stringify(record,null,2));fs.writeFileSync(file(name+'.png'),(await win.webContents.capturePage()).toPNG());fs.writeFileSync(file('titlebar-css-cases.json'),JSON.stringify({variants,projects,records},null,2))
   }
   await sample('motion-rest')
   const p=await point('.menu-btn');win.webContents.sendInputEvent({type:'mouseMove',...p});await sleep(65);await sample('motion-hover-mid');await sleep(170);await sample('motion-hover-end')
   win.webContents.sendInputEvent({type:'mouseDown',...p,button:'left',clickCount:1});await sleep(40);await sample('motion-pressed-mid');await sleep(180);await sample('motion-pressed-end')
   win.webContents.sendInputEvent({type:'mouseMove',x:15,y:60});win.webContents.sendInputEvent({type:'mouseUp',x:15,y:60,button:'left',clickCount:1});await sleep(50);await sample('motion-release-mid');await sleep(190);await sample('motion-release-end')
   await js('document.documentElement.dataset.teMotion="off"');win.webContents.sendInputEvent({type:'mouseMove',...p});await sleep(10);await sample('motion-off-hover')
   assert(!win.isVisible()&&!win.isFocused());fs.writeFileSync(file('receipt.json'),JSON.stringify({completed:true,hidden:true,originalRenderer:true,motion:true,reusedSource:reuse,records},null,2));return
  }
  if(supplement){
   await style('authored');await click('.appearance-btn');await wait('document.querySelector(".appearance-page")');await capture('dock-wide','authored')
   await click('[data-dock-action="preview-3d"]');await capture('dock-active','authored')
   assert.equal(await js('document.querySelector("[data-dock-action=preview-3d]").getAttribute("aria-pressed")'),'true')
   win.setContentSize(1020,727);await sleep(450);await capture('dock-1020','authored')
   win.setContentSize(640,727);await sleep(450);await capture('dock-640','authored')
   win.setContentSize(1180,727);await sleep(450);await click('.back-btn');await wait('!document.querySelector(".appearance-page")')
   await click('.player-cover-slot');await wait('document.querySelector(".playing-music")');await sleep(700);await capture('immersive','authored')
   fs.writeFileSync(file('receipt.json'),JSON.stringify({completed:true,hidden:true,originalRenderer:true,supplement:true,reusedSource:reuse,realDockToggle:true,realImmersiveOpen:true,records},null,2))
   return
  }
  if(!reuse){await style('baseline');await capture('baseline','baseline')
  await style('normal');await capture('normal-loses','normal')
  await style('authored');await capture('authored','authored')
  await move('.menu-btn');await capture('menu-hover','authored',true)
  const p=await point('.menu-btn');win.webContents.sendInputEvent({type:'mouseDown',...p,button:'left',clickCount:1});await sleep(150);await capture('menu-pressed','authored',true);win.webContents.sendInputEvent({type:'mouseUp',...p,button:'left',clickCount:1});await sleep(300);await capture('menu-open','authored')
  await click('.menu-btn');await move(null);await js('document.querySelector(".login-btn").focus()');for(const type of ['keyDown','keyUp'])win.webContents.sendInputEvent({type,keyCode:'Tab',modifiers:['shift']});await capture('menu-focus','authored',true)
  }
  if(reuse){await style('authored');await js('document.querySelector(".menu-btn").focus()')}
  await key('Return');sourceKeyboardActivation=await js('document.querySelector(".side-menu")?.classList.contains("open")');if(sourceKeyboardActivation)await click('.menu-btn')
  await click('.settings-btn:not(.dsp-btn):not(.zones-btn):not(.appearance-btn):not(.plugin-titlebar-btn)');await capture('settings-active','authored');await click('.back-btn');await capture('settings-back','authored')
  await click('.notification-btn');await capture('notifications-open','authored');await click('.notification-btn')
  await move('.control-btn.close');await capture('close-hover','authored',true)
  await js('document.activeElement?.blur()');await js('window.shellWire("switchTone","dark").then(window.compactFixture.settings)');await sleep(450);await capture('authored-dark','authored');await js('window.shellWire("switchTone","pureWhite").then(window.compactFixture.settings)');await sleep(450)
  await style('variables');await capture('local-variables','variables')
  await style('replaced');await capture('same-window-replaced','replaced')
  await style('authored');win.setContentSize(640,727);await sleep(450);await capture('authored-640','authored')
  win.setContentSize(1180,727);await sleep(450);await style('baseline');await capture('restored','baseline')
  await js('document.getElementById("titlebar-css-original").remove()')
  fs.writeFileSync(file('receipt.json'),JSON.stringify({completed:true,hidden:true,originalRenderer:true,editorSaveReadback:true,sourceKeyboardActivation,keyboardObservation:'Hidden offscreen Chromium changes activeElement but does not render :focus or activate its default Enter click; native actual keyboard requires separate verification.',realBack:true,records},null,2))
 }catch(error){fs.writeFileSync(file('failure.json'),JSON.stringify({error:String(error),states:records.map(r=>r.name),text:await js('document.body.innerText')},null,2));throw error}
}
