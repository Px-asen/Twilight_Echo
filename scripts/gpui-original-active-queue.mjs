import fs from 'node:fs'
import path from 'node:path'
import {pathToFileURL} from 'node:url'
import assert from 'node:assert/strict'
import {DatabaseSync} from 'node:sqlite'

const [src,out]=process.argv.slice(2).map(p=>path.resolve(p))
fs.mkdirSync(out,{recursive:false})
const load=p=>import(pathToFileURL(path.join(src,p)))
const {LibraryDatabase}=await load('src/main/library/libraryDatabase.ts')
const {createPlaybackSessionStoreBundle}=await load('src/main/persistence/playbackSessionRepository.ts')
const {importLegacyQueue}=await load('src/core/playback/legacyQueueImport.ts')
const wave=path.join(out,'approved-local.wav')
const duration=4,rate=48000,buf=Buffer.alloc(44+rate*duration*2);buf.write('RIFF');buf.writeUInt32LE(buf.length-8,4);buf.write('WAVEfmt ',8);buf.writeUInt32LE(16,16);buf.writeUInt16LE(1,20);buf.writeUInt16LE(1,22);buf.writeUInt32LE(rate,24);buf.writeUInt32LE(rate*2,28);buf.writeUInt16LE(2,32);buf.writeUInt16LE(16,34);buf.write('data',36);buf.writeUInt32LE(buf.length-44,40);for(let i=0;i<rate*duration;i++)buf.writeInt16LE(Math.round(3100*Math.sin(i*2*Math.PI*220/rate)),44+2*i);fs.writeFileSync(wave,buf)
const common={title:'月光练习曲 - 第一乐章',artist:'回声实验室',album:'恢复队列',fileName:'交接测试',duration:1,size:0,cover:null,lyrics:null}
const one={...common,source:'bili',id:'bili:BV1xx411c7XZ:701',filePath:'bili:BV1xx411c7XZ:701',queueEntryId:'b-first'}
const local={...common,id:'legacy-tone',source:'local',filePath:wave,fileName:'approved-local.wav',format:'WAV',duration,queueEntryId:'local-offline'}
const two={...one,queueEntryId:'b-selected'}
const yt={...common,source:'ytm',id:'ytm:offline1234',filePath:'ytm:offline1234',queueEntryId:'yt-other'}
const rows=[one,local,two,yt]
for(const kind of ['sql','split','backup']){
 const root=path.join(out,kind);fs.mkdirSync(root)
 const db=new LibraryDatabase(path.join(root,'music-library.sqlite'))
 db.replaceDocument({version:2,revision:1,tracks:[local],folders:[],exclusions:[]})
 const api={importLegacyPlaybackQueue:async command=>db.importLegacyPlaybackQueue(command),readQueue:async (...args)=>db.readLibraryQueue(...args)}
 const bundle=createPlaybackSessionStoreBundle(root)
 const s={version:1,savedAt:new Date('2026-11-25T06:30:00Z').toISOString(),track:two,queue:rows,queueIndex:0,position:0.25,mode:'trackAndPosition',playMode:kind==='sql'?'shuffle':'listLoop'}
 let expected,render
 if(kind==='sql'){
   const {queue}=await importLegacyQueue({api,session:s,sessionRevision:7,libraryRevision:db.getContentRevision(),originalEntryIds:['local-offline','yt-other','b-first','b-selected']})
   const {queue:_ignored,queueIndex:_ignoredIndex,...state}=s
   await bundle.storage.save({...state,libraryQueue:{id:queue.id,revision:queue.revision,index:queue.index,entryId:queue.selectedEntryId}},0)
   const original=new DatabaseSync(path.join(root,'music-library.sqlite'),{readOnly:true});const durable=original.prepare('SELECT entry_id,track_id,position,original_position FROM queue_entries WHERE queue_id=? ORDER BY position').all(queue.id);original.close();
   render={snapshot:queue,page:db.readLibraryQueue(queue.id,0,200)}
   expected={id:queue.id,rows:durable.map(r=>[r.entry_id,r.track_id,r.position,r.original_position]),index:queue.index}
 }else{
   await bundle.storage.save(s,0)
   if(kind==='backup')await bundle.queueStore.save([one],1)
   // Original's queueRevision join must choose the matching .bak, never the newest unrelated queue.
   const read=await bundle.storage.load();assert.deepEqual(read.data.queue.map(r=>r.queueEntryId),rows.map(r=>r.queueEntryId))
   const memory=new LibraryDatabase(':memory:');memory.replaceDocument({version:2,revision:1,tracks:[local],folders:[],exclusions:[]})
   const rebuilt=await importLegacyQueue({api:{importLegacyPlaybackQueue:async command=>memory.importLegacyPlaybackQueue(command),readQueue:async(...args)=>memory.readLibraryQueue(...args)},session:read.data,sessionRevision:read.revision,libraryRevision:memory.getContentRevision()})
   render={snapshot:rebuilt.queue,page:memory.readLibraryQueue(rebuilt.queue.id,0,200)};memory.close()
   expected={id:null,rows:rows.map((r,i)=>[r.queueEntryId,r.id,i,i]),index:2}
 }
 assert.equal(expected.index,2);fs.writeFileSync(path.join(out,kind+"-renderer.json"),JSON.stringify(render))
 fs.writeFileSync(path.join(root,'settings.json'),JSON.stringify({onboardingCompleted:true,watchLibrary:false,smtcEnabled:false,onlineLyricsFallback:false,playbackResumeMode:'trackAndPosition',streamingActiveProvider:'ytm',audioOutput:'bridge-pcm',audioDevice:'48000/2',softwareVolume:0.75}))
 fs.writeFileSync(path.join(root,'fixture-origin.json'),JSON.stringify({writer:'original-library-and-session-storage',kind,expected,position:0.25},null,2))
 db.close()
}
