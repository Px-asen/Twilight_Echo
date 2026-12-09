'use strict'
// Verify a closed disposable profile without printing URLs, titles from unrelated data, or secrets.
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict'),{DatabaseSync}=require('node:sqlite')
module.exports=function readback(dir,source,expected,forbidden=[]){
 const file=path.join(dir,'profile/data/twilight.sqlite'),db=new DatabaseSync(file,{readOnly:true});
 try{
   const q=db.prepare('SELECT q.total_count AS total,e.position AS position,e.track_id AS id,s.payload_json AS snapshot FROM queues q JOIN queue_entries e ON e.queue_id=q.id AND e.entry_id=q.selected_entry JOIN queue_snapshots s ON s.queue_id=q.id AND s.entry_id=e.entry_id').all();
   const row=q.find(r=>r.id.endsWith('r106')&&JSON.parse(r.snapshot).artist==='林澄'&&r.total===expected);
   assert(row,'missing persisted target occurrence');const dto=JSON.parse(row.snapshot);
   const expired=!fs.existsSync(path.join(dir,'profile/data/plugin-data/native-selfhost-authority',source+'.json'));
   assert(expired,'logout left a persistent server authorization');
   const snapshots=db.prepare('SELECT payload_json AS s FROM queue_snapshots').iterate();
   for(const {s}of snapshots)assert(!/api_key=|[?&]t=[0-9a-f]{32}/i.test(s)&&!forbidden.some(v=>s.includes(v)),'a credential reached a queue snapshot');
   const files=fs.readdirSync(dir).filter(n=>n.endsWith('.json'));for(const n of files){const s=fs.readFileSync(path.join(dir,n),'utf8');assert(!/api_key=|[?&]t=[0-9a-f]{32}/i.test(s)&&!forbidden.some(v=>s.includes(v)),'a credential reached an evidence receipt');}
   const answer={source,selected:'r106',artist:dto.artist,position:row.position,queueCount:row.total,authorityPresent:!expired,signedUrlInSnapshots:false,coverOpaque:dto.cover?.startsWith('twilight-media://image/native-selfhost-')===true};assert(answer.coverOpaque);fs.writeFileSync(path.join(dir,'closed.json'),JSON.stringify(answer,null,2));return answer;
 }finally{db.close()}
}
if(require.main===module){const [root,n]=process.argv.slice(2);for(const s of ['jellyfin','navidrome'])module.exports(path.join(root,s),s,Number(n))}
