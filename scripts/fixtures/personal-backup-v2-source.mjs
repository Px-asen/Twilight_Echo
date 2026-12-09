import fs from 'node:fs';import os from 'node:os';import path from 'node:path';
import { LibraryDatabase } from '../../src/main/library/libraryDatabase.ts'
import { validatePersonalBackup } from '../../src/shared/personalBackup.ts'
const favorite=process.argv.includes('--favorite')
const dir=fs.mkdtempSync(path.join(os.tmpdir(),'twilight-source-backup-')), db=new LibraryDatabase(path.join(dir,'fixture.sqlite'))
try{
  db.sql.prepare("INSERT OR REPLACE INTO meta VALUES('music_backup_origin','source-fixture')").run()
  db.replaceDocument({version:2,revision:0,folders:['D:/Fixture'],exclusions:[],tracks:[{id:'fixture-song',filePath:'D:/Fixture/Rain.flac',source:'local',title:'Rain',artist:'Echo',album:'Windows',duration:153}]})
  while(db.catalogStatus().localPending)db.catalogAdvance()
  const rec=String(db.sql.prepare("SELECT recording_id FROM catalog_sources WHERE track_id='fixture-song'").get().recording_id)
  db.ratingsSet({entityId:rec,token:db.ratingsDetail(rec).token,steps:7},100)
  if(favorite)db.preferencesPlaylistsMigrate({version:2,revision:1,savedAt:'2026-01-01T00:00:00Z',data:[{id:'fav-source',isDefault:true,name:'收藏',createdAt:'2026-01-01',trackIds:[]}]},101)
  db.preferencesSet({entityId:rec,token:db.preferencesDetail(rec).token,state:favorite?'favorite':'ban'},102)
  db.sql.prepare("INSERT INTO personal_tags VALUES('default','tag-test','After dark','after dark',1,1,102)").run()
  db.sql.prepare("INSERT INTO personal_tag_members VALUES('default','tag-test',?)").run(rec)
  const data={library:db.exportDocument(),music:db.musicBackupExport(180*1024*1024)}
  const doc={format:'twilight-personal-data',version:2,createdAt:'2026-11-25T00:00:00Z',data}
  if(!validatePersonalBackup(doc))throw Error('source rejected its fixture')
  fs.writeFileSync(new URL('../../crates/twilight-db/tests/fixtures/personal/'+(favorite?'electron-favorite-v2.json':'electron-v2.json'),import.meta.url),JSON.stringify(doc,null,2)+'\n')
}finally {db.close();for(const n of fs.readdirSync(dir))fs.unlinkSync(path.join(dir,n));fs.rmdirSync(dir)}
