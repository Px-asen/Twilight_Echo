'use strict'
const fs=require('node:fs'),assert=require('node:assert/strict')
exports.run=async({win,js,wait,sleep,file})=>{
 const click=async sel=>{await js(`(()=>{const e=document.querySelector(${JSON.stringify(sel)});if(!e)throw Error('missing '+${JSON.stringify(sel)});e.click()})()`);await sleep(250)}
 const button=async text=>{await js(`(()=>{const e=[...document.querySelectorAll('button,summary')].find(e=>e.getClientRects().length&&e.textContent.trim()===${JSON.stringify(text)});if(!e)throw Error('missing '+${JSON.stringify(text)});e.click()})()`);await sleep(300)}
 const open=async tool=>{await click('[aria-label="主题选项"]');await button('高级工具');await button(tool);await wait('document.querySelector(".workshop-workspace:popover-open")')}
 const edit=async(label,value,group)=>{
  await js(`(()=>{const panel=document.querySelector('.workshop-workspace:popover-open');const region=${JSON.stringify(group||'')}?[...panel.querySelectorAll('fieldset')].find(f=>f.querySelector('legend')?.textContent===${JSON.stringify(group||'')}):panel;const e=[...region.querySelectorAll('label')].find(l=>l.textContent.trim().startsWith(${JSON.stringify(label)}))?.querySelector('input,select');if(!e)throw Error('missing '+${JSON.stringify(label)});e.value=${JSON.stringify(String(value))};e.dispatchEvent(new Event(e.tagName==='SELECT'?'change':'input',{bubbles:true}));})()`);await sleep(95)
 }
 const d=win.webContents.debugger;d.attach('1.3');const input=(type,opts)=>d.sendCommand('Input.dispatchMouseEvent',{type,...opts});
 const rect=()=>js("(()=>{let r=document.querySelector('.workshop-layer-selection')?.getBoundingClientRect();return r&&[r.x,r.y,r.width,r.height]})()");
 const disk=()=>{const profile=fs.readdirSync(file('.')).find(n=>n.startsWith('profile-')),folder=file(profile+'/appearance-workshop');const p=fs.readdirSync(folder).filter(n=>n.endsWith('.json')&&!n.endsWith('.applied.json')).map(n=>JSON.parse(fs.readFileSync(folder+'/'+n))).find(p=>p.layers?.pureWhite?.['local.home']?.length);return {id:p.id,revision:p.revision,layer:p.layers.pureWhite['local.home'][0]}}
 const records={};const shot=async n=>{await sleep(720);assert(!win.isVisible()&&!win.isFocused());records[n]={rect:await rect(),stored:disk()};fs.writeFileSync(file(n+'.png'),(await win.webContents.capturePage()).toPNG());fs.writeFileSync(file(n+'.json'),JSON.stringify(records[n],null,2))}
 const close=async()=>{if(await js('!!document.querySelector(".workshop-workspace:popover-open")'))await click('[data-workshop-context-close]')}
 const drag=async(resize,dx,dy,cancel=false)=>{const r=await rect();assert(r);const x=Math.round(r[0]+r[2]*(resize?1:0.36)),y=Math.round(r[1]+r[3]*(resize?1:0.22));await input('mouseMoved',{x,y});await input('mousePressed',{x,y,button:'left',buttons:1,clickCount:1});for(let i=1;i<=3;i++){await input('mouseMoved',{x:Math.round(x+dx*i/3),y:Math.round(y+dy*i/3),buttons:1});await sleep(36)} if(cancel){await d.sendCommand('Input.dispatchKeyEvent',{type:'keyDown',key:'Escape',code:'Escape',windowsVirtualKeyCode:27});await d.sendCommand('Input.dispatchKeyEvent',{type:'keyUp',key:'Escape',code:'Escape',windowsVirtualKeyCode:27})} await input('mouseReleased',{x:Math.round(x+dx),y:Math.round(y+dy),button:'left',buttons:0,clickCount:1});await sleep(350);await close();return {x,y,dx,dy}}
 const assertNear=(a,b,t=0.6)=>assert(Math.abs(a-b)<=t, a+' != '+b);
 try{
    await js('window.previewBoundary=true');await click('.appearance-btn');await wait('document.querySelector(".appearance-page")')
    await open('图层与蒙版');await edit('页面区域','local.home');await button('＋ 渐变')
    for(const [key,value] of [['宽度',65],['高度',40],['横向位置',35],['纵向位置',31],['渐变起点','#ed177d'],['渐变终点','#2224cc'],['渐变角度',90],['蒙版颜色','#16e0a4'],['蒙版强度',0.2]])await edit(key,value)
    await edit('左',5,'非破坏性裁剪');await edit('右',14,'四边淡化');await sleep(750);await close();await shot('01-selected');const initial=disk().layer;
 const r=await rect();const dx=Math.round(r[2]/.65*.08),dy=Math.round(r[3]/.40*.06);
 records.normal=await drag(false,dx,dy);await shot('02-moved');assertNear(disk().layer.x,initial.x+8);assertNear(disk().layer.y,initial.y+6);
 await button('撤销主题');await shot('03-undo');assertNear(disk().layer.x,initial.x);await button('重做主题');await shot('04-redo');assertNear(disk().layer.x,initial.x+8);
 const r2=await rect();await input('mouseWheel',{x:Math.round(r2[0]+r2[2]/2),y:Math.round(r2[1]+r2[3]/2),deltaY:-100,deltaX:0});await sleep(400);await shot('05-zoomed');
 const rz=await rect();assert(rz[2]>r2[2]*1.11);records.resize=await drag(true,Math.round(rz[2]*.12),0);await shot('06-resized');assertNear(disk().layer.scale,1.12,0.025);
 const before=disk().layer;await drag(false,-38,-20,true);await shot('07-cancelled');assertNear(disk().layer.x,before.x);assertNear(disk().layer.y,before.y);
 await button('更多');await button('预览选项');await js(`(()=>{let e=document.querySelector('.workshop-workspace:popover-open [aria-label="页面"]');e.value='settings';e.dispatchEvent(new Event('change',{bubbles:true}))})()`);await sleep(500);await button('画布编辑');await close();
 const control=()=>js(`(()=>{const f=document.querySelector('.appearance-window-preview iframe'),d=f?.contentDocument,e=d?.querySelector('.settings-section input[type=checkbox]');if(!e)return null;const r=e.getBoundingClientRect(),F=f.getBoundingClientRect(),z=F.width/f.offsetWidth;return {x:F.x+(r.x+r.width/2)*z,y:F.y+(r.y+r.height/2)*z,checked:e.checked,overlay:!!document.querySelector('.workshop-canvas-overlay')}})()`);
 const probe=await control();assert(probe?.checked&&!probe.overlay);const at={x:Math.round(probe.x),y:Math.round(probe.y)};await input('mouseMoved',at);await input('mousePressed',{...at,button:'left',buttons:1,clickCount:1});await input('mouseReleased',{...at,button:'left',buttons:0,clickCount:1});await sleep(300);const tested=await control();assert.equal(tested.checked,false);await shot('08-experience');records.experience={before:probe,after:tested};
 fs.writeFileSync(file('receipt.json'),JSON.stringify(records,null,2));d.detach()
 }catch(e){fs.writeFileSync(file('failure.json'),JSON.stringify({text:await js('document.body.innerText'),records},null,2));fs.writeFileSync(file('failure.png'),(await win.webContents.capturePage()).toPNG());throw e}
}
