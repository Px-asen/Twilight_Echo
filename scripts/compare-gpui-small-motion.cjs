'use strict'
const assert=require('node:assert/strict'), fs=require('node:fs'),path=require('node:path'),{PNG}=require('pngjs')
const [kind,source,native]=process.argv.slice(2)
assert.ok(['primary','mini'].includes(kind)&&native,'expected primary|mini ELECTRON GPUI')
const file=kind==='primary'?'wizard-primary':'mini-equalizer'
const read=d=>JSON.parse(fs.readFileSync(path.join(d,file+'.json'),'utf8'))
const a=read(source),b=read(native),results=[]
const png=(d,k)=>PNG.sync.read(fs.readFileSync(path.join(d,(kind==='primary'?'wizard-primary-':'')+k+'.png')))
const rgb=(im,x,y,scale)=>{const n=4*(Math.floor(y*scale)*im.width+Math.floor(x*scale));return [...im.data.slice(n,n+3)]}
for(const [k,s] of Object.entries(a)){
  const v=b[k];assert.ok(v,k);const src=png(source,k),gp=png(native,k)
  if(kind==='mini'){
    assert.ok(v.bars.length===3&&s.length===3,k)
    const bars=s.map((p,i)=>{
      const box=v.bars[i],maxError=Math.abs(box[3]-p.rect[3]);assert.ok(maxError<=0.05,k+' LED '+i+' '+maxError)
      const x=box[0]+box[2]/2,y=box[1]+box[3]-.9
      const ink=rgb(gp,x,y,v.scale),bg=rgb(gp,x,y+3,v.scale)
      assert.ok(ink.reduce((t,c,j)=>t+Math.abs(c-bg[j]),0)>12,k+' LED not visible '+i)
      const sourceInk=rgb(src,p.rect[0]+p.rect[2]/2,p.rect[1]+p.rect[3]-.9,1);return {height:box[3],reference:p.rect[3],error:maxError,ink,sourceInk,background:bg}
    })
    const coverPoints=[[20,20],[41,47],[54,90],[100,40],[144,49]].map(([x,y])=>[rgb(src,x,y,1),rgb(gp,x,y,v.scale)])
    const coverError=coverPoints.reduce((sum,[left,right])=>sum+left.reduce((r,ch,c)=>r+Math.abs(ch-right[c]),0),0)/(coverPoints.length*3)
    assert.ok(coverError<12,'missing correct dark no-art fallback: '+coverError)
    results.push({key:k,bars,coverPatchMean:coverError})
  }else{
    let m=s.pose==='none'?[1,0,0,1,0,0]:s.pose.match(/matrix\((.*)\)/)[1].split(',').map(Number)
    if(k!=='sweep'){assert.ok(Math.abs(v.scale-m[0])<.002 && Math.abs(v.y-m[5])<.05 && Math.abs(v.alpha-s.alpha)<.01,k+' pose '+JSON.stringify(v))}
    results.push({key:k,sourceBox:s.b,nativeBox:v.box[0],nativePose:[v.y,v.scale,v.alpha],nativeSweep:v.sweep})
  }
}
if(kind==='primary'){
  assert.equal(b.rest.scene,b.cancel.scene);assert.notEqual(b.cancel.scene,b.disabled.scene)
  assert.ok(b.sweep.sweep>0&&b.sweep.sweep<1 && b.hover.sweep===1 && b.cancel.sweep===0)
  assert.ok(Math.abs(b.hover.age-b.pressed.age)<1,'breathing did not pause under pointer')
  // Positive and negative controls: the white stripe must be visible on the
  // button and must not escape the rounded ends of the button's actual box.
  const rest=png(native,'rest'), mid=png(native,'sweep'), sf=mid.width/1040
  const [x,y,w,h]=b.sweep.box[0], rad=h/2
  let inside=0,outside=0
  for(let j=2;j<h-2;j++)for(let i=1;i<w-1;i++){
    const d=Math.hypot(i+.5-Math.min(w-rad,Math.max(rad,i+.5)),j+.5-rad)-rad
    const px=x+i,py=y+b.sweep.y+j, old=rgb(rest,px,py,sf), ink=rgb(mid,px,py,sf)
    const gain=Math.min(...ink.map((c,n)=>c-old[n]))
    if(d>2.2)outside=Math.max(outside,gain)
    if(d< -3)inside=Math.max(inside,gain)
  }
  assert.ok(outside<12 && inside>18,'sheen mask: '+JSON.stringify({outside,inside}))
  results.find(r=>r.key==='sweep').inkGain={inside,outside}

}
fs.writeFileSync(path.join(native,file+'-comparison.json'),JSON.stringify(results,null,2));console.log(results.length+' matched states')
