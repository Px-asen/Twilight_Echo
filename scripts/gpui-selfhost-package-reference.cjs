'use strict'
const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path'),{pathToFileURL}=require('node:url')
const {start}=require('./fixtures/gpui-selfhost-server.cjs')
;(async()=>{
 const [packages,out]=process.argv.slice(2).map(s=>path.resolve(s));fs.mkdirSync(out,{recursive:true});const server=await start()
 try{for(const [id,version] of [['jellyfin','0.1.1'],['navidrome','1.0.0']]){
 const plugin=await import(pathToFileURL(path.join(packages,'com.twilightecho.provider.'+id,version,'index.mjs')).href)
 const setting=new Map();let p;const app={settings:{get:async k=>setting.get(k),set:async(k,v)=>setting.set(k,v),delete:async k=>setting.delete(k)},twilight:{providers:{register:async v=>{p=v}}},logger:{info:()=>undefined}}
 await plugin.activate(app);assert.equal((await p.checkLogin()).loggedIn,false)
 await assert.rejects(p.loginWithServer(server.server[id],server.username,'bad'));assert.equal(setting.size,0)
 await p.loginWithServer(server.server[id],server.username,server.password);assert((await p.checkLogin()).loggedIn)
 const cases=await p.searchSongs('灯塔夜航',2,0),library=await p.fetchUserLibrary(true)
 const detail=await p.fetchPlaylistTracks('night',true),t=detail[105];assert.equal(cases.items.length,2);assert.equal(t.artist,'林澄');assert(t.id.endsWith('r106'))
 const extra=id==='navidrome'?{album:(await p.fetchAlbumTracks('coast')).length,page:(await p.fetchPlaylistTracksPage('night',100,7)).tracks.length}:{all:(await p.fetchPlaylistTracks('@all',true)).length}
 const media=await p.getPlaybackUrl(t);const resp=await fetch(typeof media==='string'?media:media.url,{headers:{Range:'bytes=0-43'}});assert.equal(resp.status,206);assert.equal(Buffer.from(await resp.arrayBuffer()).toString('ascii',0,4),'RIFF')
 server.deny(true);assert.equal((await p.checkLogin()).loggedIn,false);server.deny(false)
 assert((await p.checkLogin()).loggedIn);await p.logout();assert.equal(setting.size,0);assert.equal((await p.checkLogin()).loggedIn,false)
 fs.writeFileSync(path.join(out,id+'.json'),JSON.stringify({source:id,version,results:cases.items.map(t=>({title:t.title,artist:t.artist})),library:library.playlists.map(p=>p.name),members:detail.length,index:105,selected:t.title,artist:t.artist,trackSuffix:'r106',...extra,bytes:'RIFF',badCredentialsRejected:true,logout:true,protocol:server.log.filter(e=>e.source===id)},null,2))
 }}finally{await server.close()}
})().catch(e=>{console.error(e.message.replace(/https?:\/\/\S+/g,'[server]'));process.exitCode=1})
