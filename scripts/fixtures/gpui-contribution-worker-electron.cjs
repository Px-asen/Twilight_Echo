'use strict'
// Use the original product's utility worker and plugin context. Only two reviewed
// JS packages run here. PowerPulse starts a PowerShell collector and is not run.
const {app,utilityProcess}=require('electron')
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict')
const [source,archive,out]=process.argv.slice(-3).map(f=>path.resolve(f))
const reviewed={
 '89ed2b9e214b3724333c7661d1e8cede50bd1912080ea2b1de871399064f28db':'com.mrwoods1692.provider.voicehub',
 'c2c84c487c5fbdd6d1d1a8221238601508461396ff8eed6e280ad57583783d59':'com.twilightecho.assistant.echo'
}
const pin=require('node:crypto').createHash('sha256').update(fs.readFileSync(archive)).digest('hex')
assert(Object.hasOwn(reviewed,pin),'Original Node worker accepts reviewed archives only')
fs.mkdirSync(out,{recursive:true});const data=path.join(out,'plugin-data');fs.mkdirSync(data,{recursive:true});app.setPath('userData',path.join(out,'profile'))
const unzip=async pkg=>new Promise((resolve,reject)=>{
 const yauzl=require('node:module').createRequire(path.join(source,'package.json'))('yauzl')
 yauzl.open(archive,{lazyEntries:true},(err,z)=>{if(err)return reject(err);z.on('error',reject);z.on('end',resolve);
 z.on('entry',entry=>{try{
  const dest=path.resolve(pkg,entry.fileName);assert(dest.startsWith(pkg+path.sep),'invalid archive path')
  if(entry.fileName.endsWith('/')){fs.mkdirSync(dest,{recursive:true});z.readEntry();return}
  fs.mkdirSync(path.dirname(dest),{recursive:true});z.openReadStream(entry,(e,stream)=>{if(e)return reject(e);const output=fs.createWriteStream(dest,{flags:'wx'});stream.on('error',reject);output.on('error',reject);output.on('close',()=>z.readEntry());stream.pipe(output)})
 }catch(e){z.close();reject(e)}});z.readEntry()})
})
async function run(){await app.whenReady();const pkg=fs.mkdtempSync(path.join(out,'vetted-package-'));await unzip(pkg)
const manifest=JSON.parse(fs.readFileSync(path.join(pkg,'plugin.json'),'utf8'));assert.equal(manifest.id,reviewed[pin]);const grants=new Set(manifest.permissions),issued=[],entries=[],providers=[],settings=new Map([['baseUrl','http://127.0.0.1:0']])
const cp=utilityProcess.fork(path.join(source,'out/main/pluginHost.js'),[],{serviceName:'twilight-plugin-'+manifest.id,stdio:'pipe',env:{...process.env,TWILIGHT_PLUGIN_PROXY_MODE:'off'}})
const messages=[];cp.on('message',m=>{if(m.kind!=='api-call'){messages.push(m);return}
 const k=m.namespace+'.'+m.method;issued.push(k);const [a,b]=m.args||[];let ok=true,v=null
 if(m.namespace==='settings' && grants.has('settings')){
  if(m.method==='get')v=typeof a==='string'?(settings.get(a)??null):Object.fromEntries(settings)
  else if(m.method==='set'){if(typeof a==='string')settings.set(a,b);else Object.assign(settings,a)}else if(m.method==='delete')settings.delete(a);else ok=false
 }else if(k==='extensions.registerUi' && grants.has('ui:inject'))entries.push(a)
 else if(k==='providers.registerMediaProvider'||k==='providers.register'||k==='extensions.registerMediaProvider'){providers.push(a?.id)}
 else ok=false
 cp.postMessage(ok?{kind:'api-result',requestId:m.requestId,ok:true,value:v}:{kind:'api-result',requestId:m.requestId,ok:false,error:'Unprovided isolated host RPC: '+k})
})
const stderr=[];cp.stderr.on('data',b=>stderr.push(b.toString().slice(0,500)))
const wait=async(kind,test=()=>true)=>{for(let n=0;n<125;n++){const err=messages.find(m=>m.kind==='error');if(err)throw Error(JSON.stringify(err));const m=messages.find(m=>m.kind===kind&&test(m));if(m)return m;await new Promise(r=>setTimeout(r,80))}throw Error('Timeout '+kind+'; message kinds='+messages.map(v=>v.kind)+'; api='+issued+'; logs='+JSON.stringify(messages.filter(m=>m.kind==='log').slice(-4)))}
try{
 await new Promise(r=>cp.once('spawn',r));cp.postMessage({kind:'activate',pluginId:manifest.id,manifest,mainPath:path.join(pkg,manifest.main),dataDir:data,apiVersion:manifest.apiVersion})
 await wait('activated');assert(entries.length)
 let state,seq=0
 const request=async(kind,response,body)=>{const requestId='test-'+(++seq);cp.postMessage({kind,requestId,...body});const r=await wait(response,m=>m.requestId===requestId);assert.equal(r.ok,true,r.error);return r.value}
 if(manifest.id==='com.twilightecho.assistant.echo'){
  const api=(type,more={})=>request('experience-request','experience-result',{request:{type,...more}});const v=await api('state'),created=await api('session.new'),id=created.session.id
  assert(id);const listed=await api('session.list'),loaded=await api('session.load',{id});assert.equal(loaded.session.id,id)
  state={fields:Object.keys(v),profiles:v.profiles.length,emptyBefore:v.sessions.length,sessionCreated:true,sessionListed:JSON.stringify(listed).includes(id),sessionLoaded:true};
 }else{
  const e=entries.find(c=>c.kind==='settingsPanel');assert(e)
  const call=(name,args)=>request('ui-command','ui-command-result',{command:name,args})
  const read=()=>call(e.command,[{source:'settingsPanel',pageId:e.id}]);const raw=await read();assert.equal(raw.kind,'settings-form')
  fs.writeFileSync(path.join(out,'form.json'),JSON.stringify(raw,null,2));const vals=Object.fromEntries(raw.fields.filter(f=>f.type!=='button').map(f=>[f.key,f.value]))
  const test=raw.fields.find(f=>f.key==='connectionTest');const bad=await call(test.command,[{action:test.key,values:{...vals,baseUrl:'ftp://not-a-voicehub-endpoint.invalid'}}])
  assert(bad.message.includes('http 或 https')); const saved=await call(raw.submitCommand,[{...vals,baseUrl:'http://127.0.0.1:9/'}]);const after=await read();const endpoint=after.fields.find(f=>f.key==='baseUrl').value;assert.equal(endpoint,'http://127.0.0.1:9')
  state={fieldKeys:raw.fields.map(f=>f.key),error:bad.message,saved:saved.message,reopened:endpoint}
 }
 cp.postMessage({kind:'deactivate',requestId:'done'});await wait('deactivated');fs.writeFileSync(path.join(out,'result.json'),JSON.stringify({id:manifest.id,version:manifest.version,active:true,entries,providers,state,hostRPC:[...new Set(issued)]},null,2))
}finally{cp.kill()}
}
run().then(()=>app.quit(),e=>{console.error(e);app.exit(1)})
