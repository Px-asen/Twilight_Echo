// All SQL is authored by the same immutable first-party owner as the original desktop.
// Statements only reach the isolated source-dialect SQLite database, never the user's database.
import {LibraryDatabasePersonalMusic} from '../../src/main/library/libraryDatabasePersonalMusic.ts'
import {LibraryDatabasePreferences} from '../../src/main/library/libraryDatabasePreferences.ts'
import {LegacyMusicProvenance} from '../../src/main/library/legacyMusicProvenance.ts'
globalThis.Buffer={byteLength:s=>new TextEncoder().encode(s).length}
function dispatch(mode,sql,args=[]){
  const r=JSON.parse(globalThis.__backupSql(mode,sql,JSON.stringify(args)))
  if(r?.error)throw Error(r.error)
  if(mode==='run'||mode==='exec')return r
  const rows=r.rows.map(row=>Object.fromEntries(r.columns.map((name,i)=>[name,row[i]])))
  return mode==='get'?rows[0]:rows
}
const sql={
  isTransaction:true,exec:stmt=>dispatch('exec',stmt),prepare:stmt=>({
    get:(...a)=>dispatch('get',stmt,a),all:(...a)=>dispatch('all',stmt,a),run:(...a)=>dispatch('run',stmt,a),
    *iterate(...a){for(let off=0;;off+=512){const rows=dispatch('all','SELECT * FROM ('+stmt+') LIMIT 512 OFFSET ?',[...a,off]);yield*rows;if(rows.length<512)return}}
  })
}
const music=new LibraryDatabasePersonalMusic({sql,metadata:()=>({revision:0})})
globalThis.nativeMusicBackup=(op,txt)=>{
  const p=JSON.parse(txt)
  if(op.startsWith('provenance.')){const o=new LegacyMusicProvenance(sql);if(op==='provenance.list')return JSON.stringify(o.list(p.id,p.args));if(op==='provenance.read')return JSON.stringify(o.read(p.id,p.args.albumId,p.args.snapshotRevision));if(op==='provenance.review')return JSON.stringify(o.review(p.id,p.args))}
  if(op==='restoreV1Playlists'){const prefs=new LibraryDatabasePreferences({sql,transaction:f=>f()});const rev=prefs.playlistsLoad()?.revision??0;return JSON.stringify(prefs.playlistsRestore(p.lists,p.id,rev,p.now))}
  if(op==='export')return JSON.stringify(music.export(p.maxBytes))
  if(op==='preview')return JSON.stringify(music.preview(p.music,p.conflict))
  if(op==='apply'){music.apply({restoreId:p.id,expectedRevision:music.revision(),music:p.music,conflict:p.conflict,now:p.now},()=>{});return 'true'}
  throw Error('未知的音乐备份操作')
}
