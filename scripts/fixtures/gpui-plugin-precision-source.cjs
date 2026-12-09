'use strict'
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict')
exports.exercise=async(w,out)=>{
 w.webContents.debugger.attach("1.3");await w.webContents.debugger.sendCommand("Emulation.setFocusEmulationEnabled",{enabled:true});
 const js=code=>w.webContents.executeJavaScript(code),sleep=t=>new Promise(r=>setTimeout(r,t));const state={}, range='layout.collapsedWidth',color='appearance.backgroundColor'
 const node=k=>'document.getElementById('+JSON.stringify('bridge-'+k.replaceAll('.','-'))+')'
 const num=node(range)+'.closest(".range-pill").querySelector("input[type=number]")', track=node(range)
 const key=async code=>{w.webContents.sendInputEvent({type:'keyDown',keyCode:code});w.webContents.sendInputEvent({type:'keyUp',keyCode:code});await sleep(12)}
 const input=async(el,v,commit)=>{await js('(()=>{const el='+el+';el.blur();el.scrollIntoView({block:"center"});el.focus();el.select()})()');await w.webContents.insertText(v);await sleep(30);await key(commit)}
 const measure=()=>js('(()=>{const c='+node(color)+',r='+track+',n='+num+';const rect=el=>{let b=el.getBoundingClientRect();return[b.x,b.y,b.width,b.height]};return{color:c.value,code:c.nextElementSibling.innerText,number:n.value,range:r.value,unit:n.nextElementSibling?.textContent,colorBounds:rect(c),numberBounds:rect(n),rangeBounds:rect(r),viewport:[innerWidth,innerHeight],disabled:[r.disabled,n.disabled,c.disabled],edits:window.precisionEdits.slice()}})()')
 const shot=async n=>{await sleep(125);state[n]=await measure();fs.writeFileSync(path.join(out,'source-events.json'),JSON.stringify({trace:await js('window.precEvents'),state:state[n]}));fs.writeFileSync(path.join(out,n+'.png'),(await w.webContents.capturePage(undefined,{stayHidden:true})).toPNG())}
 await js('(()=>{window.precEvents=[];for(const e of ["focus","input","keydown","keyup","blur"])document.addEventListener(e,v=>window.precEvents.push([e,v.key,v.target.tagName,v.target.type,v.target.value]),true);return true})()');await js('document.fonts.ready.then(()=>true)');await shot('00-initial')
 // The Chromium color input's committed value goes to the real Vue handler;
 // the native Win32 accept/cancel dialog is exercised separately.
 await js('(()=>{const c='+node(color)+';c.value="#1171b7";c.dispatchEvent(new Event("input",{bubbles:true}))})()');await shot('01-color');assert.equal(state['01-color'].code,'#1171b7')
 await input(num,'42','Escape');assert.equal((await measure()).number,'250')
 await input(num,'263','Enter');await shot('02-typed');assert.equal(state['02-typed'].range,'264')
 await js(track+'.focus()');await key('End');await key('Left');assert.equal((await measure()).range,'358')
 await input(num,'266','Enter');await shot('03-keyboard');assert.equal(state['03-keyboard'].range,'266')
 await js('window.precisionBusy(true)');await sleep(20);assert(await js('document.querySelector(".plugin-settings-actions button").disabled'));assert.deepEqual((await measure()).disabled,[false,false,false])
 await js('window.precisionBusy(false)');state.busy={blockedActions:true,fieldsEditable:true}
 fs.writeFileSync(path.join(out,'precision.json'),JSON.stringify(state,null,2))
}
