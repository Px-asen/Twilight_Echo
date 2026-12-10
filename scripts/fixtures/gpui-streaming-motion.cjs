'use strict'
const fs=require('node:fs'),assert=require('node:assert/strict')
module.exports=async({win,js,point,sleep,file,host})=>{
  await js('window.shellWire("settings.update",{motionPreference:"full"}).then(window.compactFixture.settings)')
  win.webContents.setFrameRate(60)
  const input=async selector=>{
    const xy=await point(selector)
    for(const type of ['mouseMove','mouseDown','mouseUp'])win.webContents.sendInputEvent({type,...xy,button:'left',clickCount:1})
  }
  const state=()=> {
    const panel=document.querySelector('.stream-view-panel:not([inert]):not([data-motion-snapshot])')
    const out=document.querySelector('.stream-view-panel[data-motion-snapshot], [data-motion-snapshot] .stream-view-panel')
    const pose=e=>{if(!e)return null; const s=getComputedStyle(e),m=new DOMMatrixReadOnly(s.transform==='none'?undefined:s.transform);return [m.e,m.f,+s.opacity]}
    const box=e=>{if(!e)return null;const r=e.getBoundingClientRect();return [r.x,r.y,r.width,r.height]}
    const geometry=e=>e&&({rect:box(e),hero:box(e.querySelector('.music-hero,.stage-hero')),opacity:getComputedStyle(e).opacity,
      position:getComputedStyle(e).position,visibility:getComputedStyle(e).visibility,z:getComputedStyle(e).zIndex,
      parent:e.parentElement?.className,parentRect:box(e.parentElement),offsetParent:e.offsetParent?.className,
      clip:[...function*(a){while(a){const c=getComputedStyle(a);if([c.overflow,c.overflowX,c.overflowY].some(v=>v==='hidden'||v==='clip'||v==='auto'||v==='scroll'))yield [a.className,box(a)];a=a.parentElement}}(e.parentElement)]})
    const scroller=document.querySelector('.streaming-content')
    return {in:pose(panel),out:pose(out),incomingBox:geometry(panel),outgoingBox:geometry(out),scroll:scroller.scrollTop,detail:!!panel?.querySelector('.detail-stage'),hidden:document.hidden,pageMotion:document.documentElement.dataset.teMotion,image:!!panel?.querySelector('.music-hero-open')}
  }
  const before=host.transport()
  await js('document.querySelector(".streaming-content").scrollTop=83')
  await sleep(300)
  for(const [name,selector] of [['forward','.music-hero-open'],['back','.back-btn'],['reverse','.music-hero-open']]){
    await input(selector)
    const start=Date.now(),rows=[],images=[];let reversed=false
    do{
      const value=await js('('+state.toString()+')()')
      value.ms=Date.now()-start
      if(name==='reverse'&&!reversed&&value.detail&&value.in?.[2]>.005&&value.in[2]<.99){await input('.back-btn');reversed=true}
      const shot=await win.webContents.capturePage(); const after=await js('('+state.toString()+')()');value.after={in:after.in,out:after.out,box:after.outgoingBox};value.file=name+'-'+String(rows.length).padStart(2,'0')+'.png'
      images.push(shot);rows.push(value);await sleep(4)
    }while(Date.now()-start<530)
    rows.forEach((s,i)=>fs.writeFileSync(file(s.file),images[i].toPNG()))
    fs.writeFileSync(file(name+'.json'),JSON.stringify(rows,null,2))
    const end=rows.at(-1);assert.equal(end.detail,name==='forward')
    assert(rows.some(s=>s.out && s.in[2]>0 && s.in[2]<1),'expected original overlap '+name)
    if(name!=='forward')assert.equal(end.scroll,83)
    if(name==='reverse')assert(reversed)
  }
  assert.deepEqual(before,host.transport())
  fs.writeFileSync(file('receipt.json'),JSON.stringify({completed:true,cases:['forward','back','reverse'],viewport:[1180,727],retainedScroll:83},null,2))
}
