'use strict';
// Uses the real Vue dashboard, with the supplied real engine telemetry and, when available, the recorded library rows.
const fs=require('node:fs'), assert=require('node:assert/strict');
exports.create=wire=>({
  referenceTracks:wire.referenceTracks,
  playback:{...wire.playback},
  read(n){
    if(n==='audio.dsp')return {revision:wire.status.revision||1,processing:wire.processing??{},convolver:{loaded:false},
      scenes:{revision:wire.status.revision||1,activeSceneId:wire.activeSceneId??null,pinnedSceneId:null,scenes:wire.scenes||[],graph:wire.graph,effectiveGraph:wire.graph}};
    if(n==='audio.dsp.status')return wire.status;
    if(n==='playback.diagnostics')return wire.playback.outputInfo;
    if(n==='audio.output')return {revision:1,config:wire.outputConfig,devices:[],capabilities:{}};
    return undefined;
  }
});
exports.exercise=async({win,js,wait,sleep,file})=>{
  await wait("document.querySelector('.signal-card')");
  await js("document.querySelector('.signal-card').scrollIntoView({block:'center',behavior:'instant'})");await sleep(370);
  const measure=()=>js(`(()=>{const s=q=>document.querySelector(q),box=q=>{const e=s(q); if(!e)return null;const b=e.getBoundingClientRect();return [b.x,b.y,b.width,b.height].map(v=>Math.round(v*100)/100)},text=q=>s(q)?.textContent.trim();return {card:box('.signal-card'),dialog:box('.dsp-route-dialog'),head:box('.dsp-route-dialog-head'),formats:box('.dialog-format-bar'),strip:box('.dialog-route-scroll'),nodes:box('.dialog-node-status'),metrics:box('.dialog-live-metrics'),cardText:text('.signal-card'),dialogText:text('.dsp-route-dialog'),nodeLabels:[...document.querySelectorAll('.dialog-node-row')].map(e=>e.textContent.trim()),metricValues:[...document.querySelectorAll('.dialog-metric-grid >div')].map(e=>e.textContent.trim()),focus:document.activeElement?.getAttribute('aria-label'),focusTrace:window.signalFocusTrace}})()`);
  const snap=async name=>{const value=await measure();fs.writeFileSync(file(name+'.json'),JSON.stringify(value,null,2));fs.writeFileSync(file(name+'.png'),(await win.webContents.capturePage()).toPNG());return value};
  const key=k=>{win.webContents.sendInputEvent({type:'keyDown',keyCode:k});win.webContents.sendInputEvent({type:'keyUp',keyCode:k});};
  await js(`(()=>{window.signalFocusTrace=[];const original=HTMLElement.prototype.focus;HTMLElement.prototype.focus=function(...args){if(this.closest('.dsp-route-dialog'))window.signalFocusTrace.push({focus:this.getAttribute('aria-label'),firstEnabled:document.querySelector('.dsp-route-dialog button:not(:disabled)')?.getAttribute('aria-label'),refreshDisabled:document.querySelector('[aria-label="刷新线路"]')?.disabled});return original.apply(this,args)};return true;})()`);
  await snap('electron-card');await js("document.querySelector('.signal-card').focus()");key('Enter');
  await wait("document.querySelector('.dsp-route-dialog')");await sleep(320);
  const dialog=await snap('electron-dialog');assert(dialog.dialogText.includes('实时 DSP 输出线路'));assert(dialog.nodeLabels.length);
  const typography=await js(`Object.fromEntries(['.dialog-eyebrow','.dsp-route-dialog-head h2','.dsp-route-dialog-head p','.dialog-section-head span','.dialog-section-head h3','.dialog-node-row strong','.dialog-node-row small','.dialog-node-state','.dialog-node-row dt','.dialog-node-row dd','.dialog-metric-grid dt','.dialog-metric-grid dd','.route-stage-copy small'].map(q=>{const e=document.querySelector(q),s=getComputedStyle(e);return [q,Object.fromEntries(['fontFamily','fontSize','fontWeight','lineHeight','letterSpacing','padding','margin','height'].map(k=>[k,s[k]]))]}))`);
  fs.writeFileSync(file('electron-style.json'),JSON.stringify(typography,null,2));
  await js("document.querySelector('[aria-label=\"刷新线路\"]').click()");await sleep(260);key('Escape');
  await wait("!document.querySelector('.dsp-route-dialog')");await sleep(60);await snap('electron-return');
};
