'use strict'
// A generated three-song collection, an independent loopback SOAP receiver, and captured GPUI.
// Device requests are validated and observed here; this server never discovers a LAN device.
const fs=require('node:fs'),p=require('node:path'),assert=require('node:assert/strict'),{spawn}=require('node:child_process'),{listen}=require('./fixtures/gpui-cast-loopback.cjs');
;(async()=>{const [exe,root]=process.argv.slice(2).map(x=>p.resolve(x));fs.mkdirSync(root,{recursive:false});const media=p.join(root,'music');fs.mkdirSync(media);
for(let id=1;id<=3;id++){const rate=8000,n=rate*60,b=Buffer.alloc(44+n*2);b.write('RIFF');b.writeUInt32LE(b.length-8,4);b.write('WAVEfmt ',8);b.writeUInt32LE(16,16);b.writeUInt16LE(1,20);b.writeUInt16LE(1,22);b.writeUInt32LE(rate,24);b.writeUInt32LE(rate*2,28);b.writeUInt16LE(2,32);b.writeUInt16LE(16,34);b.write('data',36);b.writeUInt32LE(n*2,40);for(let i=0;i<n;i++)b.writeInt16LE(i===0?id:Math.round(1000*Math.sin(i*id*0.02)),44+i*2);fs.writeFileSync(p.join(media,id+'.wav'),b)}
let state='STOPPED',pos=0,url='',rejectPause=false,actions=[],loads=[],old=[],id=0;
const r=await listen(async(req,res)=>{try{
 if(req.url.startsWith('/qa/')){switch(req.url.slice(4)){case 'finish':state='STOPPED';pos=60;break;case 'early-stop':state='STOPPED';pos=6;break;case 'position-12':pos=12;break;case 'lose-pause':rejectPause=true;break;default:throw Error('unknown test event')};res.end('ok');return}
 let body='';for await(const chunk of req)body+=chunk;const a=String(req.headers.soapaction).split('#')[1]?.replaceAll('"','');actions.push(a);
 if(a==='SetAVTransportURI'){
 const next=body.match(/<CurrentURI>(.*?)<\/CurrentURI>/)?.[1].replaceAll('&amp;','&'),u=new URL(next);assert.equal(u.hostname,'127.0.0.1');assert.equal(u.search,'');assert(u.pathname.startsWith('/media/'));
 if(url)old.push((await fetch(url,{method:'HEAD',redirect:'error'})).status);
 url=next;const q=await fetch(url,{headers:{Range:'bytes=44-45'},redirect:'error'});assert.equal(q.status,206);id=Buffer.from(await q.arrayBuffer()).readInt16LE(0);loads.push(id);state='STOPPED';pos=0;
 }else if(a==='Seek'){const s=body.match(/<Target>(.*?)<\/Target>/)[1].split(':').map(Number);pos=s[0]*3600+s[1]*60+s[2]}
 else if(a==='Play')state='PLAYING';else if(a==='Pause'){if(rejectPause){rejectPause=false;res.writeHead(500);res.end('Pause not acknowledged');return}state='PAUSED_PLAYBACK'}else if(a==='Stop')state='STOPPED';
 res.writeHead(200,{'Content-Type':'text/xml','Connection':'close'});res.end('<Envelope><Body><CurrentTransportState>'+state+'</CurrentTransportState><RelTime>00:'+String(Math.floor(pos/60)).padStart(2,'0')+':'+String(pos%60).padStart(2,'0')+'</RelTime><TrackDuration>00:01:00</TrackDuration></Body></Envelope>');
 }catch(e){res.writeHead(500);res.end('isolated receiver failed');process.stderr.write(e.message+'\n')}});const base='http://127.0.0.1:'+r.address().port;
 try{const child=spawn(exe,[root,'twilight-echo-default'],{stdio:'inherit',windowsHide:true,env:{...process.env,TWILIGHT_GPUI_CAST_TRANSPORT:'1',TWILIGHT_GPUI_CAST_RECEIVER:base+'/soap',TWILIGHT_GPUI_CAST_TRACKS:media}});const code=await new Promise((ok,no)=>{child.on('error',no);child.once('exit',ok)});
 const last=url?(await fetch(url,{method:'HEAD',redirect:'error'}).catch(()=>null))?.status:null;
 fs.writeFileSync(p.join(root,'soap.json'),JSON.stringify({loads,oldTokensOnReplacement:old,lastReadAfterExit:last??'listener-closed',actions,endedState:state},null,2));
 assert.equal(code,0);if(p.basename(exe).startsWith('cast_receiver_clock')){assert.deepEqual(loads,[1,1]);assert.deepEqual(old,[404])}else{assert.deepEqual(loads,[1,2,1,2,2]);assert.deepEqual(old,[404,404,404,404])};assert.equal(state,'STOPPED');
 }finally{r.closeAllConnections();await new Promise(ok=>r.close(ok))}})().catch(e=>{console.error(e.message);process.exitCode=1})
