'use strict';
const fs = require('node:fs');
const path = require('node:path');
const assert = require('node:assert/strict');
const root=path.resolve(process.argv[2]), reference=process.argv[3]&&path.resolve(process.argv[3]);
const read=id=>JSON.parse(fs.readFileSync(path.join(root,id,'home-locator-actions.json'),'utf8'));
const a=read('aurora-reference'), p=read('paper-light');
for(const checked of [a,p])assert.equal(new Set(Object.values(checked).map(s=>s.queue)).size,1,'a scroll or page action replaced the queue');
assert(a['only-top'].top && !a['only-top'].locate && a['back-at-top'].offset<1);
assert(a['current-shelf'].rows.length===1 && a['different-current'].rows.length===0);
assert(p['locate-offscreen'].locate && !p.located.locate && p.located.current==='a8');
assert(Math.abs(p['locate-offscreen'].target-p.located.offset)<2);
const frame=(src,label)=>'<figure><a href="'+src+'"><img src="'+src+'"></a><figcaption>'+label+'</figcaption></figure>';
const pair=(title,...figures)=>'<section><h2>'+title+'</h2><div>'+figures.join('')+'</div></section>';
const image=(id,key,caption)=>frame(id+'/'+key+'.png',caption);
const html='<!doctype html><html lang="zh-CN"><meta charset="utf-8"><title>首页定位和回顶</title><style>*{box-sizing:border-box}body{background:#17171b;color:#eeeef2;font:15px/1.5 system-ui,sans-serif;padding:26px}h1,h2{line-height:1.15}h2{font-size:19px;margin:36px 0 12px}section div{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:14px}figure{margin:0}img{display:block;width:100%;height:auto}p,figcaption{color:#babac5}figcaption{margin-top:6px}a{color:#98b8ff}</style><h1>首页定位与回到顶部</h1><p>Windows 原生实际输入，12 首已暂停的内存 Bridge 队列；点击图片查看原尺寸。切换当前曲和翻页分开检查。</p>'
+pair('档案：翻到下方，当前曲不在本页',...(reference?[frame(path.relative(root,reference).split(path.sep).join('/'),'Electron 原版 · 只有回顶')]:[]),image('aurora-reference','only-top','GPUI · 只有回顶，预留下面的定位按钮位'))
+pair('档案：实际分页改变定位目标',image('aurora-reference','current-shelf','当前曲所在页；歌曲已在视口内，不显示十字'),image('aurora-reference','different-current','改为其他页的歌曲；本页不提供定位'))
+pair('声场：当前曲在下面，点十字滚动到所选行',image('paper-light','locate-offscreen','定位前 · a8 在下面'),image('paper-light','located','定位后 · 当前行已可见，十字消失'))
+'<p>有效视口、每个同 ID 行的位置、当前曲和队列：<a href="aurora-reference/home-locator-actions.json">档案记录</a> · <a href="paper-light/home-locator-actions.json">声场记录</a>。</p></html>';
let extra='';
if(process.argv[4]){
    const folder=path.resolve(process.argv[4]), stage=state=>JSON.parse(fs.readFileSync(path.join(folder,state+'.json'),'utf8'));
    const ranked=stage('04-ranked'), below=stage('04-albums'), back=stage('04-located');
    assert.equal(ranked.current,'a12');assert.equal(ranked.locator.rows.length,2);assert.equal(ranked.locator.locate,null);
    assert.equal(below.locator.rows.length,2);assert(below.locator.locate);assert.equal(back.current,below.current);assert.equal(back.locator.locate,null);
    const center=(below.locator.viewport[0]+below.locator.viewport[1])/2;
    const distances=below.locator.rows.map(([top,bottom])=>(top+bottom)/2-center).sort((u,v)=>Math.abs(u)-Math.abs(v));
    assert(Math.abs(below.locator.target-Math.max(0,Math.min(below.locator.max,below.locator.offset+distances[0])))<1);
    const view=(id,title)=>frame(path.relative(root,path.join(folder,id+'.png')).split(path.sep).join('/'),title);
    extra=pair('默认首页：同一首歌出现在两个架位',view('04-albums','两个 a12 都在视口上方，显示定位'),view('04-located','定位后：距离较近的 a12 已可见'));
}
fs.writeFileSync(path.join(root,'review.html'),html.replace('</html>',extra+'</html>'));
console.log(JSON.stringify({archiveArrow:a['only-top'].top,paperFrom:p['locate-offscreen'].offset,paperTarget:p['locate-offscreen'].target,paperFinal:p.located.offset}));
