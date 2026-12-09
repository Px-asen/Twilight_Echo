'use strict';
// Compare the *recorded* PCM, not just metadata/URIs. Both capture sets are little-endian stereo float32.
const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path');
const [original,native,vue]=process.argv.slice(2).map(x=>path.resolve(x));
const read=(dir,f)=>JSON.parse(fs.readFileSync(path.join(dir,f),'utf8'));
const a=read(original,'original.json').records,b=read(native,'native.json'),results={};
function channel(dir,title,stage,ch){
 const data=fs.readFileSync(path.join(dir,title+'.'+stage+'.f32le'));const out=[];
 for(let i=ch*4;i+4<=data.length;i+=8)out.push(data.readFloatLE(i));return out;
}
const rms=x=>Math.sqrt(x.reduce((s,v)=>s+v*v,0)/x.length);
function hz(v){
  // Find the strongest tone without giving the estimator the expected frequency.
  const w=v.map((x,i)=>x*(.5-.5*Math.cos(2*Math.PI*i/(v.length-1))));
  function energy(f){const c=2*Math.cos(2*Math.PI*f/48000);let a=0,b=0;
   for(const x of w){const t=x+c*a-b;b=a;a=t;}return a*a+b*b-c*a*b;}
  let best=200,power=-1;const choose=f=>{const p=energy(f);if(p>power){best=f;power=p;}};
  for(let f=200;f<=800;f+=5)choose(f);const peak=best;
  for(let i=-50;i<=50;i++)choose(peak+i/10);return best;
}
for(const [title,r] of Object.entries(a)){
 const n=b[title];assert(n,title); const clip=title==='Lake'||title==='Reeds';
 for(const o of [r.initial,n.initial]){
    assert.equal(o.sourceChannels,title==='Surround One'?6:2);assert.equal(o.sourceSampleRate,2822400);assert.equal(o.isDsd,true);assert.equal(o.decodedSampleRate,48000);
    assert.equal(o.outputInfo.actualBackend,'bridge-pcm');assert.equal(o.dsdMode,'pcm');
 }
 const selector=s=>s.replaceAll('\\','/').split('/').pop();
 assert.equal(selector(r.initial.source),selector(n.initial.source));
 const record={source:selector(n.initial.source),decodedHz:n.initial.decodedSampleRate,sourceChannels:n.initial.sourceChannels,stages:{}};
 if(clip){
  for(const [stage,expect] of [['start',title==='Lake'?330:440],['seek',title==='Lake'?550:660],['resume',title==='Lake'?550:660]]){
   let measured=[];for(const dir of [original,native]){
    const data=channel(dir,title,stage,0);assert(rms(data)>.06,title+' '+stage+' is silent');
    const tone=hz(data);assert(Math.abs(tone-expect)<2.5,title+' '+stage+': '+tone);measured.push(+tone.toFixed(2));
   }record.stages[stage]={expectedHz:expect,originalHz:measured[0],nativeHz:measured[1]};
  }
  for(const v of [r,n]){
    assert.equal(v.paused.state,'paused');assert.equal(v.resumed.state,'playing');
    assert(v.seek.position>=5.95&&v.seek.position<=6.55,JSON.stringify(v.seek.position));
    assert(v.resumed.position>=v.paused.position-.04&&v.resumed.position<v.paused.position+.55,JSON.stringify([v.paused.position,v.resumed.position]));
  }
  record.positions={original:[r.seek.position,r.paused.position,r.resumed.position],native:[n.seek.position,n.paused.position,n.resumed.position]};
 }else{
  const channels=[];
  for(let ch=0;ch<2;ch++){
    const x=channel(original,title,'start',ch),y=channel(native,title,'start',ch);assert.equal(x.length,y.length);
    const X=rms(x),Y=rms(y);assert(X>.02&&Y>.02,title+' silent');
    const corr=x.reduce((s,v,i)=>s+v*y[i],0)/(x.length*X*Y);
    const maxAbs=x.reduce((m,v,i)=>Math.max(m,Math.abs(v-y[i])),0);
    assert(corr>.99&&Math.abs(X-Y)<1e-4&&maxAbs<1e-4,title+' channel '+ch+': '+JSON.stringify({corr,X,Y,maxAbs}));
    channels.push({maxAbs,correlation:+corr.toFixed(6),originalRms:+X.toFixed(5),nativeRms:+Y.toFixed(5)});
  }record.channels=channels;
 }
 results[title]=record;
}
assert.equal(new Set(Object.values(b).map(x=>x.selectedId)).size,5);
const iso=['Song One','Song Two','Surround One'];
for(let i=0;i<iso.length;i++)for(let j=i+1;j<iso.length;j++){
 const x=channel(native,iso[i],'start',0),y=channel(native,iso[j],'start',0);
 assert(Math.abs(x.reduce((s,a,k)=>s+a*y[k],0)/(x.length*rms(x)*rms(y)))<.95,'same programme audio');
}
const coldFile=path.join(native,'cold.json');
if(fs.existsSync(coldFile)){
 const c=read(native,'cold.json'), v=channel(native,'Reeds','cold',0),f=hz(v);
 assert.equal(c.track,b.Reeds.selectedId);assert.equal(c.state,'paused');assert(Math.abs(c.restoredAt-7.25)<.02);assert(Math.abs(f-660)<2 && rms(v)>.06);
 results.Reeds.cold={restoredAt:c.restoredAt,actualPosition:c.playback.position,measuredHz:+f.toFixed(2)};
}
if(vue){
 const v=read(vue,'electron-dialog.json'),s=read(native,'signal.json'),wire=read(native,'bridge-wire.json');
 assert.equal(wire.playback.sourceSampleRate,2822400);assert.equal(wire.playback.decodedSampleRate,48000);
 for(const t of [s.source_full,s.output_full,s.nodes.find(n=>n.id==='output-resampler').detail])assert(v.dialogText.includes(t),t);
 assert.equal(s.metrics.find(([label])=>label==='Overrun')[1],'0');
 assert.equal(s.metrics.find(([label])=>label==='CPU 平均')[1],'0.000 ms');
 results.signal={source:s.source_full,output:s.output_full,rack:s.nodes.find(n=>n.id==='output-resampler').detail,
   original:'electron-dialog.png',native:'native-dialog.png'};
}
fs.writeFileSync(path.join(native,'comparison.json'),JSON.stringify(results,null,2));
console.log(JSON.stringify(results,null,2));
