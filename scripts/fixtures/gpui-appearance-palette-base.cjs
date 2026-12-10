'use strict'
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm'),assert=require('node:assert/strict')
const PLUGIN='com.twilightecho.theme.base-contract',IMAGE='iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAYAAAD0In+KAAAAEUlEQVR4AWP4z8Dwn4Hh/38AD/kD/dtv74kAAAAASUVORK5CYII='
let availability='enabled',baseSeed,invoke,updateCalls=[]
const clone=value=>JSON.parse(JSON.stringify(value))
exports.prepareProject=p=>{
  p.name='色板与基础更新验收'
  p.base={...p.base,pluginId:PLUGIN,themeId:'base',version:'1.0.0',author:'来源作者',license:'MIT',css:p.base.css+'\n.side-menu{background-color:#e5edf5!important}'}
  p.editor={schemaVersion:1,controls:[{id:'personal-spacing',label:'个人留白',group:'卡片',type:'number',variable:'--personal-spacing',defaults:{pureWhite:'12px',dark:'16px'},min:0,max:50,step:1}]}
  p.values.pureWhite['personal-spacing']='17px'
  p.tokens.pureWhite['navigation.shadow']='1px 2px 3px rgba(1, 2, 3, 0.4)'
  baseSeed=clone(p.base)
  fs.writeFileSync(path.join(__dirname,'input-project.json'),JSON.stringify(p,null,2))
  return p
}
// The original IPC implementation reads a real isolated theme package. Only the
// host's plugin inventory and repository location are injected into its imports.
exports.updateBase=async(id,repository)=>{
  if(!invoke){
    const ws=require('./workshop-service.cjs'),root=path.join(__dirname,'source-plugin-1.1.0')
    fs.mkdirSync(root,{recursive:true})
    const css=baseSeed.css.replace('#e5edf5','#d8ece2')+'\n:root{--base-contract-image:url("base.png")}'
    fs.writeFileSync(path.join(root,'theme.css'),css)
    fs.writeFileSync(path.join(root,'base.png'),Buffer.from(IMAGE,'base64'))
    fs.writeFileSync(path.join(root,'LICENSE'),'Apache License, Version 2.0 — fixture notice')
    const theme={id:'base',name:'来源更新验收',stylesheet:path.join(root,'theme.css'),structured:clone(baseSeed.structured),variables:{'--te-base-contract':'updated'}}
    const manifest={id:PLUGIN,version:'1.1.0',author:'更新作者',license:'Apache-2.0',contributes:{themes:[{id:'base',editor:{schemaVersion:1,controls:[{id:'base-new',label:'来源新增开关',group:'卡片',type:'boolean',variable:'--base-new',defaults:{pureWhite:'off',dark:'on'},checkedValue:'on',uncheckedValue:'off'}]}}]}}
    fs.writeFileSync(path.join(root,'plugin.json'),JSON.stringify(manifest,null,2))
    const plugin={...manifest,paths:{versionRoot:root,manifestPath:path.join(root,'plugin.json')}}
    const handlers=new Map(),module={exports:{}}
    const dependencies={
      electron:{app:{getPath:()=>__dirname},ipcMain:{handle:(name,handler)=>handlers.set(name,handler)}},
      '../app/coreApplication.ts':{getCoreApplication:()=>null},
      '../core/runtime.ts':{runtime:{pluginManager:{list:async()=>availability==='missing'?[]:[plugin],listExtensions:async()=>availability==='disabled'?[]:[{pluginId:PLUGIN,themes:[theme]}]}}},
      '../security/electronSecurity.ts':{assertTrustedIpcSender:event=>assert.equal(event.trusted,true)},
      '../themes/workshopRepository.ts':{WorkshopRepository:class{constructor(){return repository}}},
      '../../shared/themeWorkshop.ts':ws
    }
    vm.runInNewContext(fs.readFileSync(path.join(__dirname,'source-theme-workshop.cjs'),'utf8'),{exports:module.exports,require:id=>id.startsWith('node:')?require(id):dependencies[id]??{},setTimeout,clearTimeout,Buffer})
    module.exports.setupThemeWorkshopIpc()
    invoke=(name,...args)=>handlers.get('themeWorkshop:'+name)({trusted:true},...args)
  }
  const before=clone(repository.require(id))
  try{
    const result=await invoke('updateBase',id)
    assert.match(result.css,/data:image\/png;base64,/)
    assert.equal(result.license,'Apache-2.0')
    assert.equal(result.notices.LICENSE,'Apache License, Version 2.0 — fixture notice')
    assert.equal(JSON.stringify(repository.require(id)),JSON.stringify(before))
    updateCalls.push({availability,before,result})
    return result
  }catch(error){updateCalls.push({availability,before,error:String(error)});throw error}
}
exports.run=async({win,js,wait,sleep,file,settings})=>{
 const ws=require('./workshop-service.cjs'),states=[],daily=JSON.stringify(settings),checks={}
 const click=async sel=>{await js(`(()=>{const e=document.querySelector(${JSON.stringify(sel)});if(!e||e.disabled)throw Error('missing enabled '+${JSON.stringify(sel)});e.click()})()`);await sleep(250)}
 const button=async(label,scope='document')=>{await js(`(()=>{const e=[...(${scope}).querySelectorAll('button,summary')].find(e=>e.getClientRects().length&&e.textContent.trim()===${JSON.stringify(label)});if(!e||e.disabled)throw Error('missing enabled '+${JSON.stringify(label)});e.click()})()`);await sleep(250)}
 const input=async(sel,value,event='input')=>{await js(`(()=>{const e=document.querySelector(${JSON.stringify(sel)});if(!e||e.disabled)throw Error('missing enabled field '+${JSON.stringify(sel)});e.value=${JSON.stringify(value)};e.dispatchEvent(new Event(${JSON.stringify(event)},{bubbles:true}))})()`);await sleep(300)}
 const stored=()=>{const profile=fs.readdirSync(file('.')).find(n=>n.startsWith('profile-'));if(!profile)return null;const dir=file(profile+'/appearance-workshop');if(!fs.existsSync(dir))return null;return fs.readdirSync(dir).filter(n=>/^[a-f0-9-]{36}\.json$/.test(n)).map(n=>JSON.parse(fs.readFileSync(path.join(dir,n)))).sort((a,b)=>b.revision-a.revision)[0]||null}
 const saved=async predicate=>{for(let i=0;i<80;i++){const p=stored();if(p&&predicate(p))return p;await sleep(100)}throw Error('save predicate failed')}
 const close=async()=>{if(await js('!!document.querySelector(".workshop-workspace:popover-open")'))await click('[data-workshop-context-close]')}
 const more=async()=>{await close();await click('[data-creator-part="navigation"]');await button('更多','document.querySelector(".workshop-context-bar")')}
 const group=value=>input('[aria-label="调整分组"]',value,'change')
 const undo=()=>click('.appearance-creation-actions [aria-label="撤销主题"]')
 const redo=()=>click('.appearance-creation-actions [aria-label="重做主题"]')
 const shot=async name=>{
  if(name.startsWith('base-'))await js(`(()=>{const p=document.querySelector('.workshop-workspace:popover-open');if(p)p.scrollTop=p.scrollHeight})()`)
  await sleep(500);assert(!win.isVisible()&&!win.isFocused())
  const ui=await js(`(()=>{const p=document.querySelector('.workshop-workspace:popover-open'),f=document.querySelector('.appearance-window-preview iframe'),d=f?.contentDocument;const rect=e=>{const r=e.getBoundingClientRect();return[r.x,r.y,r.width,r.height]};const visible=e=>e.getClientRects().length;return{panel:p&&rect(p),text:p?.innerText,controls:p?[...p.querySelectorAll('button,input,select,output,summary')].filter(visible).map(e=>({tag:e.tagName,type:e.type,label:e.getAttribute('aria-label'),text:e.textContent.trim(),value:e.value,disabled:!!e.disabled,rect:rect(e),background:getComputedStyle(e).backgroundColor})):[],candidate:!!p?.querySelector('.workshop-candidate'),palette:p?[...p.querySelectorAll('.workshop-palette button')].map(e=>({label:e.getAttribute('aria-label'),color:getComputedStyle(e).backgroundColor,rect:rect(e)})):[],sourceHint:[...p?.querySelectorAll('.workshop-hint')??[]].map(e=>e.textContent.trim()),preview:{tone:d?.documentElement.dataset.theme,sidebar:d?.querySelector('.side-menu')&&f.contentWindow.getComputedStyle(d.querySelector('.side-menu')).backgroundColor},dock:[...document.querySelectorAll('.appearance-creation-actions button')].map(e=>({label:e.getAttribute('aria-label'),text:e.textContent.trim(),disabled:e.disabled}))}})()`)
  const state={name,...ui,stored:stored()};states.push(state);fs.writeFileSync(file(name+'.json'),JSON.stringify(state,null,2));fs.writeFileSync(file(name+'.png'),(await win.webContents.capturePage()).toPNG());return state
 }
 try{
  await js('window.previewBoundary=true');await click('.appearance-btn');await wait('document.querySelector(".appearance-page")');const before=await js('window.shellDiagnostics().calls["settings.update"]||0')
  await click('[aria-label="主题选项"]');await button('高级工具');await button('项目与发布');await wait('document.querySelector(".workshop-workspace:popover-open")');await saved(()=>true)
  const initial=stored();await shot('base-initial')
  await more();await group('配色');let state=await shot('palette-light');assert.equal(state.palette.length,16)
  const expected=ws.createThemeAccentTokenOverrides('#7c3aed','pureWhite','#f4f4f7')
  await click('[aria-label="使用紫罗兰主题色"]');await saved(p=>p.tokens.pureWhite['color.primary.500']==='#7c3aed');state=await shot('palette-light-applied')
  assert.deepEqual(state.stored.tokens.pureWhite,{...initial.tokens.pureWhite,...expected});assert.deepEqual(state.stored.tokens.dark,initial.tokens.dark);assert.deepEqual(state.stored.values,initial.values)
  await undo();await saved(p=>JSON.stringify(p.tokens)===JSON.stringify(initial.tokens));await more();await group('配色');await shot('palette-light-undo');await redo();await saved(p=>p.tokens.pureWhite['color.primary.500']==='#7c3aed');await more();await group('配色')
  await input('[aria-label="搜索参数"]','primary');state=await shot('palette-search-hidden');assert.equal(state.palette.length,0);await input('[aria-label="搜索参数"]','')
  await close();await click('[aria-label="浅色预览"]');await more();await group('配色');state=await shot('palette-dark');assert.equal(state.palette.length,16)
  await click('[aria-label="使用珊瑚主题色"]');await saved(p=>p.tokens.dark['color.primary.500']==='#fb7185');state=await shot('palette-dark-applied');assert.deepEqual(state.stored.tokens.dark,{...initial.tokens.dark,...ws.createThemeAccentTokenOverrides('#fb7185','dark','#17181a')});checks.paletteOneUndoAndToneIsolation=true
  await close();await click('[aria-label="深色预览"]');await more();await group('项目');await input('[data-workshop-field="description"] textarea','检查更新前保存的个人说明');await button('检查基础主题更新');await wait('!!document.querySelector(".workshop-candidate")');state=await shot('base-candidate-cancel');assert.equal(state.stored.base.version,'1.0.0');assert.equal(updateCalls[0].before.description,'检查更新前保存的个人说明');assert.equal(state.preview.sidebar,'rgb(216, 236, 226)')
  const candidateRevision=state.stored.revision;await button('取消候选预览');state=await shot('base-cancelled');assert.equal(state.stored.revision,candidateRevision);assert.equal(state.stored.base.version,'1.0.0');assert.equal(state.preview.sidebar,'rgb(229, 237, 245)')
  await button('检查基础主题更新');await wait('!!document.querySelector(".workshop-candidate")');await shot('base-candidate-adopt');const personal=stored();await button('采用新基础');await saved(p=>p.base.version==='1.1.0');state=await shot('base-adopted');assert(!state.candidate);assert.deepEqual(state.stored.editor,personal.editor);assert.deepEqual(state.stored.tokens,personal.tokens);assert.deepEqual(state.stored.values,personal.values);assert.equal(state.stored.base.license,'Apache-2.0')
  await undo();await saved(p=>p.base.version==='1.0.0');await more();await group('项目');await shot('base-adopt-undo');await redo();await saved(p=>p.base.version==='1.1.0');await more();await group('项目');await shot('base-adopt-redo');checks.basePreviewCancelAdoptUndo=true
  availability='missing';await button('检查基础主题更新');await wait('document.querySelector("[role=alert]")?.textContent.includes("来源主题插件已卸载")');state=await shot('base-source-missing');assert(!state.candidate);assert.equal(state.stored.base.version,'1.1.0')
  availability='disabled';await button('检查基础主题更新');await wait('document.querySelector("[role=alert]")?.textContent.includes("请先启用来源主题插件")');state=await shot('base-source-disabled');assert(!state.candidate);checks.originalBackendFailures=true
  assert.equal(await js('window.shellDiagnostics().calls["settings.update"]||0'),before);assert.equal(JSON.stringify(settings),daily)
  fs.writeFileSync(file('receipt.json'),JSON.stringify({hidden:true,states,checks,updateCalls,settingsWrites:0,settingsUnchanged:true},null,2))
 }catch(error){fs.writeFileSync(file('failure.json'),JSON.stringify({error:String(error),states:states.map(s=>s.name),updateCalls},null,2));fs.writeFileSync(file('failure.png'),(await win.webContents.capturePage()).toPNG());throw error}
}
