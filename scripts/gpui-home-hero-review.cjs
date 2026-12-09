'use strict'
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict')
const out=path.resolve(process.argv[2]||'.cache/parity/home-hero'),states={
  'hero-visible':'常显：主卡保留开始/暂停与随机播放',
  'hero-hidden':'隐藏：主卡接管上一首、播放、下一首和定位',
  'hero-hidden-seek':'隐藏：切到下一首、返回、点击时轴 31.7%',
  'hero-auto':'Mini 自动隐藏：主卡接管播放控制',
  'hero-auto-seek':'Mini 自动隐藏：切歌后按比例定位',
  'hero-auto-standard':'标准形态不支持自动隐藏：播放栏常显',
  'hero-inactive':'队列未加载：展示库中曲目和随机播放，不接管'
}
const get=(side,file)=>JSON.parse(fs.readFileSync(path.join(out,side,file+'.json')))
for(const [key,label] of Object.entries(states)){
  const r=get('reference',key),n=get('native',key)
  const required=key.includes('hidden')||key==='hero-auto'||key==='hero-auto-seek'
  assert.equal(n.count,12);assert.equal(n.variant,'LocalHome')
  for(const [src,dst] of [['上一首','home-hero-prev'],['下一首','home-hero-next'],['点击跳转播放进度','home-hero-seek']]){
    assert.equal(!!r.controls[src],required,label);assert.equal(!!n.controls[dst],required,label)
    if(required){const a=r.controls[src],b=n.controls[dst][0];assert.ok(Math.abs(a[0]-b[0])<8 && Math.abs(a[1]-b[1])<16 && Math.abs(a[2]-b[2])<=2 && Math.abs(a[3]-b[3])<=2,JSON.stringify({label,src,a,b}))}
  }
  if(key.endsWith('-seek')){
    const k=key.replace('-seek',''),e=get('reference',k+'-checks').trace,m=get('native',k+'-checks')
    assert.deepEqual(m.slice(0,2).map(x=>[x.id,x.index]),e.slice(0,2).map(x=>[x.track,x.index]))
    assert.equal(m[0].queue,m[1].queue);assert.ok(m.slice(0,2).every(x=>x.total===12))
    assert.equal(m[2].bridge,'bridge-pcm')
    assert.ok(Math.abs(m[2].clock.position-e[2].p.position)<1 && Math.abs(m[2].projectedSeconds-m[2].clock.position)<1)
  }
}
fs.writeFileSync(path.join(out,'review.html'),`<!doctype html><html lang=zh-CN><meta charset=utf-8><title>首页主卡 · 播放控制接管</title><style>body{margin:3vw;font:16px system-ui;color:#142138;background:#edf1f5}h1{margin:0}section{margin:32px 0}article{display:flex;gap:12px}figure{margin:0;width:50%}img{width:100%;border-radius:8px}figcaption{margin:.5em 0}</style><h1>首页主卡何时接管播放</h1><p>同一份 12 首曲库。左为原版完整窗口，右为 GPUI 原生窗口。两个接管状态使用 Bridge 实际切换 a1→a2→a1，并定位到第 58 秒。</p>${Object.entries(states).map(([k,l])=>`<section><h2>${l}</h2><article>${['reference','native'].map((side,i)=>`<figure><figcaption>${i?'GPUI · Bridge PCM':'Electron · 原版 Vue'}</figcaption><a href="${side}/${k}.png"><img src="${side}/${k}.png"></a></figure>`).join('')}</article></section>`).join('')}</html>`)
console.log('7 paired states and both real queue/seek readbacks passed:',out)
