import assert from 'node:assert/strict'
import test from 'node:test'
import type { TrackData } from '../../shared/track.ts'
import { buildOfflineHeartRecommendations } from './offlineHeart.ts'

function song(id: string, patch: Partial<TrackData> = {}): TrackData {
  return {
    id, title: id, artist: id, album: '', fileName: id, filePath: '/' + id, source: 'local',
    duration: 180, size: 0, cover: null, lyrics: null, ...patch
  }
}

test('offline recommendations exclude repeats, alternate copies of the seed and non-music sources', () => {
  const seed = song('a')
  const pool = [seed, song('copy', { title: ' A ', artist: 'Ａ' }), song('radio', { source: 'radio' }),
    song('podcast', { source: 'podcast' }), song('recent'), song('b'), song('b')]
  const result = buildOfflineHeartRecommendations(seed, pool, { excludeIds: new Set(['recent']) })
  assert.deepEqual(result.map((track) => track.id), ['b'])
})

test('offline ranking combines tempo, key and play history, then diversifies the album', () => {
  const seed = song('seed', { bpm: 120, initialKey: 'C major' })
  const similar = { bpm: 60, initialKey: '8B', album: 'one', artist: 'duo' }
  const now = 100_000_000
  const pool = [song('a', similar), song('b', similar), song('c', { bpm: 120 }),
    { track: song('d', { bpm: 120, initialKey: 'C' }), lastPlayedAt: now - 1, playCount: 3 }]
  const result = buildOfflineHeartRecommendations(seed, pool, { now, count: 2 })
  assert.deepEqual(result.map((track) => track.id), ['a', 'c'])
})
