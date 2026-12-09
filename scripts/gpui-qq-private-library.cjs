'use strict'
// Reopen only a repository-created, synthetic QQ account. Keep the signed reference profile
// and its receipts unchanged. The sealed settings are copied as a directory, not decoded by JS.
const fs=require('node:fs'),p=require('node:path'),assert=require('node:assert/strict'),{spawnSync}=require('node:child_process'),{DatabaseSync}=require('node:sqlite')
const [exe,agent,prior,out]=process.argv.slice(2).map(s=>p.resolve(s)),parity=fs.realpathSync(p.join(__dirname,'../.cache/parity'))
assert(fs.realpathSync(prior).startsWith(parity+p.sep),'use a dedicated QA profile below the parity directory');
const receipt=JSON.parse(fs.readFileSync(p.join(prior,'receipt.json')));assert.equal(receipt.source,'qq');assert.equal(receipt.uid,'41029');assert(receipt.mqttSubscribed&&receipt.phaseBeforePhoneWasGuest);
fs.mkdirSync(out);const tool=p.join(out,'tools');fs.mkdirSync(tool);[exe,agent].forEach(f=>fs.copyFileSync(f,p.join(tool,p.basename(f))));
const settings='data/plugin-data/settings/com.twilightecho.provider.qqmusic';fs.mkdirSync(p.join(out,'profile/data/plugin-data/settings'),{recursive:true});fs.cpSync(p.join(prior,'profile',settings),p.join(out,'profile',settings),{recursive:true});
const r=spawnSync(p.join(tool,p.basename(exe)),[out,'qq','library'],{windowsHide:true,timeout:120000,encoding:'utf8',env:{...process.env,PATH:[p.dirname(p.dirname(exe)),tool,process.env.PATH].join(p.delimiter),TWILIGHT_PLUGIN_HOST_EXE:p.join(tool,p.basename(agent))}});
const log=String(r.stdout||'')+String(r.stderr||'');assert(!/SESSDATA=|qqmusic_key=|offline-qq-completed/.test(log),'credential in QA output');fs.writeFileSync(p.join(out,'probe.log'),log.replace(/https?:\/\/\S+/g,'[endpoint]'));if(r.status!==0)throw Error('private shelf: '+log.slice(-600));
const db=new DatabaseSync(p.join(out,'profile/data/twilight.sqlite'),{readOnly:true});
try{const receipt=JSON.parse(fs.readFileSync(p.join(out,'receipt.json')));const load=id=>db.prepare('select q.total_count as total,e.position,e.track_id as id,q.selected_entry=e.entry_id as selected,s.payload_json as snapshot from queues q join queue_entries e on q.id=e.queue_id join queue_snapshots s on s.queue_id=q.id and s.entry_id=e.entry_id where q.id=? order by e.position').all(id).map(({snapshot,...r})=>{assert(!/qqmusic_key=|offline-qq-completed/.test(snapshot));const dto=JSON.parse(snapshot);return {...r,title:dto.title,artist:dto.artist}});
 const liked=load(receipt.likedQueueId),privateList=load(receipt.privateQueueId);
 assert.deepEqual(liked.map(r=>r.id),['qq:QQBEACONB','qq:QQTIDE']);assert(liked[0].selected);
 assert.deepEqual(privateList.map(r=>r.id),['qq:QQBEACONA','qq:QQBEACONB','qq:QQTIDE']);assert(privateList[1].selected&&privateList[1].artist==='江岬'&&privateList[1].title==='堤岸的灯');fs.writeFileSync(p.join(out,'closed-queue.json'),JSON.stringify({liked,privateList},null,2));
}finally{db.close()}
