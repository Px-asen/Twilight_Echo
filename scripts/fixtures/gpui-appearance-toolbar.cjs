'use strict'
const fs=require('node:fs'),assert=require('node:assert/strict')
const IMAGE='data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAYAAAD0In+KAAAAEUlEQVR4AWP4z8Dwn4Hh/38AD/kD/dtv74kAAAAASUVORK5CYII='
const asset=id=>({id,name:id==='toolbar-imported'?'导入的双色图片':'双色图片',type:'image',dataUrl:IMAGE,license:'CC0',source:'generated two-pixel fixture'})
let importedCount=0
exports.importAsset=type=>{assert.equal(type,'image');return importedCount++===0?asset('toolbar-imported'):require('./gpui-workshop-blur-checker.json')}
exports.prepareProject=project=>{
  project.name='工具栏绑定验收'
  project.editor={schemaVersion:1,controls:[
    {id:'paper',label:'背景颜色',group:'背景',type:'color',variable:'--toolbar-paper',defaults:{pureWhite:'rgba(237,245,245,0.6)',dark:'rgba(20,40,46,0.7)'}},
    {id:'image',label:'背景图片',group:'背景',type:'image',variable:'--toolbar-image',defaults:{pureWhite:'none',dark:'none'}},
    {id:'card-material',label:'卡片材质',group:'卡片',type:'select',variable:'--toolbar-material',defaults:{pureWhite:'none',dark:'none'},options:['none','blur(12px)']},
    {id:'card',label:'卡片底色',group:'卡片',type:'color',variable:'--toolbar-card',defaults:{pureWhite:'#f8fcfa',dark:'#193137'}}
  ]}
  project.base.css+='\nhtml{--toolbar-paper:rgba(237,245,245,0.6);--toolbar-image:none;--toolbar-material:none;--toolbar-card:#f8fcfa}\n.main-content{background-color:var(--toolbar-paper)!important;background-image:var(--toolbar-image)!important;background-size:cover!important}.feature-card{background-color:var(--toolbar-card)!important;backdrop-filter:var(--toolbar-material)!important}'
  project.assets=[asset('toolbar-seeded')]
  return project
}

exports.run=async({win,js,wait,sleep,file,settings})=>{
 const declared=process.argv.includes('--toolbar-declared'),layout=process.argv.includes('--toolbar-layout'),metrics=process.argv.includes('--toolbar-metrics'),states=[],checks={};
 const beforeSettings=JSON.stringify(settings)
 const visible=`e=>e.getClientRects().length&&getComputedStyle(e).visibility!=='hidden'`
 const click=async sel=>{await js(`(()=>{const e=document.querySelector(${JSON.stringify(sel)});if(!e)throw Error('missing '+${JSON.stringify(sel)});if(e.disabled)throw Error('disabled '+${JSON.stringify(sel)});e.click()})()`);await sleep(220)}
 const button=async(label,scope='document')=>{await js(`(()=>{const root=${scope},e=[...root.querySelectorAll('button,summary')].find(e=>(${visible})(e)&&e.textContent.trim()===${JSON.stringify(label)});if(!e||e.disabled)throw Error('missing enabled '+${JSON.stringify(label)});e.click()})()`);await sleep(280)}
 const input=async(sel,value,event='change')=>{await js(`(()=>{const e=document.querySelector(${JSON.stringify(sel)});if(!e||e.disabled)throw Error('missing enabled field '+${JSON.stringify(sel)});e.value=${JSON.stringify(value)};e.dispatchEvent(new Event(${JSON.stringify(event)},{bubbles:true}))})()`);await sleep(400)}
 const close=async()=>{if(await js('!!document.querySelector(".workshop-workspace:popover-open")'))await click('[data-workshop-context-close]')}
 const toolbarMore=()=>button('更多','document.querySelector(".workshop-context-bar")')
 const part=async name=>{await click(`[data-creator-part="${name}"]`);await wait('document.querySelector(".workshop-context-bar")');await sleep(300)}
 const stored=()=>{
   const profile=fs.readdirSync(file('.')).find(n=>n.startsWith('profile-'));if(!profile)return null;
   const folder=file(profile+'/appearance-workshop');if(!fs.existsSync(folder))return null;
   return fs.readdirSync(folder).filter(n=>/^[a-f0-9-]{36}\.json$/.test(n)).map(n=>JSON.parse(fs.readFileSync(folder+'/'+n))).sort((a,b)=>b.revision-a.revision)[0]||null
 }
 const saved=async predicate=>{for(let i=0;i<80;i++){const p=stored();if(p&&predicate(p))return p;await sleep(100)}throw Error('saved project predicate failed')}
 const read=()=>js(`(()=>{
 const rect=e=>{const r=e.getBoundingClientRect();return[r.x,r.y,r.width,r.height]},show=${visible};
 const describe=e=>{const c=getComputedStyle(e);return{tag:e.tagName,text:e.tagName==='INPUT'?'':e.textContent.trim(),aria:e.getAttribute('aria-label'),value:e.value,disabled:!!e.disabled,pressed:e.getAttribute('aria-pressed'),expanded:e.getAttribute('aria-expanded'),rect:rect(e),font:c.font,fontSize:c.fontSize,lineHeight:c.lineHeight,padding:c.padding,gap:c.gap,color:c.color,background:c.backgroundColor,border:c.border,borderRadius:c.borderRadius,options:e.options?[...e.options].map(o=>({value:o.value,text:o.text,disabled:o.disabled})):undefined}};
 const bar=document.querySelector('.workshop-context-bar'),dock=document.querySelector('.appearance-creation-actions'),popup=document.querySelector('.workshop-workspace:popover-open');
 const frame=document.querySelector('.appearance-window-preview iframe'),doc=frame?.contentDocument;
 const specimen=Object.fromEntries(['.main-content','.feature-card','.player-bar','.side-menu','.home','.dashboard-wrapper','.hero-inner','.hero-title','.hero-art','.hero-art-frame','.hero-primary','.masthead-kicker'].map(sel=>{const e=doc?.querySelector(sel);if(!e)return[sel,null];const c=frame.contentWindow.getComputedStyle(e);return[sel,{rect:rect(e),background:c.backgroundColor,image:c.backgroundImage,filter:c.backdropFilter,backgroundSize:c.backgroundSize,backgroundPosition:c.backgroundPosition,backgroundRepeat:c.backgroundRepeat,transform:c.transform,mixBlendMode:c.mixBlendMode,fontFamily:c.fontFamily,fontSize:c.fontSize,fontWeight:c.fontWeight,lineHeight:c.lineHeight,letterSpacing:c.letterSpacing,padding:c.padding,gap:c.gap,containerType:c.containerType}]}));
 return{viewport:[innerWidth,innerHeight],selectedPart:document.querySelector('[data-creator-part][aria-pressed=true]')?.dataset.creatorPart,bar:bar&&describe(bar),controls:bar?[...bar.querySelectorAll('input,select,button,span.workshop-context-unavailable')].filter(show).map(describe):[],dock:dock&&describe(dock),dockButtons:dock?[...dock.querySelectorAll('button')].map(describe):[],status:dock?.querySelector('[role=status]')?.textContent,more:popup&&{...describe(popup),text:popup.innerText},focused:document.activeElement&&describe(document.activeElement),specimen,trial:!!document.getElementById('workshop-trial'),diagnostics:window.shellDiagnostics()}
 })()`)
 const shot=async name=>{await sleep(420);assert(!win.isVisible()&&!win.isFocused());const state={name,...await read(),stored:stored()};states.push(state);fs.writeFileSync(file(name+'.json'),JSON.stringify(state,null,2));fs.writeFileSync(file(name+'.png'),(await win.webContents.capturePage()).toPNG());return state}
 const dock=async label=>button(label,'document.querySelector(".appearance-creation-actions")')
 try{
   await js('window.previewBoundary=true');await click('.appearance-btn');await wait('document.querySelector(".appearance-page")');
   const beforeWrites=await js('window.shellDiagnostics().calls["settings.update"]||0')
   await click('[aria-label="主题选项"]');await button('高级工具');await button('项目与发布');await wait('document.querySelector(".workshop-workspace:popover-open")');await close();
   await saved(()=>true)
   if(metrics){
     await part('navigation');await shot('metrics-navigation');await part('card');await shot('metrics-card');
     await part('inner-panel');await input('[aria-label="当前颜色对象"]','control:paper');await input('[data-workshop-direct-image]','toolbar-seeded');await saved(p=>p.values.pureWhite.image?.includes(IMAGE));await shot('metrics-image');
     checks.geometrySample=true;
   }else if(layout){
     await shot('initial-overview');await part('inner-panel');
     for(const width of [1000,900]){
       win.setContentSize(width,727);await sleep(650);await shot('width-'+width);await toolbarMore();const s=await shot('more-width-'+width);assert(s.more.rect[0]>=0&&s.more.rect[0]+s.more.rect[2]<=width+1);await close();
     }
     checks.responsivePopupBounds=true;
   }else if(!declared){
     for(const name of ['overview','inner-panel','outer-panel','controls','navigation','material','player-bar','player-page','card','global-font','appearance-theme']){
       await part(name);await shot('part-'+name)
     }
     await part('navigation');await input('[aria-label="当前颜色对象"]','token:navigation.surface');
     const initial=await read();assert.equal(initial.controls.find(c=>c.aria==='当前颜色对象').value,'token:navigation.surface');
     await shot('color-target');await input('[data-workshop-direct-color]','#234567','input');
     const p=await saved(p=>p.tokens.pureWhite['navigation.surface']?.replaceAll(' ','')==='rgba(35,69,103,0.94)');
     assert.equal(p.tokens.pureWhite['surface.card'],undefined);await shot('color-changed');checks.opacityPreserved=true;
     await click('.appearance-creation-actions [aria-label="撤销主题"]');await saved(p=>p.tokens.pureWhite['navigation.surface']===undefined);await shot('dock-undo');
     await click('.appearance-creation-actions [aria-label="重做主题"]');await saved(p=>p.tokens.pureWhite['navigation.surface']?.includes('35'));await shot('dock-redo');
     await dock('恢复本分类');await saved(p=>p.tokens.pureWhite['navigation.surface']===undefined);await shot('dock-reset');checks.undoRedoReset=true;
     await toolbarMore();let s=await shot('more-open');assert(s.more);assert(s.more.rect[0]>=0&&s.more.rect[1]>=0&&s.more.rect[0]+s.more.rect[2]<=1265&&s.more.rect[1]+s.more.rect[3]<=728);
     await js(`document.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true}))`);await sleep(200);s=await shot('more-escape');assert(!s.more);assert.equal(s.focused.text,'更多');checks.escapeRestoresFocus=true;
     await toolbarMore();await close();await shot('more-close-button');
     await dock('保存项目');await shot('dock-save');checks.saveReadback=true;
   }else{
     await part('inner-panel');await input('[aria-label="当前颜色对象"]','control:paper');let s=await shot('declared-background');assert.equal(s.controls.find(c=>c.aria==='当前颜色对象').value,'control:paper');
     await input('[data-workshop-direct-color]','#345678','input');await saved(p=>p.values.pureWhite.paper?.replaceAll(' ','')==='rgba(52,86,120,0.6)');s=await shot('declared-color');assert.equal(s.specimen['.main-content'].background,'rgba(52, 86, 120, 0.6)');checks.sourceControlAndOpacity=true;
     await input('[data-workshop-direct-image]','toolbar-seeded');await saved(p=>p.values.pureWhite.image?.includes(IMAGE));s=await shot('image-selected');assert(s.specimen['.main-content'].image.includes('data:image/png'));checks.imagePainted=true;
     await input('[data-workshop-direct-image]','none');await saved(p=>p.values.pureWhite.image==='none');s=await shot('image-cleared');assert.equal(s.specimen['.main-content'].image,'none');checks.imageCleared=true;
     await click('[data-workshop-direct-import]');await saved(p=>p.assets?.some(a=>a.id==='toolbar-imported')&&p.values.pureWhite.image?.includes(IMAGE));await shot('image-imported-and-bound');checks.importBinding=true;
     await part('card');s=await shot('declared-material');assert(s.controls.some(c=>c.aria==='卡片材质'));
     await input('[data-workshop-direct-material]','blur(12px)');await saved(p=>p.values.pureWhite['card-material']==='blur(12px)');s=await shot('material-blur');assert.equal(s.specimen['.feature-card'].filter,'blur(12px)');checks.materialPainted=true;
     await input('[data-workshop-direct-material]','none');await saved(p=>p.values.pureWhite['card-material']==='none');await shot('material-none');
     await toolbarMore();await shot('declared-more-open');await close();
     await dock('保存项目');await shot('declared-dock-save');
     await dock('整窗试用');await wait('document.getElementById("workshop-trial")');await shot('dock-trial');
     await button('退出主题试用 · Esc');await wait('!document.getElementById("workshop-trial")');await shot('dock-trial-restored');checks.trialRestored=true;
     await part('inner-panel');await click('[data-workshop-direct-import]');await saved(p=>p.assets?.some(a=>a.id==='toolbar-blur-checker'));
     await toolbarMore();await input('[aria-label="调整分组"]','高级 CSS');await input('[aria-label="高级 CSS"]','.feature-card{background-color:rgba(248,252,250,.45)!important}','input');await saved(p=>p.css.includes('rgba(248,252,250,.45)'));await close();
     await part('card');await input('[data-workshop-direct-material]','none');await shot('visible-material-none');
     await input('[data-workshop-direct-material]','blur(12px)');await saved(p=>p.values.pureWhite['card-material']==='blur(12px)');await shot('visible-material-blur');
     checks.visibleMaterialFixture=true;
   }
   assert.equal(await js('window.shellDiagnostics().calls["settings.update"]||0'),beforeWrites);
   assert.equal(JSON.stringify(settings),beforeSettings);
   fs.writeFileSync(file('receipt.json'),JSON.stringify({hidden:true,declared,layout,states:states.map(({stored,...s})=>({...s,storedRevision:stored?.revision})),checks,settingsWrites:0,settingsUnchanged:true,importDialog:'fixture returns a generated local PNG; binding/render/save are original',apply:'Enabled state recorded; plugin installation remains separate acceptance'},null,2));
 }catch(error){fs.writeFileSync(file('failure.json'),JSON.stringify({error:String(error),states:states.map(s=>s.name),observation:await read()},null,2));fs.writeFileSync(file('failure.png'),(await win.webContents.capturePage()).toPNG());throw error}
}
