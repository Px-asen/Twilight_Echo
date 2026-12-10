'use strict'
// Both executables are copied to a private, fresh staging directory so an acceptance
// window cannot lock the workspace build or packaged application. The QQ test uses only an ephemeral loopback WebSocket.
const path=require('node:path'),fs=require('node:fs'),{spawnSync}=require('node:child_process'),assert=require('node:assert/strict')
const [app,worker,root]=process.argv.slice(2).map(p=>path.resolve(p));const bin=path.join(root,'tools')
fs.mkdirSync(root,{recursive:false});fs.mkdirSync(bin);for(const f of [app,worker])fs.copyFileSync(f,path.join(bin,path.basename(f)));
const env={...process.env,PATH:[bin,path.dirname(worker),path.dirname(path.dirname(app)),process.env.PATH].join(path.delimiter),TWILIGHT_PLUGIN_HOST_EXE:path.join(bin,path.basename(worker))}
for(const [source,phases]of [['bili',['first','reopen','after-logout']],['qq',['first','reopen','after-logout']]]){
 for(const phase of phases){const r=spawnSync(path.join(bin,path.basename(app)),[path.join(root,source),source,phase],{env,windowsHide:true,timeout:160000,encoding:'utf8'});
   let msg=String(r.stdout||'')+String(r.stderr||'');assert(!/SESSDATA=|qqmusic_key=|offline-mobile-approval|offline-qq-completed/.test(msg),'credential in probe diagnostics');
   msg=msg.replace(/https?:\/\/\S+/gi,'[endpoint]').replace(/[\da-f]{24,}/gi,'[opaque]');fs.writeFileSync(path.join(root,source+'-'+phase+'.log'),msg);
   if(r.status!==0)throw Error(source+' '+phase+' failed: '+(r.error?.message||msg.slice(-300)))
 }
 const settingDir=path.join(root,source,'profile','data','plugin-data','settings','com.twilightecho.provider.'+(source==='qq'?'qqmusic':'bilibili'));
 const readMap=f=>{const file=path.join(settingDir,f);return fs.existsSync(file)?JSON.parse(fs.readFileSync(file,'utf8')):{}};
 const plain=readMap('settings.json'),secrets=readMap('secrets.json');assert(!Object.hasOwn(secrets,'auth')&&!Object.hasOwn(plain,'auth'),'closed profile still contains an account');
 if(source==='qq')assert(!Object.hasOwn(secrets,'native-device')&&!Object.hasOwn(plain,'native-device')&&plain.disclaimer?.disclaimerVersion==='qqmusic-v1','logout did not preserve the consent/credential boundary');
 fs.writeFileSync(path.join(root,source,'closed.json'),JSON.stringify({source,authPresent:false,disclaimerRetained:source==='qq',reopenedAsGuest:true},null,2));
 for(const file of fs.readdirSync(path.join(root,source)).filter(n=>n.endsWith('.json'))){const evidence=fs.readFileSync(path.join(root,source,file),'utf8');assert(!/SESSDATA=|qqmusic_key=|offline-mobile-approval|offline-qq-completed/.test(evidence),'credential in evidence');}
}
