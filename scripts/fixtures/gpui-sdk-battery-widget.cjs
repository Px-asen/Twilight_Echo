'use strict'
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict')
const id='com.example.sidebar-battery'
exports.experiences=[{id:'battery',name:'设备电量',launch:'sidebar',sidebar:{height:128},pluginId:id,version:'1.0.0',bridgeVersion:2,entry:'ui/index.html',url:'plugin-ui://'+id+'/1.0.0/ui/index.html',permissions:['ui:inject']}]
exports.register=protocol=>protocol.registerSchemesAsPrivileged([{scheme:'plugin-ui',privileges:{standard:true,secure:true,supportFetchAPI:true,corsEnabled:true}}])
exports.install=(protocol,root)=>protocol.handle('plugin-ui',request=>{const u=new URL(request.url),name=u.pathname.split('/').at(-1);if(u.host!==id||!['widget.css','widget.js','index.html'].includes(name))return new Response('',{status:404});return new Response(fs.readFileSync(path.join(root,name)),{headers:{'content-type':name.endsWith('js')?'text/javascript':name.endsWith('css')?'text/css':'text/html;charset=utf-8'}})})
exports.exercise=async({win,js,wait,sleep,file})=>{
 win.setContentSize(1040,720)
 const physical=async (selector)=>{const xy=await js('(()=>{const e=document.querySelector('+JSON.stringify(selector)+');e.scrollIntoView({block:"nearest"});const b=e.getBoundingClientRect();return[Math.round(b.x+b.width/2),Math.round(b.y+b.height/2)]})()');for(const type of ['mouseMove','mouseDown','mouseUp'])win.webContents.sendInputEvent({type,x:xy[0],y:xy[1],...(type==='mouseMove'?{}:{button:'left',clickCount:1})});await sleep(120)}
 const show=async()=>{if(!await js('document.querySelector(".side-menu")?.classList.contains("open")'))await physical('.title-bar .menu-btn');await wait('Math.abs(new DOMMatrixReadOnly(getComputedStyle(document.querySelector(".side-menu")).transform).m41)<.1')}
 const frame=()=>{let q=[...win.webContents.mainFrame.frames];while(q.length){const n=q.shift();if(n.url.startsWith('plugin-ui://'+id))return n;q.push(...n.frames)}}
 const child=async code=>{for(let i=0;i<70;i++){const f=frame();if(f){try{return await f.executeJavaScript(code)}catch{}}await sleep(40)}throw Error('widget frame missing')}
 const records=[]
 const snap=async(label,mode='inline')=>{
  const selector=mode==='flyout'?'.experience-flyout-panel':'.sidebar-widget'
  await js('document.querySelector('+JSON.stringify(selector)+').scrollIntoView({block:"nearest"})');await sleep(160);await win.webContents.capturePage();await sleep(80)
  const box=await js('(()=>{const a=document.querySelector('+JSON.stringify(selector)+'),r=a.getBoundingClientRect();return[r.x,r.y,r.width,r.height]})()')
  let state=null;if(mode!=='collapsed'&&mode!=='rail'){
    state=await child('(()=>({levels:[...document.querySelectorAll(".value")].map(e=>e.innerText),devices:[...document.querySelectorAll(".name")].map(e=>e.innerText),color:getComputedStyle(document.documentElement).colorScheme,font:getComputedStyle(document.documentElement).fontSize,accent:getComputedStyle(document.documentElement).getPropertyValue("--accent"),text:getComputedStyle(document.documentElement).getPropertyValue("--text"),muted:getComputedStyle(document.documentElement).getPropertyValue("--muted"),border:getComputedStyle(document.documentElement).getPropertyValue("--border"),fontFamily:getComputedStyle(document.documentElement).fontFamily}))()')
  }
  fs.writeFileSync(file(label+'.png'),(await win.webContents.capturePage()).toPNG());records.push({label,box,state})
 }
 await show();await wait('document.querySelector(".sidebar-widget .embedded-experience[aria-busy=false]")')
 if(process.env.TWILIGHT_GPUI_SDK_WIDGET_LIFECYCLE){
  const enter=async()=>{await js('document.documentElement.dataset.teNavigationStyle="rail"');await wait('document.querySelector(".sidebar-widgets.is-rail")');await physical('.sidebar-widget-toggle');await wait('document.querySelector(".experience-flyout-panel .embedded-experience[aria-busy=false]")')}
  await js('window.shellSwitch("builtin:twilight-echo-default","pureWhite")');await wait('document.documentElement.dataset.theme!=="dark"')
  await enter();await js('document.documentElement.dataset.teNavigationStyle="expanded"')
  await wait('!document.querySelector(".experience-flyout-panel") && document.querySelector(".sidebar-widget .embedded-experience[aria-busy=false]")')
  await snap('08-return-expanded');assert.deepEqual(records[0].state.levels,['100%','44%','86%'])
  await enter();await js('document.querySelector(".title-bar .menu-btn").click()')
  await wait('!document.querySelector(".side-menu.open") && !document.querySelector(".sidebar-widgets") && !document.querySelector(".experience-flyout-panel")')
  fs.writeFileSync(file('widget-lifecycle.json'),JSON.stringify({returned:records[0],releasedOnMenuClose:true},null,2));return
 }
 await snap('00-embedded');assert.deepEqual(records.at(-1).state.levels,['100%','44%','86%'])
 await child('document.querySelector("#refresh").click()');await snap('01-refresh');assert.equal(records.at(-1).state.levels[1],'43%')
 await js('window.shellSwitch("builtin:twilight-echo-default","pureWhite")');await wait('document.documentElement.dataset.theme!=="dark"');
 for(let i=0;i<80;i++){if(await child('document.documentElement.style.colorScheme')==='light')break;await sleep(40)}
 await snap('02-appearance');assert.equal(records.at(-1).state.color,'light')

 await physical('.sidebar-widget-toggle');await wait('!document.querySelector(".sidebar-widget-body")');await snap('03-collapsed','collapsed')
 await physical('.sidebar-widget-toggle');await wait('document.querySelector(".sidebar-widget .embedded-experience[aria-busy=false]")');await snap('04-reopened');assert.equal(records.at(-1).state.levels[1],'44%')
 await js('document.documentElement.dataset.teNavigationStyle="rail"');await wait('document.querySelector(".sidebar-widgets.is-rail")');await snap('05-rail','rail');await physical('.sidebar-widget-toggle');await wait('document.querySelector(".experience-flyout-panel .embedded-experience[aria-busy=false]")');await snap('06-flyout','flyout');await child('document.querySelector("#refresh").click()');await snap('07-flyout-refresh','flyout');assert.equal(records.at(-1).state.levels[1],'43%')
 fs.writeFileSync(file('widget.json'),JSON.stringify(records,null,2))
}
