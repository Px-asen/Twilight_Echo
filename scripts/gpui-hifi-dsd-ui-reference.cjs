'use strict';
// Replay the GPUI rack configuration on the independent original addon. The Vue view then consumes the original engine receipt.
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict');
const [modulePath,media,original,native]=process.argv.slice(2).map(x=>path.resolve(x));
const e=require(modulePath);
const read=(p,f)=>JSON.parse(fs.readFileSync(path.join(p,f),'utf8'));
const w=read(native,'bridge-wire.json'),o=read(original,'original.json');
try{
 e.SetOutputBackend('bridge-pcm'); e.SetOutputDevice('48000/2');e.SetOutputConfig(JSON.stringify(w.outputConfig));
 const revision=w.status.revision||1;e.ApplyDspState(revision,JSON.stringify({revision,processing:w.processing,graph:w.graph}));
 e.SetVolume(1);const source=path.join(media,'Reeds.dff');e.LoadQueue(JSON.stringify([{id:'Reeds',source,queueEntryId:'disc-fixture'}]),0);
 e.Play(source,w.playback.position);for(let i=0;i<16;i++){Atomics.wait(new Int32Array(new SharedArrayBuffer(4)),0,0,12);e.PullBridgePcm(512);}
 const playback=JSON.parse(e.GetPlaybackInfo());assert.equal(playback.outputInfo.actualBackend,'bridge-pcm');assert.equal(playback.sourceSampleRate,2822400);assert.equal(playback.sourceChannels,2);
 const referenceTracks=['Reeds','Lake','Song One','Song Two','Surround One'].map((title,i)=>{
  const p=o.records[title].initial,m=o.iso.find(row=>row.title===title);
  return {id:'hifi-fixture-'+i,title,artist:m?.artist||'',album:m?.album||'',source:'local',sampleRate:p.sourceSampleRate,bitDepth:1,duration:p.duration,format:m?'SACD ISO':title==='Reeds'?'DFF':'DSF',fileName:path.basename(p.source).split('?')[0],filePath:p.source,addedAt:1764057600000+i,size:0,cover:null,lyrics:null};
 });
 fs.writeFileSync(path.join(original,'vue-wire.json'),JSON.stringify({...w,playback,status:JSON.parse(e.GetDspGraphStatus()),current:referenceTracks[0].id,referenceTracks},null,2));
}finally{e.Stop();}
