'use strict'
// Package unmodified Windows frames and their operation receipts. No app or server is required to read the report.
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict')
const {PNG}=require('pngjs')
const [output,track,terminalRef,terminal,toolsRef,tools]=process.argv.slice(2).map(p=>path.resolve(p))
const read=(d,f)=>JSON.parse(fs.readFileSync(path.join(d,f),'utf8'))
const trackRun=read(track,'comparison.json'), termRun=read(terminal,'console-receipt.json'),
  termSource=read(terminalRef,'console-panels.json'), t=read(tools,'bookmark-workflow.json'), s=read(toolsRef,'bookmark-workflow.json')
for(const k of ['settingsEqualizerDspPlugins','bothTones','compactPanels','graphicHeadphoneSearch','draftMenuReload','dirtyCancelAndDiscard','transportAndGlobalThemeUnchanged'])assert.equal(termRun[k],true,k)
assert.deepEqual(termSource.unknown,[]);assert.equal(t.backend,'bridge-pcm');assert.notEqual(t.first,t.second)
assert(t.staleAddRejected&&t.staleRangeRejected);assert.deepEqual(t.range,s.rangePresentation)
assert.equal(t.bookmark.positionSeconds,s.bookmarks[0].positionSeconds);assert.equal(t.jumpSeconds,s.jumpSeconds)
const termPairs=[],geometry=[]
for(const [width,tone] of [[1440,'day'],[1440,'night'],[760,'night']]){
  for(const [panel,label] of [['settings','设置'],['equalizer','均衡器'],['dsp','信号处理'],['plugins','扩展管理']]){
    const key=width+'-'+panel+'-'+tone, actual='host-console-'+(width===760?'compact-':'')+(panel==='settings'?'':panel+'-')+tone
    const reference=termSource.states.find(s=>s.name===key),model=read(terminal,actual+'.json')
    assert(reference&&model.hidden)
    const rail=model.audit['settings-navigation']?.[0],tab=model.audit['rhine-console-equalizer']?.[0]
    if(panel==='settings') {
      assert(tab&&rail);assert(rail[1]>=tab[1]+tab[3],'settings rail covers a terminal tab')
      geometry.push({width,tone,source:reference.settingsRail,native:rail,navigation:tab})
    }
    termPairs.push([key,`${label} · ${width}px · ${tone==='day'?'日间':'夜间'}`,path.join(terminalRef,key+'.png'),path.join(terminal,actual+'.png')])
  }
}
const groups=[
  ['bookmarks','HiFi 工具','同一份 24 秒书签从第二个队列项跳回 0:24。GPUI 的 A–B 区间来自实际 Bridge 引擎；左侧区间图是原版界面对相同宿主状态的呈现。', ['range','bookmark','jump-current-occurrence'].map((k,i)=>[k,['20–40 秒区间循环','保存当前位置','同一首歌再次入队后跳转'][i],path.join(toolsRef,k+'.png'),path.join(tools,k+'.png')])],
  ['console','Rhine 控制终端','原版参照为实际 Electron 终端组件及四个原版页面。参照的顶部 30px 来自主窗，原生图来自已安装插件宿主；标题栏不用于本组比较。',termPairs],
  ['track','曲目信息与版本','本地版本、在线音源、参与人员、评分、保存与返回。原版与 GPUI 使用不同的临时文件根目录，未改变文件身份的其他部分。',trackRun.states.map(k=>[k,k,path.join(trackRun.source,k+'.png'),path.join(track,k+'.png')])]
]
let longResume,sourceSafety
if([toolsRef,tools].some(d=>fs.existsSync(path.join(d,'long-resume.json')))){
  const [electron,gpui]=[toolsRef,tools].map(d=>read(d,'long-resume.json'))
  assert.equal(gpui.duration,electron.duration);assert(Math.abs(gpui.savedOnPause-electron.savedOnPause)<1)
  for(const k of ['progressTicksDoNotWrite','dismissDidNotSeek','rewindDidNotRearm','acceptedOnThirdOccurrence','acceptedAfterFiveSeconds'])assert(electron[k]&&gpui[k],k)
  longResume={electron,gpui}
  groups.unshift(['resume','长曲续播','21 分钟录音在 3:05 暂停。下一次入队先忽略，第三次再继续；迷你条不显示这个提示。原版播放器和书签服务接收宿主观察；GPUI 播放实际 WAV 并输出到 Bridge PCM。原版服务已清除续播提示，但同一次入队的界面仍显示旧按钮；GPUI 会即时收起。',
    [['resume-dismiss','紧凑条 · 忽略之前'],['resume-dismiss-result','忽略后保持在 0:08'],['resume-accept','标准条 · 继续之前'],['resume-accept-result','继续后回到 3:05']].map(([k,l])=>[k,l,path.join(toolsRef,k+'.png'),path.join(tools,k+'.png')])])
}
assert(!fs.existsSync(output),'choose a new report directory')
fs.mkdirSync(output,{recursive:true})
const esc=t=>t.replaceAll('&','&amp;').replaceAll('<','&lt;').replaceAll('"','&quot;')
// Contact sheets use box filtering. Individual linked frames are always originals.
function thumbnail(p,w){
  const h=Math.round(p.height*w/p.width), out=new PNG({width:w,height:h})
  for(let y=0;y<h;y++)for(let x=0;x<w;x++){
    const offset=(y*w+x)*4, vals=[0,0,0];let n=0
    for(let sy=Math.floor(y*p.height/h);sy<Math.floor((y+1)*p.height/h);sy++)
      for(let sx=Math.floor(x*p.width/w);sx<Math.floor((x+1)*p.width/w);sx++){const q=(sy*p.width+sx)*4;for(let c=0;c<3;c++) vals[c]+=p.data[q+c];n++}
    for(let c=0;c<3;c++)out.data[offset+c]=Math.round(vals[c]/n);out.data[offset+3]=255
  }
  return out
}
let body=''
for(const [id,title,summary,pairs] of groups){
  const dir=path.join(output,id);fs.mkdirSync(dir)
  body+=`<section id="${id}"><h2>${title}</h2><p>${summary}</p>`
  let tiles=[],offset=0,batch=1
  function finish(){
    const sheet=new PNG({width:1120,height:offset});sheet.data.fill(255);for(const [img,x,y] of tiles)PNG.bitblt(img,sheet,0,0,img.width,img.height,x,y)
    fs.writeFileSync(path.join(dir,`pairs-${batch}.png`),PNG.sync.write(sheet));batch++;tiles=[];offset=0
  }
  for(const [key,label,source,dest] of pairs){
    const urls=[key+'-electron.png',key+'-gpui.png'];const files=[source,dest]
    const imgs=files.map((p,i)=>{fs.copyFileSync(p,path.join(dir,urls[i]));return PNG.sync.read(fs.readFileSync(p))})
    assert.equal(imgs[0].width,imgs[1].width,key+' width');assert.equal(imgs[0].height,imgs[1].height,key+' height')
    const thumbs=imgs.map(p=>thumbnail(p,560))
    tiles.push([thumbs[0],0,offset],[thumbs[1],560,offset]);offset+=thumbs[0].height
    if(tiles.length===6)finish()
    body+=`<article><h3>${esc(label)}</h3><div>${urls.map((u,i)=>`<figure><figcaption>${i?'GPUI':'Electron'}</figcaption><a href="${id}/${u}"><img loading="lazy" src="${id}/${u}"></a></figure>`).join('')}</div></article>`
  }
  if(tiles.length)finish()
  body+='</section>'
}
if(fs.existsSync(path.join(track,'source-safety.json'))){
  sourceSafety=read(track,'source-safety.json');assert(sourceSafety.sources>=2)
  for(const k of ['readOnlyConfirmNoWrite','siblingSelectedWithoutFileWrite','oldEditorCannotWriteSibling','preferenceSurvivesReload','stalePreferenceNoWrite','failedFileUnchanged','failedCatalogUnchanged','draftPreserved'])assert(sourceSafety[k],k)
  const dir=path.join(output,'source-safety');fs.mkdirSync(dir)
  body+='<section id="source-safety"><h2>文件与来源安全</h2><p>这三帧单列 GPUI 实机，不是原版 / 原生配对。切换当前 WAV 不重写文件；损坏的 FLAC 无法保存时，保留草稿和原曲库记录。</p>'
  for(const [k,label] of [['local-source-choices','查看两个来源'],['local-source-switched','换源并保留偏好'],['legacy-file-write-rejected','无效 FLAC：保留草稿']]){
    fs.copyFileSync(path.join(track,k+'.png'),path.join(dir,k+'.png'));body+=`<article><h3>${label}</h3><a href="source-safety/${k}.png"><img loading="lazy" style="max-width:900px" src="source-safety/${k}.png"></a></article>`
  }
  body+='</section>'
}
fs.writeFileSync(path.join(output,'operations.json'),JSON.stringify({track:trackRun,terminal:termRun,settingsRail:geometry,bookmarks:{electron:s,gpui:t},longResume,sourceSafety},null,2))
fs.writeFileSync(path.join(output,'index.html'),`<!doctype html><html lang="zh-CN"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Twilight Echo · Windows 实机对照</title>
<style>*{box-sizing:border-box}body{margin:0;background:#eef0ee;color:#1d2623;font:15px/1.6 "Segoe UI",sans-serif}header,main{max-width:1640px;margin:auto;padding:24px 3vw}header{padding-bottom:8px}h1{margin:0;font-size:clamp(26px,3vw,42px)}nav{position:sticky;top:0;background:#eef0eef5;padding:10px 3vw;border-block:1px solid #d5dcd6;z-index:1}a{color:#175e52}nav a{margin-right:24px}section{scroll-margin-top:3rem;margin-bottom:4rem}h2{font-size:26px;margin-bottom:0}p{max-width:85ch}article{margin:18px 0 34px}h3{font-size:16px}article div{display:grid;grid-template-columns:1fr 1fr;gap:12px}figure{margin:0}figcaption{color:#57625c}img{display:block;width:100%;height:auto}@media(max-width:660px){article div{grid-template-columns:1fr}}</style>
<header><h1>Windows 实机对照</h1><p>Twilight Echo · 点击任一画面查看原图。<a href="operations.json">操作回执</a></p></header><nav>${groups.map(([id,title])=>`<a href="#${id}">${title}</a>`).join('')}${sourceSafety?'<a href="#source-safety">文件安全</a>':''}</nav><main>${body}</main></html>`)
console.log(groups.map(([id,,,pairs])=>id+': '+pairs.length).join('; '))
