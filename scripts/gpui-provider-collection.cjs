'use strict'
// Fresh folder only. Extract only each original .tep container, not its installed files.
const fs=require('node:fs'),path=require('node:path'),{spawn}=require('node:child_process'),assert=require('node:assert/strict')
async function main(){
 const [source,zip,exe,out,host]=process.argv.slice(2).map(v=>path.resolve(v));assert(!fs.existsSync(out),'fresh isolated output folder required');fs.mkdirSync(out);fs.mkdirSync(path.join(out,'tep'));
 const yauzl=require('node:module').createRequire(path.join(source,'package.json'))('yauzl');
 const entries=await new Promise((resolve,reject)=>yauzl.open(zip,{lazyEntries:true},(err,f)=>{if(err)return reject(err);let list=[];f.on('error',reject);f.on('end',()=>resolve(list));f.on('entry',entry=>{const n=entry.fileName;if(!n.endsWith('.tep')){f.readEntry();return;}
 if(!/^com\.twilightecho\.provider\.(bilibili|qqmusic|kugou|qishui|ytmusic|jellyfin|navidrome)-[\d.]+\.tep$/.test(n))return reject(Error('unexpected package '+n));list.push(n);
 f.openReadStream(entry,(e,r)=>{if(e)return reject(e);const dest=fs.createWriteStream(path.join(out,'tep',n),{flags:'wx'});r.on('error',reject);dest.once('error',reject);dest.once('finish',()=>f.readEntry());r.pipe(dest);});});f.readEntry()}));assert.equal(entries.length,7);
 const dest=path.join(out,'twilight-plugin-host.exe');fs.copyFileSync(host,dest,fs.constants.COPYFILE_EXCL);const env={...process.env,TWILIGHT_PLUGIN_HOST_EXE:dest};fs.writeFileSync(path.join(out,'source.json'),JSON.stringify({archive:path.basename(zip),entries:entries.sort(),privateHost:true},null,2));
 const fixture=await require('./gpui-ncm-account-media.cjs').create(source);try{
 for(const stage of ['install','restart']){const child=spawn(exe,[out,stage,fixture.base],{windowsHide:true,stdio:'inherit',env});const result=await new Promise((resolve,reject)=>{child.once('close',resolve);child.once('error',reject)});if(result!==0)throw Error(stage+' failed (exit '+result+')');}
 }finally{await fixture.close()}
}
if(require.main===module)main().catch(e=>{console.error(e);process.exitCode=1})
