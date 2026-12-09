'use strict';
/** Compare the real Vue renderer and GPUI using one captured native TAE wire. */
const fs = require('node:fs');
const path = require('node:path');
const assert = require('node:assert/strict');
const [reference,native,destination]=process.argv.slice(2).map(v=>path.resolve(v));
const read=(dir,name)=>JSON.parse(fs.readFileSync(path.join(dir,name+'.json'),'utf8'));
const link=(dir,file)=>path.relative(destination,path.join(dir,file)).split(path.sep).join('/');
const esc=s=>String(s).replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
const vue=read(reference,'electron-dialog'), gpui=read(native,'native-dialog-live'), idle=read(native,'native-dialog-idle');
const wire=read(native,'bridge-wire'), actions=read(native,'signal-actions');
const model=gpui.model;
assert.equal(wire.playback.outputInfo.actualBackend,'bridge-pcm');
assert.equal(wire.playback.state,'playing');
assert.deepEqual(gpui.wire,wire);
assert.deepEqual(vue.metricValues,model.metrics.map(([key,value])=>key+value));
assert.deepEqual(vue.nodeLabels,model.nodes.map(n=>n.name+n.detail+n.label+'AVG'+n.avg+'PEAK'+n.peak));
assert(vue.focusTrace.length);assert.equal(vue.focusTrace[0].focus,vue.focusTrace[0].firstEnabled);
assert.equal(vue.focus,vue.focusTrace[0].focus);
assert.equal(read(reference,'electron-return').focus,'打开实时 DSP 输出线路');
for(const text of [model.source,model.output,model.source_full,model.output_full,model.status,model.scene,model.compile,model.device])assert(vue.dialogText.includes(text),text);
for(const n of model.nodes)assert.equal(vue.cardText.includes(n.name),n.compact,n.name);
assert(model.nodes.some(n=>n.id==='signal-crossfeed'&&n.state==='active')||model.nodes.some(n=>n.id==='signal-meter'&&n.state==='active'));
assert.equal(idle.focus,'refresh');assert.equal(actions.backend,'bridge-pcm');
assert.equal(actions.mouseOpen&&actions.enterOpen&&actions.spaceOpen&&actions.refreshReadLiveGraph,true);
assert.deepEqual(actions.tabCycle,['refresh','close','refresh']);
for(const key of ['buttonReturns','escapeReturns','backdropReturns'])assert.equal(actions[key],'card');
const geometry=Object.fromEntries(['head','formats','strip','nodes','metrics'].map((key,i)=>{
    const a=vue[key], b=i<3?gpui.dialog[i]:gpui.diagnostics[i-3];
    return [key,{electron:a,gpui:b,deltaOriginPx:[b[0]-a[0],b[1]-a[1]].map(v=>+v.toFixed(2))}];
}));
const nodeText=model.nodes.map(n=>n.name+' · '+n.label).join(' / ');
const item=(dir,name,caption)=>`<figure><a href="${esc(link(dir,name+'.png'))}"><img src="${esc(link(dir,name+'.png'))}"></a><figcaption>${esc(caption)} · <a href="${esc(link(dir,name+'.json'))}">原始测量</a></figcaption></figure>`;
const pair=(title,a,b)=>`<section><h2>${esc(title)}</h2><div class="pair">${a}${b}</div></section>`;
fs.mkdirSync(destination,{recursive:true});
fs.writeFileSync(path.join(destination,'receipt.json'),JSON.stringify({backend:actions.backend,source:model.source_full,output:model.output_full,scene:model.scene,status:model.status,geometry,stages:model.nodes,metrics:model.metrics,actions,vueFocusOnOpen:vue.focus,vueFocusTrace:vue.focusTrace,vueFocusOnEscape:read(reference,'electron-return').focus},null,2));
fs.writeFileSync(path.join(destination,'review.html'),`<!doctype html><html lang="zh-CN"><meta charset="utf-8"><title>播放链路 · 原版和 GPUI</title><style>*{box-sizing:border-box}body{background:#15171c;color:#ecedf0;font:15px/1.55 system-ui,sans-serif;max-width:1900px;margin:auto;padding:28px}h1,h2{line-height:1.15}h2{font-size:20px;margin:36px 0 12px}.pair{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:14px}figure{margin:0}img{display:block;width:100%;height:auto}figcaption,p{color:#c2c6d0}figcaption{margin-top:6px}a{color:#9fc2ff}</style><h1>首页播放链路</h1><p>1264 × 727，浅色本地首页，12 首已入库音轨。GPUI 从已协商的内存 Bridge 读取当前格式、DSP 图及遥测；完整 Electron 页面使用同一份引擎回执。点击原图查看原尺寸。</p>`
+pair('首页 · 当前线路',item(reference,'electron-card','Electron · 首页底部'),item(native,'native-card-live','GPUI · 关闭对话框后，回到原卡片'))
+pair('实时 DSP 输出线路',item(reference,'electron-dialog','Electron · 已编译链路'),item(native,'native-dialog-live','GPUI · 同一份 TAE 回执'))
+pair('暂停时打开',item(native,'native-card-idle','GPUI · 暂停 / 默认图'),item(native,'native-dialog-idle','GPUI · 初次点击，焦点位于刷新'))
+`<p>${esc(model.source_full)} → ${esc(model.output_full)}<br>${esc(nodeText)}</p><p><a href="receipt.json">逐节点、12 项遥测与布局对照</a> · <a href="${link(native,'bridge-wire.json')}">真正的引擎回执</a> · <a href="${link(native,'signal-actions.json')}">鼠标、键盘与焦点返回</a></p></html>`);
console.log(JSON.stringify({nodes:model.nodes.length,metrics:model.metrics.length,geometry,backend:actions.backend}));
