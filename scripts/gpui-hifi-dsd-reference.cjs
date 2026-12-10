'use strict';
// Original Electron N-API module plus its shipped engine DLL. The only playback sink selected is the pull-only Bridge.
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict');
const [addon,media,out]=process.argv.slice(2).map(p=>path.resolve(p));
const e=require(addon);fs.mkdirSync(out,{recursive:true});
const unpack=x=>JSON.parse(x);
const sleep=ms=>Atomics.wait(new Int32Array(new SharedArrayBuffer(4)),0,0,ms);
function capture(count,file){
 const chunks=[]; const deadline=Date.now()+4000;while(chunks.length<count){
   assert(Date.now()<deadline,'no active PCM: '+file);sleep(12);
   const block=e.PullBridgePcm(512);assert.equal(block.channels,2);assert.equal(block.sampleRate,48000);if(block.pcm.some(x=>x!==0))chunks.push(block.pcm);
 }
 fs.writeFileSync(path.join(out,file+'.f32le'),Buffer.concat(chunks));return unpack(e.GetPlaybackInfo());
}
function main(){
 e.SetOutputBackend('bridge-pcm');e.SetOutputDevice('48000/2');e.SetOutputConfig(JSON.stringify({dsdOutputMode:'pcm',pcmToDsdMode:'off'}));e.SetVolume(1);
 const iso=unpack(e.GetMetadata(path.join(media,'Twilight Album.iso')));
 const rows=[...['Lake.dsf','Reeds.dff'].map(x=>({title:x.split('.')[0],source:path.join(media,x)})),...iso.isoTracks];
 const records={};
 for(const r of rows){
    const clip=/\.(dsf|dff)$/i.test(r.source);e.Stop();e.LoadQueue(JSON.stringify([{id:r.title,source:r.source,queueEntryId:r.title}]),0);e.Play(r.source);
    const initial=capture(clip?16:1,r.title+'.start');assert.equal(initial.outputInfo.actualBackend,'bridge-pcm');
    const states={initial};
    if(clip){e.Seek(6);states.seek=capture(16,r.title+'.seek');e.Pause();states.paused=unpack(e.GetPlaybackInfo());e.Play(r.source,states.paused.position);states.resumed=capture(16,r.title+'.resume');}
    records[r.title]=states;
 }
 fs.writeFileSync(path.join(out,'original.json'),JSON.stringify({iso:iso.isoTracks,records},null,2));
}
try{main()}finally{e.Stop()}
