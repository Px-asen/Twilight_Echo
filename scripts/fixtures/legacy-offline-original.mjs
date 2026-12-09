import { mkdirSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { LibraryDatabase } from '../../src/main/library/libraryDatabase.ts'

const root = resolve(process.argv[2])
mkdirSync(root, { recursive: true })
const db = new LibraryDatabase(join(root, 'music-library.sqlite'))
const track = i => ({ id: `offline-${i}`, title: `Offline ${i}`, artist: 'Offline Artist', album: 'Frozen Album', source: 'local', filePath: `D:/fixture/offline-${i}.wav`, fileName: `offline-${i}.wav`, duration: 1, size: 16044, cover: null, lyrics: null })
try {
  db.replaceDocument({ version: 2, revision: 1, tracks: [track(1)], folders: ['D:/fixture'], exclusions: [] })
  while (db.catalogStatus().localPending) db.catalogAdvance(200)
  const original = db.sql.prepare('SELECT recording_id,release_id FROM catalog_sources WHERE track_id=?').get('offline-1')
  const horizon = db.sql.prepare('SELECT max(rowid) n FROM catalog_entities').get().n
  db.sql.prepare("INSERT INTO metadata_identification_schedule_state(key,value) VALUES('history_horizon',?) ON CONFLICT(key) DO UPDATE SET value=excluded.value").run(String(horizon))
  db.sql.prepare("INSERT INTO metadata_identification_schedule_state(key,value) VALUES('history_cursor','0') ON CONFLICT(key) DO UPDATE SET value=excluded.value").run()
  db.replaceDocument({ version: 2, revision: 2, tracks: Array.from({ length: 405 }, (_, i) => track(i + 1)), folders: ['D:/fixture'], exclusions: [] })
  const remote = { ...track('remote'), id: 'remote-1', source: 'ncm', ncmId: '1', filePath: '', albumId: 'ncm:album-1' }
  let job = db.catalogSync({ kind: 'begin', revision: 1 })
  job = db.catalogSync({ kind: 'append', ...job, tracks: [remote] })
  db.catalogSync({ kind: 'commit', ...job })
  job = db.catalogSync({ kind: 'begin', revision: 2 })
  db.catalogSync({ kind: 'append', ...job, tracks: [{ ...remote, id: 'uncommitted-2', ncmId: '2' }] })
  writeFileSync(join(root, 'expected.json'), JSON.stringify({ original, horizon, pending: db.catalogStatus() }, null, 2))
} finally { db.close() }
