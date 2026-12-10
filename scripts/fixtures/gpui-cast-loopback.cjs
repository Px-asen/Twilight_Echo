'use strict'
const fs=require('node:fs'),http=require('node:http'),path=require('node:path')
const listen=async callback=>{const s=http.createServer(callback);await new Promise((ok,reject)=>{s.once('error',reject);s.listen(0,'127.0.0.1',ok)});return s}
exports.listen=listen
exports.receiver=async out=>{
 let state='STOPPED',pos=0,url='',frames=0,loads=0,lastFailedLoad='';const actions=[]
 const fetchRange=async target=>{if(!target)return {status:404,signature:''};const r=await fetch(target,{redirect:'error',headers:{Range:'bytes=0-43'}});const h=Buffer.from(await r.arrayBuffer());return {status:r.status,signature:r.status===206?h.toString('ascii',0,4):'',h}}
 const server=await listen(async(req,res)=>{try{
   if(req.method==='GET'&&(req.url==='/qa/current'||req.url==='/qa/failed')){const r=await fetchRange(req.url.endsWith('failed')?lastFailedLoad:url);res.writeHead(200,{'Content-Type':'application/json','Connection':'close'});return res.end(JSON.stringify({status:r.status,signature:r.signature,loads}))}
   let body='';for await(const b of req)body+=b
   const action=String(req.headers.soapaction).split('#')[1]?.replaceAll('"','');actions.push(action)
   if(action==='SetAVTransportURI'){
     url=body.match(/<CurrentURI>(.*?)<\/CurrentURI>/)[1].replaceAll('&amp;','&');const target=new URL(url);if(target.hostname!=='127.0.0.1'||!target.pathname.startsWith('/media/'))throw Error('Invalid local receiver resource');
     const r=await fetchRange(url);if(r.status!==206||r.signature!=='RIFF')throw Error('Missing WAVE Range');frames=r.h.readUInt32LE(40)/r.h.readUInt16LE(32);loads++;pos=0;state='STOPPED';
     if(fs.existsSync(path.join(out,'fail-load'))){fs.unlinkSync(path.join(out,'fail-load'));lastFailedLoad=url;res.writeHead(500);return res.end('isolated LOAD response lost')}
   }else if(action==='Play')state='PLAYING';else if(action==='Pause')state='PAUSED_PLAYBACK';else if(action==='Seek'){const t=body.match(/<Target>(.*?)<\/Target>/)?.[1];pos=Number(t?.split(':').at(-1)||0)}
   else if(action==='Stop'){if(fs.existsSync(path.join(out,'fail-stop'))){fs.unlinkSync(path.join(out,'fail-stop'));res.writeHead(500);return res.end('STOP not acknowledged')}state='STOPPED'}
   res.writeHead(200,{'Content-Type':'text/xml','Connection':'close'});res.end(`<Envelope><Body><CurrentTransportState>${state}</CurrentTransportState><RelTime>0:00:${String(pos).padStart(2,'0')}</RelTime><TrackDuration>0:00:01.7</TrackDuration></Body></Envelope>`)
 }catch{res.writeHead(500);res.end('local receiver rejected request')}})
 const base=`http://127.0.0.1:${server.address().port}`
 return {endpoint:base+'/avt',address:server.address().port,state:()=>({state,pos,mediaPathOpaque:!!url&&new URL(url).search===''&&new URL(url).pathname.startsWith('/media/'),frames,loads,actions:[...actions]}),close:()=>new Promise(ok=>{server.closeAllConnections();server.close(ok)})}
}
