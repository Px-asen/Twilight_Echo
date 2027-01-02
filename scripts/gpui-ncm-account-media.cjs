'use strict'
// Stand-in for the service, not for the plugin. Only loopback is bound; the bundled 1.1.4 program runs unchanged.
const http=require('node:http'),fs=require('node:fs'),path=require('node:path'),{spawn}=require('node:child_process'),assert=require('node:assert/strict')
const songs=[{id:501,name:'月光排练',ar:[{id:11,name:'北岸'}],al:{id:21,name:'潮汐 A'},dt:18000},{id:502,name:'月光排练',ar:[{id:12,name:'南岸'}],al:{id:22,name:'潮汐 B'},dt:18000},{id:503,name:'月光返场',ar:[{id:13,name:'西岸'}],al:{id:23,name:'潮汐 C'},dt:18000}]
exports.create=async(source)=>{
 const {eapiReqDecrypt}=require(path.join(source,'node_modules/@neteasecloudmusicapienhanced/api/util/crypto.js'))
 const trace=[];let approved=false,logged=false,fault='none',base,expired=false,issued=0;
 const server=http.createServer(async(req,res)=>{const url=new URL(req.url,base),route=url.pathname,body=[];for await(const b of req)body.push(b);
  const reply=(a,h={})=>{res.writeHead(200,{'Content-Type':'application/json',...h});res.end(JSON.stringify(a))};
  if(route==='/qa/approve'){approved=true;return reply({ok:true})}
  if(route==='/qa/expire'){expired=true;return reply({ok:true})}
  if(route==='/qa/fault'){fault=['media','entitlement','none'].includes(url.searchParams.get('mode'))?url.searchParams.get('mode'):'none';return reply({ok:true})}
  if(route==='/qa/trace')return reply(trace);
  if(route.endsWith('/login/qrcode/unikey')){
   expired=false;issued++;trace.push({qrIssued:issued})
   return reply({code:200,unikey:issued===1?'ncm-offline-qr':'ncm-offline-qr-'+issued})
  }
  if(route.endsWith('/login/qrcode/client/login')&&expired)return reply({code:800,message:'已过期'})
  if(route.endsWith('/login/qrcode/client/login')){if(!approved)return reply({code:801,message:'等待授权'});logged=true;trace.push({auth:'approved'});return reply({code:803,message:'本地夹具确认'},{'Set-Cookie':'MUSIC_U=fixture-ncm-authorized; Path=/'})}
  if(route.endsWith('/nuser/account/get'))return reply(logged?{code:200,account:{id:41021},profile:{userId:41021,nickname:'南岸测试听众',avatarUrl:''}}:{code:301})
  if(route.endsWith('/logout')){logged=false;trace.push({auth:'logout'});return reply({code:200})}
  if(route.includes('/cloudsearch/')){trace.push({search:true});return reply({code:200,result:{songCount:3,songs}})}
  if(route.includes('/song/enhance/player/url')||route.endsWith('/song/enhance/play/url')){
   // Parse only the local generated request, and retain only the synthetic numeric track ID and quality.
   const params=new URLSearchParams(Buffer.concat(body).toString()).get('params');let info={};if(params&&route.startsWith('/eapi/')){try{info=eapiReqDecrypt(params)?.data||{}}catch{}}
   let ids;try{ids=typeof info.ids==='string'?JSON.parse(info.ids):info.ids}catch{}const id=Number(ids?.[0]??info.id),quality=info.level||'standard';const allowed=logged&&songs.some(s=>s.id===id)&&fault!=='entitlement'&&['standard','exhigh'].includes(quality);
   trace.push({request:id||null,quality,authorized:allowed});return reply({code:200,data:[{id,code:allowed?200:403,url:allowed?'https://ncm-audio.fixture.invalid/session-41021/'+id+'.wav':null,type:'wav',br:1536000,level:allowed?quality:null,freeTrialInfo:null}]})}
  if(route.endsWith('/song/detail'))return reply({code:200,songs,privileges:songs.map(s=>({id:s.id,st:0,pl:320000}))})
  if(route.endsWith('/playlist/list'))return reply({code:200,playlist:[],more:false})
  if(route.endsWith('/like/get')||route.includes('/like/list')||route.includes('/likelist'))return reply({code:200,ids:[]})
  trace.push({unhandled:route.slice(0,120)});return reply({code:404,message:'离线夹具不提供该资源'})
 });await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));base='http://127.0.0.1:'+server.address().port;return {base,trace,close:()=>new Promise(resolve=>server.close(resolve))}
}
if(require.main===module){(async()=>{const [src,exe,out]=process.argv.slice(2).map(x=>path.resolve(x));assert(!fs.existsSync(out),'fresh output required');const upstream=await exports.create(src);try{const shared=process.env.TWILIGHT_PLUGIN_HOST_EXE||path.resolve(path.dirname(exe),'../twilight-plugin-host.exe');const host=out+'-plugin-host.exe';fs.copyFileSync(shared,host,fs.constants.COPYFILE_EXCL);const c=spawn(exe,[out,upstream.base],{windowsHide:true,stdio:'inherit',env:{...process.env,TWILIGHT_PLUGIN_HOST_EXE:host}});const code=await new Promise((resolve,reject)=>{c.on('close',resolve);c.on('error',reject)});process.exitCode=code??1}finally{if(fs.existsSync(out))fs.writeFileSync(path.join(out,'upstream-trace.json'),JSON.stringify(upstream.trace,null,2));await upstream.close()}})().catch(e=>{console.error(e);process.exitCode=1})}
