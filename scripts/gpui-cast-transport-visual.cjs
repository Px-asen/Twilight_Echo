'use strict'
// Feed an unchanged built original renderer the real event snapshots from the headless
// Electron reference. The Core/SOAP sequence was executed separately, not replayed as clicks.
const fs=require('node:fs'),p=require('node:path'),{spawn}=require('node:child_process');
;(async()=>{const [baseline,receipt,dir,electron]=process.argv.slice(2).map(x=>p.resolve(x));fs.mkdirSync(dir,{recursive:false});
let source=fs.readFileSync(p.join(baseline,'capture.cjs'),'utf8').replaceAll('\r\n','\n');
source=source.replace("require('./service.cjs')",'require('+JSON.stringify(p.join(baseline,'service.cjs'))+')').replace("file('bundle/fixture.html')",JSON.stringify(p.join(baseline,'bundle/fixture.html'))).replace("if(process.env.TWILIGHT_GPUI_CAST_SEGMENT)bookmarkHost=await require('./gpui-cast-segment-reference.cjs')","bookmarkHost=await require('./state-host.cjs')");
fs.writeFileSync(p.join(dir,'capture.cjs'),source);fs.writeFileSync(p.join(dir,'tracks.json'),JSON.stringify(['晨光','远岸','归途'].map((title,i)=>['transport-'+(i+1),title,'Loopback Studio','接收器试音',8000,16,60])));
const marks=JSON.parse(fs.readFileSync(receipt)).marks;fs.writeFileSync(p.join(dir,'marks.json'),JSON.stringify(marks));
fs.writeFileSync(p.join(dir,'state-host.cjs'),`'use strict'
const fs=require('node:fs');const states=require('./marks.json');exports.create=({tracks,playback,queue,snap})=>{
let seq=1,phase='idle';const dev={id:'uuid:qa-cast',name:'Studio Renderer',protocol:'dlna',manufacturer:'Twilight QA',model:'Loopback'};
return {handles:n=>n==='cast.devices',command:()=>({revision:1,total:1,offset:0,items:[dev]}),snapshot:()=>({sequence:seq,cast:{revision:1,phase,target:phase==='idle'?null:dev,error:null}}),async exercise({win,js,wait,sleep,file}){for(const [step,name]of [['load','01-receiver-playing'],['pause','02-sought-paused'],['next','03-bar-next'],['natural','04-natural-next'],['early','05-early-stop']]){
const st=states.find(v=>v.name===step);queue.index=st.index;queue.occurrenceId=st.occurrence;Object.assign(playback,{state:st.state,position:st.pos,positionSec:st.pos,positionSeconds:st.pos,duration:60,durationSeconds:60,outputBackend:st.backend,nativePlaybackActive:false});phase=st.phase;seq++;await js('compactFixture.publish('+JSON.stringify(snap())+')');await sleep(350);if(win.isVisible()||win.isFocused())throw Error('not hidden');
const body=await js('document.querySelector(".player-bar")?.innerText||document.querySelector(".playback-bar")?.innerText||document.body.innerText');if(!body.includes(tracks[queue.index].title))throw Error('wrong original title '+name);
fs.writeFileSync(file(name+'.png'),(await win.webContents.capturePage()).toPNG());fs.writeFileSync(file(name+'.json'),JSON.stringify({title:tracks[queue.index].title,state:st.state,seconds:st.pos,hidden:true}));}}}}\n`);
const child=spawn(electron,[p.join(dir,'capture.cjs')],{windowsHide:true,stdio:'inherit',env:{...process.env,NODE_PATH:p.resolve(p.dirname(electron),'../../..')}});const code=await new Promise((yes,no)=>{child.once('error',no);child.once('exit',yes)});if(code!==0)throw Error('reference window: '+code)})().catch(e=>{console.error(e.message);process.exitCode=1});
