import type { TrackData } from '../../shared/track.ts'

interface ListeningHistory {
  track: TrackData
  personalRating?: number
  lastPlayedAt?: number
  playCount?: number
}
export type HeartCandidate = TrackData | ListeningHistory

const PITCH_CLASS: Record<string, number> = {
  c: 0, 'b#': 0, 'c#': 1, db: 1, d: 2, 'd#': 3, eb: 3, e: 4, fb: 4, f: 5,
  'e#': 5, 'f#': 6, gb: 6, g: 7, 'g#': 8, ab: 8, a: 9, 'a#': 10, bb: 10, b: 11, cb: 11
}
const MAJOR_WHEEL = [8, 3, 10, 5, 12, 7, 2, 9, 4, 11, 6, 1]
const MINOR_WHEEL = [5, 12, 7, 2, 9, 4, 11, 6, 1, 8, 3, 10]
interface Key { wheel: number; minor: boolean }

function parseKey(raw?: string): Key | null {
  const value = raw?.trim()
  if (!value) return null
  const wheel = /^(1[0-2]|[1-9])\s*([abdm])$/i.exec(value)
  if (wheel) return { wheel: Number(wheel[1]), minor: /[am]/i.test(wheel[2]) }
  const note = /^([a-g][#b]?)\s*(m|min|minor|maj|major)?$/i.exec(value.replace(/♯/g, '#').replace(/♭/g, 'b'))
  if (!note) return null
  const pitch = PITCH_CLASS[note[1].toLowerCase()]
  if (pitch === undefined) return null
  const minor = /^(m|min|minor)$/i.test(note[2] ?? '')
  return { wheel: (minor ? MINOR_WHEEL : MAJOR_WHEEL)[pitch], minor }
}

function harmonicScore(a: Key | null, b: Key | null): number {
  if (!a || !b) return 0
  const delta = Math.abs(a.wheel - b.wheel)
  if (!delta) return a.minor === b.minor ? 8 : 7
  if (delta === 1 || delta === 11) return a.minor === b.minor ? 6 : 3
  return 0
}

function normalize(value?: string | null): string {
  return (value ?? '').normalize('NFKC').trim().replace(/\s+/gu, ' ').toLowerCase()
}

function tokens(values: (string | null | undefined)[], delimiter: RegExp): Set<string> {
  const result = new Set<string>()
  for (const raw of values) {
    if (!raw) continue
    for (const part of raw.split(delimiter)) {
      const token = normalize(part)
      if (token) result.add(token)
    }
  }
  return result
}

function artists(track: TrackData): Set<string> {
  const names = new Set<string>()
  if (Array.isArray(track.artists)) {
    for (const artist of track.artists) {
      const name = normalize(artist?.name)
      if (name) names.add(name)
    }
  }
  const entries = tokens([track.artist, track.albumArtist], /[;；、]+|\s+\/\s+|\s+feat\.?\s+|\s+ft\.?\s+/iu)
  for (const entry of entries) {
    if (entry !== '未知艺术家' && entry !== 'unknown artist') names.add(entry)
  }
  return names
}

function credits(track: TrackData): Set<string> {
  return tokens([track.composer, track.conductor], /[;；、]+|\s+\/\s+/u)
}

function genres(track: TrackData): Set<string> {
  return tokens([...(track.genres ?? []), track.genre], /[;,/、，；]+/u)
}

function intersects(a: Set<string>, b: Set<string>): boolean {
  for (const item of a) if (b.has(item)) return true
  return false
}

function genreScore(a: Set<string>, b: Set<string>): number {
  if (!a.size || !b.size) return 0
  const matches = [...a].filter((genre) => b.has(genre)).length
  if (matches) return 20 + Math.round((matches / (a.size + b.size - matches)) * 15)
  const words = (tags: Set<string>) => new Set([...tags].flatMap((g) => g.split(/[\s-]+/u)).filter((w) => w.length >= 3))
  return intersects(words(a), words(b)) ? 10 : 0
}

function year(track: TrackData): number | null {
  const match = /\b(1[6-9]\d{2}|20\d{2}|2100)\b/.exec(track.releaseDate ?? '')
  return match ? Number(match[1]) : null
}

function tempoScore(a?: number, b?: number): number {
  if (!a || !b || !Number.isFinite(a) || !Number.isFinite(b) || a <= 0 || b <= 0) return 0
  const delta = Math.min(Math.abs(a - b), Math.abs(a * 2 - b), Math.abs(a - b * 2))
  if (delta <= 4) return 14
  if (delta <= 10) return 10
  if (delta <= 18) return 6
  if (delta <= 28) return 2
  return delta > 45 ? -4 : 0
}

function historyScore({ personalRating, lastPlayedAt, playCount = 0 }: ListeningHistory, now: number): number {
  let score = 0
  if (typeof personalRating === 'number' && Number.isFinite(personalRating)) {
    if (personalRating >= 4.5) score += 10
    else if (personalRating >= 4) score += 7
    else if (personalRating >= 3.5) score += 4
    else if (personalRating <= 2) score -= 10
  }
  if (typeof lastPlayedAt === 'number' && lastPlayedAt > 0) {
    const elapsed = now - lastPlayedAt
    if (elapsed < 2 * 3_600_000) score -= 24
    else if (elapsed < 24 * 3_600_000) score -= 8
    else if (elapsed > 30 * 86_400_000) score += 8
    else if (playCount >= 2 && playCount <= 25) score += 3
  } else if (!playCount) score += 6
  return score
}

export function buildOfflineHeartRecommendations(
  seed: TrackData,
  pool: readonly HeartCandidate[],
  options: { count?: number; now?: number; excludeIds?: ReadonlySet<string> } = {}
): TrackData[] {
  const count = Math.max(1, Math.min(100, options.count ?? 20))
  const now = options.now ?? Date.now()
  const seedTitle = normalize(seed.title)
  const seedArtists = artists(seed)
  const seedCredits = credits(seed)
  const seedGenres = genres(seed)
  const seedKey = parseKey(seed.initialKey)
  const seedYear = year(seed)
  const seedAlbum = normalize(seed.album)
  const seen = new Set([seed.id])
  const scored: { track: TrackData; score: number; artist: string; album: string }[] = []
  for (const raw of pool) {
    const entry = 'track' in raw ? raw : { track: raw }
    const candidate = entry.track
    if (!candidate || typeof candidate.id !== 'string' || !candidate.id) continue
    if (seen.has(candidate.id) || options.excludeIds?.has(candidate.id)) continue
    if (candidate.source === 'radio' || candidate.source === 'podcast') continue
    const names = artists(candidate)
    const sameArtist = intersects(seedArtists, names)
    if (seedTitle && normalize(candidate.title) === seedTitle && sameArtist) continue
    seen.add(candidate.id)
    let score = genreScore(seedGenres, genres(candidate))
    if (sameArtist) score += 22
    else if (intersects(seedCredits, credits(candidate))) score += 18
    const album = normalize(candidate.album)
    if (seedAlbum && seedAlbum === album && seedAlbum !== '未知专辑') score += 4
    score += tempoScore(seed.bpm, candidate.bpm)
    score += harmonicScore(seedKey, parseKey(candidate.initialKey))
    const release = year(candidate)
    if (seedYear !== null && release !== null) {
      const diff = Math.abs(seedYear - release)
      if (diff <= 3) score += 12
      else if (diff <= 8) score += 8
      else if (diff <= 15) score += 4
    }
    score += historyScore(entry, now)
    scored.push({ track: candidate, score, artist: [...names][0] ?? normalize(candidate.artist), album })
  }
  scored.sort((a, b) => b.score - a.score || a.track.title.localeCompare(b.track.title, 'zh') || a.track.id.localeCompare(b.track.id))

  // Only re-rank the strongest candidates as each pick changes the diversity penalties.
  const remaining = scored.slice(0, Math.max(count * 8, 160))
  const selected: TrackData[] = []
  const artistCounts = new Map<string, number>()
  const albumCounts = new Map<string, number>()
  let lastArtist = [...seedArtists][0] ?? normalize(seed.artist)
  while (selected.length < count && remaining.length) {
    let best = 0
    let bestScore = Number.NEGATIVE_INFINITY
    for (let i = 0; i < remaining.length; i++) {
      const { score, artist, album } = remaining[i]
      const effective = score - (artistCounts.get(artist) ?? 0) * 9 - (albumCounts.get(album) ?? 0) * 12 - (artist && artist === lastArtist ? 8 : 0)
      if (effective > bestScore) {
        bestScore = effective
        best = i
      }
    }
    const [picked] = remaining.splice(best, 1)
    selected.push(picked.track)
    if (picked.artist) {
      artistCounts.set(picked.artist, (artistCounts.get(picked.artist) ?? 0) + 1)
      lastArtist = picked.artist
    }
    if (picked.album) albumCounts.set(picked.album, (albumCounts.get(picked.album) ?? 0) + 1)
  }
  return selected
}
