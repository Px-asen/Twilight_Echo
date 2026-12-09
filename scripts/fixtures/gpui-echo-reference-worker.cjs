'use strict'
// Reference fixture: load ONLY the archived original Echo, in the original
// Electron utility process. There is no model configuration or network endpoint.
const fs=require('node:fs'),path=require('node:path'),http=require('node:http'),crypto=require('node:crypto'),assert=require('node:assert/strict')
const {app,utilityProcess}=require('electron')
const [source,archive,out]=process.argv.slice(-3).map(s=>path.resolve(s))
const ID='com.twilightecho.assistant.echo'
const pin='c2c84c487c5fbdd6d1d1a8221238601508461396ff8eed6e280ad57583783d59'
assert.equal(crypto.createHash('sha256').update(fs.readFileSync(archive)).digest('hex'),pin,'unreviewed plugin: refusing Node activation')
fs.mkdirSync(out,{recursive:true});app.setPath('userData',path.join(out,'worker-profile'))
const delay=n=>new Promise(r=>setTimeout(r,n))
const unzip=async dest=>new Promise((resolve,reject)=>{
 const unzip=require('node:module').createRequire(path.join(source,'package.json'))('yauzl')
 unzip.open(archive,{lazyEntries:true},(err,z)=>{if(err)return reject(err);z.on('error',reject);z.on('end',resolve);z.on('entry',e=>{
  const f=path.resolve(dest,e.fileName);if(!f.startsWith(dest+path.sep)){z.close();reject(Error('invalid archive member'));return}
  if(e.fileName.endsWith('/')){fs.mkdirSync(f,{recursive:true});z.readEntry();return}
  fs.mkdirSync(path.dirname(f),{recursive:true});z.openReadStream(e,(err,s)=>{if(err)return reject(err);const w=fs.createWriteStream(f,{flags:'wx'});s.pipe(w);s.on('error',reject);w.on('error',reject);w.on('close',()=>z.readEntry())})
 });z.readEntry()})
})
const tracks=[
 {id:'local:a',title:'June',artist:'Bay Trio',album:'Tides',genre:'Jazz',format:'FLAC',sampleRate:96000,bitDepth:24,bpm:112,duration:178},
 {id:'local:b',title:'June',artist:'Bay Trio',album:'Tides',genre:'',format:'MP3',sampleRate:44100,bpm:0,duration:177}
]
async function main(){
 await app.whenReady();const dir=fs.mkdtempSync(path.join(out,'original-'));await unzip(dir)
 const data=path.join(out,'worker-data');fs.mkdirSync(data);let worker,server,assets
 const manifest=JSON.parse(fs.readFileSync(path.join(dir,'plugin.json')));assert.equal(manifest.id,ID)
 const seen=[],requests=[],settings=new Map(),cookie=crypto.randomUUID(),events=[],sessions=new Set()
 const report=()=>fs.writeFileSync(path.join(out,'worker.json'),JSON.stringify({id:ID,version:manifest.version,workerPid:worker.pid,events:seen,rpc:requests},null,2))
 try{
  worker=utilityProcess.fork(path.join(source,'out/main/pluginHost.js'),[],{serviceName:'Echo source visual reference',stdio:'pipe',env:{...process.env,TWILIGHT_PLUGIN_PROXY_MODE:'off'}})
  let error=null;worker.stderr.on('data',b=>process.stderr.write(b));worker.on('exit',code=>{error=Error('Original plugin worker exited: '+code)})
  worker.on('message',m=>{
   if(m.kind==='experience-event'){const payload=JSON.stringify({event:'plugin',value:{event:m.event,value:m.value}})
     for(const s of sessions)s.write('data: '+payload+'\n\n');return}
   if(m.kind!=='api-call'){events.push(m);return}
   const k=m.namespace+'.'+m.method,[a,b]=m.args||[];seen.push(k);let value=null,ok=true
   if(k==='extensions.registerUi')value=null
   else if(k==='settings.get')value=settings.get(a)??null
   else if(k==='settings.set'){settings.set(a,b);value=true}
   else if(k==='library.queryTracks')value={tracks:tracks.slice(a.offset,a.offset+a.limit),offset:a.offset,total:tracks.length,revision:7}
   else ok=false
   worker.postMessage(ok?{kind:'api-result',requestId:m.requestId,ok,value}:{kind:'api-result',requestId:m.requestId,ok,error:'Unavailable in offline source fixture: '+k})
  })
  const wait=async(fn)=>{for(let i=0;i<200;i++){if(error)throw error;const m=events.find(fn);if(m)return m;await delay(40)}throw Error('Original worker RPC timed out: '+JSON.stringify(events.slice(-3)))}
  await new Promise(r=>worker.once('spawn',r))
  worker.postMessage({kind:'activate',pluginId:ID,manifest,mainPath:path.join(dir,manifest.main),dataDir:data,apiVersion:manifest.apiVersion})
  await wait(m=>m.kind==='activated');let seq=0
  async function invoke(payload){const requestId='v-'+(++seq);requests.push(payload.type);worker.postMessage({kind:'experience-request',requestId,request:payload});const r=await wait(m=>m.kind==='experience-result'&&m.requestId===requestId);if(!r.ok)throw Error(r.error);return r.value}
  const serve=(cb)=>new Promise(resolve=>{const s=http.createServer(cb);s.listen(0,'127.0.0.1',()=>resolve(s))})
  const root=path.join(dir,'ui-dist')
  assets=await serve((req,res)=>{let f=path.resolve(root,'.'+new URL(req.url,'http://localhost').pathname);if(!f.startsWith(root+path.sep)||!fs.statSync(f,{throwIfNoEntry:false})?.isFile()){res.writeHead(404).end();return}
   res.writeHead(200,{'Content-Type':{'.js':'text/javascript','.css':'text/css','.html':'text/html; charset=utf-8'}[path.extname(f)]||'application/octet-stream','X-Content-Type-Options':'nosniff'});fs.createReadStream(f).pipe(res)})
  const ui='http://127.0.0.1:'+assets.address().port
  const sessionUri='/'+cookie
  server=await serve(async(req,res)=>{
   const u=new URL(req.url,'http://localhost');if(!u.pathname.startsWith(sessionUri)){res.writeHead(404).end();return}
   if(u.pathname===sessionUri+'/events'){res.writeHead(200,{'Content-Type':'text/event-stream','Cache-Control':'no-cache'});res.write(': ready\n\n');sessions.add(res);req.on('close',()=>sessions.delete(res));return}
   if(u.pathname===sessionUri+'/rpc'&&req.method==='POST'){
     try{let body='';for await(const b of req){body+=b.toString();assert(body.length<16384)}
       const payload=JSON.parse(body);assert(['state','session.list','session.new','session.load','session.delete','workflow.start'].includes(payload.type),'unexpected source action')
       const v=await invoke(payload);report();res.setHeader('Content-Type','application/json');res.end(JSON.stringify({value:v}))}
     catch(e){res.end(JSON.stringify({error:String(e)}))}return
   }
   if(u.pathname===sessionUri+'/finish'){res.end('done');setTimeout(stop,50);return}
   const accent=process.env.TWILIGHT_ECHO_REFERENCE_ACCENT;assert(!accent||accent==='blue');
   const theme=u.searchParams.get('theme')==='dark'?'dark':'pureWhite'
   res.setHeader('Content-Type','text/html; charset=utf-8');res.end(`<!doctype html><style>html,body,iframe{border:0;margin:0;width:100%;height:100%;display:block}</style><iframe sandbox="allow-scripts allow-same-origin" title="Echo"></iframe>
<script>const frame=document.querySelector('iframe'),ui=${JSON.stringify(ui)};let port;
const events=new EventSource('${sessionUri}/events'); events.onmessage=e=>port?.postMessage(JSON.parse(e.data));
window.addEventListener('message',e=>{if(e.source!==frame.contentWindow||e.origin!==ui||e.data?.type!=='twilight-experience-ready')return;const ch=new MessageChannel();port=ch.port1;
port.onmessage=async e=>{const {id,method,args}=e.data;try{let result;if(method==='settings.read')result={value:{settings:{theme:${JSON.stringify(theme)},lightAccentColor:${JSON.stringify(accent||'')},darkAccentColor:${JSON.stringify(accent||'')},motionPreference:'full'}}};
else if(method==='host.environment')result={value:{reducedMotion:false}};
else if(method==='plugin.request')result=await(await fetch('${sessionUri}/rpc',{method:'POST',body:JSON.stringify(args.request)})).json();
else throw Error('unavailable '+method);port.postMessage({id,...result})}catch(error){port.postMessage({id,error:String(error)})}};port.start();
frame.contentWindow.postMessage({type:'twilight-experience-connect',bridgeVersion:2},ui,[ch.port2]);});frame.src=ui+'/index.html';</script>`)
  })
  let stopped=false;function stop(){if(stopped)return;stopped=true;report();worker.kill();server.closeAllConnections();server.close();assets.closeAllConnections();assets.close();app.quit()}
  const timer=setTimeout(stop,180000);timer.unref()
  fs.writeFileSync(path.join(out,'ready.json'),JSON.stringify({url:'http://127.0.0.1:'+server.address().port+sessionUri,ui}))
 }catch(e){worker?.kill();server?.close();assets?.close();throw e}
}
main().catch(e=>{console.error(e);app.exit(1)})
