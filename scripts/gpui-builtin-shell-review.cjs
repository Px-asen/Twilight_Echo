'use strict';
// Run after scripts/gpui-preset-shell-reference.cjs and the hidden native builtin_shells example.
const fs = require('node:fs');
const path = require('node:path');
const assert = require('node:assert/strict');
const args = process.argv.slice(2);
if (args.length !== 2) throw new Error('Usage: node scripts/gpui-builtin-shell-review.cjs REFERENCE_DIR NATIVE_DIR');
const [ref, dest] = args.map(p => path.resolve(p));
const presets = ['aurora-reference','obsidian-glass','paper-light','neon-gradient','studio-split','zen-minimal'];
const json = (dir, name) => JSON.parse(fs.readFileSync(path.join(dir,name), 'utf8'));
const rel = p => path.relative(dest,p).split(path.sep).map(encodeURIComponent).join('/');
const number = v => Math.round(v * 100)/100;
const bounds = o => [o.x,o.y,o.width,o.height];
const delta = (a,b) => Math.max(...a.map((v,i)=>Math.abs(v-b[i])));
const report=[];
for (const slug of presets) {
  const dir=path.join(dest,slug), restart=json(dir,'restart.json'), inputs=json(dir,'inputs.json');
  assert.equal(restart.saved.id,'builtin:'+slug);assert.equal(restart.selection.id,restart.saved.id);
  if(slug==='paper-light'){
    const narrow=json(dir,'narrow.json'), wide=json(dir,'wide-again.json');
    assert.equal(narrow.hasBar,true);assert(narrow.paper.width<820);
    assert.equal(wide.hasBar,false);assert(wide.paper.width>820);
  }
  if(slug==='aurora-reference'){
    const pending=json(dir,'dirty-confirm.json');
    assert.notEqual(pending.saved.id,'builtin:'+slug);
    assert(pending.controls['theme-switch-cancel'] && pending.controls['theme-switch-discard']);
  }
  assert.equal(inputs.navigationError,null,slug+' sidebar navigation');assert.equal(inputs.albumRoute,'albums');
  assert.equal(inputs.coverError,null,slug+' playerbar after leaving home');assert.equal(inputs.coverAction,true);
  for (const state of ['closed','open']) {
    const original=json(ref,slug+'-'+state+'.json'), native=json(dir,state+'.json');
    const r=original.bounds;const geometry=json(ref,'geometry.json').find(g=>g.frame===slug+'-'+state);
    const expected=geometry.bar;const content=bounds(native.paper); content[0]+=native.contentLeftPadding;content[2]-=native.contentLeftPadding;
    assert.equal(native.tone,original.attrs.theme);assert.equal(native.selection.id,original.attrs.activeTheme);assert.equal(native.current,'a1');assert.equal(native.addedFirst,'a12');assert.equal(native.homeCount,12);assert.equal(native.queueCount,12);assert.equal(native.sidebarOpen,state==='open');
    assert.equal(native.hasBar,!expected.hidden,slug+' visible bar');assert.equal(native.barMode.toLowerCase(),expected.mode,slug+' bar mode');
    const nativeTitle=bounds(native.titlebar); const barExpected=expected.mode==='standard'?r.bar.bounds:expected.bounds;
    const regions={};
    for (const key of ['nh-turntable','sf-session','sf-albums']) {
      const originalRect=original.surfaces.find(el=>el.class.split(' ').includes(key))?.bounds;
      const nativeRect=native.controls[key]?.[0];
      if(originalRect && nativeRect) regions[key]={electron:originalRect,gpui:nativeRect,delta:nativeRect.map((v,i)=>number(v-originalRect[i]))};
    }
    report.push({slug,state,regions,homeVariant:native.homeVariant,barMode:expected.mode,barVisible:native.hasBar,
      maxPx:{title:number(delta(r.title.bounds,nativeTitle)), home:number(delta(geometry.home,content)),menu:state==='open'?number(delta(geometry.nav,bounds(native.side))):null,bar:!expected.hidden?number(delta(barExpected,bounds(native.bar))):null},
      source:rel(path.join(ref,slug+'-'+state+'.png')), target:rel(path.join(dir,state+'.png')),restart:rel(path.join(dir,'restart.png')),selection:rel(path.join(dir,'selected.png')),inputs:rel(path.join(dir,'inputs.json'))});
  }
}
fs.writeFileSync(path.join(dest,'comparison.json'),JSON.stringify(report,null,2));
const figure=(cap,img)=>'<figure><a href="'+img+'"><img src="'+img+'"></a><figcaption>'+cap+'</figcaption></figure>';
const section=r=>'<article><h2>'+r.slug+' · '+(r.state==='open'?'导航展开':'导航收起')+'</h2><div>'+figure('Electron',r.source)+figure('GPUI',r.target)+'</div><p>'+r.homeVariant+' · '+r.barMode+' · '+(r.barVisible?'播放条可见':'由声场侧栏接管播放')+' · <a href="'+r.selection+'">选择主题</a> / <a href="'+r.restart+'">重新启动</a> / <a href="'+r.inputs+'">点击结果</a></p></article>';
fs.writeFileSync(path.join(dest,'review.html'),'<!doctype html><html lang="zh-CN"><meta charset="utf-8"><title>内置主题：完整外壳对照</title><style>*{box-sizing:border-box}body{font:15px/1.5 system-ui,sans-serif;color:#ecebf3;background:#141417;margin:32px}h1{margin:0}h2{font-size:17px;margin:32px 0 8px}article div{display:grid;grid-template-columns:1fr 1fr;gap:14px}figure{margin:0}img{width:100%;height:auto}figcaption,p{color:#aaa9b2}a{color:#98b6ff}article p{font-size:13px}</style><h1>六个内置主题 · 完整窗口</h1><p>相同的 12 首本地音乐；选择第一首、暂停、无封面。左：Electron，右：GPUI。单击原图可放大。</p>'+report.map(section).join('')+'</html>');
console.table(report.map(r=>({preset:r.slug,state:r.state,...r.maxPx})));
