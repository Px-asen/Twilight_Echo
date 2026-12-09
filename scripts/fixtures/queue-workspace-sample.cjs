'use strict'
// Identical valid source document for both running renderers; no installed/user tracks.
const fs = require('node:fs')
const when = (n) => new Date(Date.UTC(2026, 11, 1, 1, 0, n)).toISOString()
const track = (n) => ({ id: 'local:' + n, queueEntryId: 'occ:' + n, source: 'local',
  title: '冬日录音 ' + String(n).padStart(3, '0'), artist: '海岸三重奏', album: '沿岸', duration: 170,
  filePath: 'D:/QueueWorkspaceReference/track-' + n + '.flac' })
const sessions = Array.from({ length: 18 }, (_, i) => ({ id: 'set-' + i, name: '聆听手记 ' + String(i + 1).padStart(2, '0'),
  createdAt: when(i), updatedAt: when(i), playMode: i % 3 === 0 ? 'shuffle' : 'sequential', position: 0,
  entries: [track(i)], originalEntryIds: ['occ:' + i], currentEntryId: 'occ:' + i }))
const history = Array.from({ length: 200 }, (_, n) => ({ id: 'heard-' + n, playedAt: when(n), track: track(n), playMode: n % 2 ? 'shuffle' : 'heart' }))
const document = { version: 1, sessions, history }
if (require.main === module) fs.writeFileSync(process.argv[2], JSON.stringify(document))
module.exports = { document }
