'use strict'
// The full/off motion passes catch stalled animation separately. These probes score
// the actual static paint: a complete disc (not just its scene rect), the blue
// corner wash, three skeleton cards, and the registered centres of the sleeves.
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict'),{PNG}=require('pngjs')
const [src,native,out]=process.argv.slice(2).map(p=>path.resolve(p))
const read=(d,k)=>JSON.parse(fs.readFileSync(path.join(d,k+'.json'),'utf8'))
const source=read(src,'receipt').cases, load=read(native,'loading-off'),home=read(native,'collage-off')
const raw=(dir)=>PNG.sync.read(fs.readFileSync(path.join(dir,'loading-off.png')))
const rgb=(im,x,y)=>Array.from(im.data.subarray(4*(Math.round(y)*im.width+Math.round(x)),4*(Math.round(y)*im.width+Math.round(x))+3))
const round=n=>+n.toFixed(3)
const center=b=>[b[0]+b[2]*.5,b[1]+b[3]*.5]
const disk=source['loading-off'].nodes.find(n=>n.class==='tls-disc').rect
const offset=(a,b)=>a.map((x,i)=>round(x-b[i]))
const sleeves=source['collage-off'].nodes.map((n,i)=>offset(home.collage.cards.find(c=>c.index===i).center,center(n.rect)))
function ink(im,b,stage){
 const [x,y]=center(b),radius=b[2]*.5;let upper=0,lower=0,count=0;
 // Ignore the centre label and outermost antialiasing. Static grooves are dark.
 for(let j=0;j<48;j++)for(let i=0;i<30;i++){
  const a=(j+.5)/48*Math.PI,r=(.55+(i+.5)/30*.30)*radius;
  const black=sign=>Math.max(...rgb(im,x+r*Math.cos(a),y+sign*r*Math.sin(a)))<185;
  upper+=black(-1);lower+=black(1);count++;
 }
 const at=(u,v)=>rgb(im,stage[0]+stage[2]*u,stage[1]+stage[3]*v),orb=at(.09,.11)
 const card=[.325,.5,.675].map(u=>at(u,.864)).map(c=>round((c[0]+c[1]+c[2])/3))
 return {upper:round(upper/count),lower:round(lower/count),orb,ghost:card}
}
const report={viewport:load.viewport,sleeves,stage:offset(load.loading,source['loading-off'].stage),disc:center(load.discBox).map((x,i)=>round(x-center(disk)[i])),source:ink(raw(src),disk,source['loading-off'].stage),native:ink(raw(native),load.discBox,load.loading)}
if(out)fs.writeFileSync(out,JSON.stringify(report,null,2))
console.log(JSON.stringify(report))
assert(report.native.upper>.92&&report.native.lower>.92,'the resting record is clipped')
assert(report.native.orb[2]-report.native.orb[0]>6,'upper left wash missing')
assert(report.native.ghost.every(x=>x<250),'skeleton cards missing')
assert(Math.max(...report.disc.map(Math.abs))<5,'record is not centred on the source')
assert(sleeves.every(d=>d.every(v=>Math.abs(v)<4)),'a resting sleeve is displaced')
