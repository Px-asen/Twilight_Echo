// Shared byte format and merge rules; no renderer, filesystem, provider or network ports.
import { PERSONAL_DOMAINS, validatePersonalBackup, validatePersonalDomain, personalBackupJsonReplacer, personalBackupV2JsonReplacer, previewPersonalBackup, personalBackupPathRoots, mergePersonalDomain, remapPersonalPaths } from '../../src/shared/personalBackup.ts'
import { emptyMusicBackupRecords, MUSIC_BACKUP_RECORDS, remapMusicPersonalBackupPaths } from '../../src/shared/musicPersonalBackup.ts'
const limits = {library:100,playlists:20,queue:32,playback:34,lyrics:8,bookmarks:4,radio:4,podcasts:16,statistics:16,versions:8,music:180}
const bytes=s=>new TextEncoder().encode(s).length
function check(doc) {
  if (!validatePersonalBackup(doc)){
    const bad=Object.entries(doc?.data??{}).find(([k,v])=>!PERSONAL_DOMAINS.includes(k)||!validatePersonalDomain(k,v))
    throw Error(bad?bad[0]+'：域内资料无效':'备份格式、版本或域间约束无效')
  }
  for(const [k,v] of Object.entries(doc.data))if(bytes(JSON.stringify(v))>limits[k]*1024*1024)throw Error(k+' 超过容量限制')
  if(bytes(JSON.stringify(doc))>180*1024*1024)throw Error('个人备份超过 180 MiB')
  return doc
}
globalThis.nativePersonalBackup=(op,txt)=>{
  const p=JSON.parse(txt)
  if(op==='schema')return JSON.stringify(MUSIC_BACKUP_RECORDS)
  if(op==='emptyMusic')return JSON.stringify(emptyMusicBackupRecords())
  if(op==='validate'){check(p);return 'true'}
  if(op==='export'){
    const doc=JSON.parse(JSON.stringify(p,p.version===2?personalBackupV2JsonReplacer:personalBackupJsonReplacer));return JSON.stringify(check(doc))
  }
  const b=check(p.backup)
  if(op==='preview'){
    const o=p.options, data={}
    for(const k of o.domains)data[k]=k==='music'?remapMusicPersonalBackupPaths(b.data[k],o.mappings):remapPersonalPaths(b.data[k],o.mappings)
    const result=previewPersonalBackup({...b,data},p.current)
    for(const k of PERSONAL_DOMAINS)if(k in b.data&&!(k in data))result.rows.push({...previewPersonalBackup({...b,data:{[k]:b.data[k]}},{}).rows[0],current:0,conflicts:0})
    result.rows.sort((a,b)=>PERSONAL_DOMAINS.indexOf(a.domain)-PERSONAL_DOMAINS.indexOf(b.domain))
    return JSON.stringify(Object.assign(result,personalBackupPathRoots(b)))
  }
  if(op==='restore'){
    const o=p.options
    if(!['keep-local','use-backup'].includes(o.conflict)||!Array.isArray(o.domains)||!o.domains.length||new Set(o.domains).size!==o.domains.length||
      !o.domains.every(k=>PERSONAL_DOMAINS.includes(k)&&Object.hasOwnProperty.call(b.data,k))||!Array.isArray(o.mappings))throw Error('恢复选项无效')
    const out={}
    for(const k of o.domains) {
      if(k==='music'){out[k]=remapMusicPersonalBackupPaths(b.data[k],o.mappings);continue}
      const incoming=remapPersonalPaths(b.data[k],o.mappings)
      let data=mergePersonalDomain(k,p.current[k],incoming,o.conflict)
      if(k==='playlists' && b.version===2) data=data.map(p=>{if(!p.isDefault)return p; const {trackSnapshots:_snapshots,imported:_import,hiddenSources:_hidden,variantPreferences:_preferred,...view}=p;return {...view,trackIds:[]}})
      if(!validatePersonalDomain(k,data))throw Error(k+' 合并后无效，未写入')
      if(bytes(JSON.stringify(data))>limits[k]*1024*1024)throw Error(k+' 合并后超过容量限制')
      out[k]=data
    }
    return JSON.stringify(out)
  }
  throw Error('未知的个人备份操作')
}
