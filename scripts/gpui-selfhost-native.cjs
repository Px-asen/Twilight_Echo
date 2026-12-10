'use strict'
const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path'),{spawn}=require('node:child_process')
const {start}=require('./fixtures/gpui-selfhost-server.cjs')
;(async()=>{const [exe,archives,out]=process.argv.slice(2).map(s=>path.resolve(s));fs.mkdirSync(out,{recursive:true});const f=await start()
try{const bundled=path.join(out,'bundled');fs.mkdirSync(bundled,{recursive:true})
for(const [source,version] of [['jellyfin','0.1.1'],['navidrome','1.0.0']]){const dir=path.join(bundled,'com.twilightecho.provider.'+source),p=path.join(archives,'com.twilightecho.provider.'+source,version);fs.mkdirSync(dir,{recursive:true});for(const n of ['plugin.json','index.mjs'])fs.copyFileSync(path.join(p,n),path.join(dir,n));}
for(const source of ['jellyfin','navidrome']){for(const phase of (path.basename(exe).startsWith('selfhost_provider')?['window']:['first','redirect-api','redirect-media','reopen','after-logout'])){
f.redirect(phase.startsWith('redirect-')?phase.slice(9):'');
const child=spawn(exe,[path.join(out,source),bundled],{windowsHide:true,stdio:['ignore','pipe','pipe'],env:{...process.env,PATH:path.dirname(path.dirname(exe))+path.delimiter+process.env.PATH,TWILIGHT_PLUGIN_HOST_EXE:path.join(path.dirname(path.dirname(exe)),'twilight-plugin-host.exe'),TWILIGHT_SELFHOST_SOURCE:source,TWILIGHT_SELFHOST_PHASE:phase,TWILIGHT_SELFHOST_USER:f.username,TWILIGHT_SELFHOST_SECRET:f.password,TWILIGHT_SELFHOST_SERVER:f.server[source]}})
let text='';for(const s of [child.stdout,child.stderr])s.on('data',b=>{text+=b.toString()})
const code=await new Promise((ok,reject)=>{child.on('error',reject);child.once('exit',ok)});
assert(!text.includes(f.password)&&!text.includes(f.token),'secret appeared in child diagnostic');text=text.replace(/https?:\/\/\S+/g,'[server]').replace(/\b[0-9a-f]{24,}\b/gi,'[opaque]');fs.writeFileSync(path.join(out,source+'-'+phase+'.log'),text);if(code!==0)throw Error(source+' '+phase+' (exit '+code+'): '+text.slice(-1800));}}
assert.equal(f.sinkHits,0,'cross-origin request reached the wrong server');for(const s of ['jellyfin','navidrome'])require('./fixtures/gpui-selfhost-readback.cjs')(path.join(out,s),s,path.basename(exe).startsWith('selfhost_provider')?2:107,[f.password,f.token]);fs.writeFileSync(path.join(out,'protocol.json'),JSON.stringify({crossOriginRequests:f.sinkHits,operations:f.log},null,2))
}finally{await f.close()}})().catch(e=>{console.error(e.message);process.exitCode=1})
