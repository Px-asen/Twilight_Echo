// Original disposable catalog for both desktop clients. The harness substitutes only
// QA-owned transport addresses; track IDs, paging and commands are identical.
const base = 'http://recordings.example'
const jacketRoot = ''
const video = 'http://films.example/film.mp4'
const total = 405,
  liked = new Set()
const playlist = {
  id: 'tides',
  name: 'Tide Tables',
  cover: jacketRoot ? jacketRoot + '/cover/2.png' : null,
  coverUrl: jacketRoot ? jacketRoot + '/cover/2.png' : null,
  description: 'A journal of the listening coast.',
  trackCount: total,
  creator: 'Harbor Archive',
  creatorName: 'Harbor Archive',
  providerId: 'harbor'
}
const artist = 'Meridian Ensemble'
function track(i) {
  const id = i === 199 ? '007' : String(i).padStart(3, '0')
  const title =
    i === 0
      ? 'First Light'
      : i === 200
        ? 'Soundings'
        : i === 201
          ? 'Cape Mendocino'
          : i === 202
            ? 'Night Channel'
            : 'Station ' + id
  return {
    id: 'harbor:' + id,
    source: 'harbor',
    sourceTrackId: id,
    cover: jacketRoot ? jacketRoot + '/cover/' + (i % 2) + '.png' : null,
    coverSource: jacketRoot ? jacketRoot + '/cover/' + (i % 2) + '.png' : null,
    title,
    artist,
    album: 'Tide Tables',
    duration: 20,
    mvId: 'film-' + id,
    format: 'WAV',
    fileName: title + '.wav'
  }
}
export async function activate(ctx) {
  await ctx.twilight.providers.register({
    id: 'harbor',
    name: 'Harbor Radio',
    capabilities: ['search', 'library', 'playlist', 'playbackUrl', 'mv', 'lyrics'],
    async fetchUserLibrary() {
      return { playlists: [playlist], likedPlaylist: null }
    },
    async searchPlaylists(q, _limit = 30, offset = 0) {
      return { items: offset ? [] : [playlist], total: 1 }
    },
    async searchAlbums() {
      return { items: [{ id: 'coast', name: 'Tide Tables', artist, trackCount: total }], total: 1 }
    },
    async fetchPlaylistTracksPage(id, offset = 0, limit = 200) {
      const start = offset === 0 ? 0 : (offset - (offset >= 1433 ? 233 : 121)) / 3
      const n = Math.min(total - start, limit)
      return {
        tracks: Array.from({ length: n }, (_, i) => track(start + i)),
        total,
        hasMore: start + n < total,
        nextOffset: 3 * (start + n) + (start + n >= 400 ? 233 : 121)
      }
    },
    async fetchPlaylistTracks() {
      return Array.from({ length: total }, (_, i) => track(i))
    },
    async fetchAlbumTracks() {
      return Array.from({ length: total }, (_, i) => track(i))
    },
    async searchSongs(q, limit = 8, offset = 0) {
      const items = Array.from({ length: total }, (_, i) => track(i)).filter((t) =>
        t.title.toLowerCase().includes(q.toLowerCase())
      )
      return { items: items.slice(offset, offset + limit), total: items.length }
    },
    async getPlaybackUrl(t, options) {
      return {
        streamUrl:
          base +
          '/song.wav?track=' +
          encodeURIComponent(t.id) +
          '&quality=' +
          encodeURIComponent(options?.quality ?? 'standard'),
        providerSource: { expiresAt: Date.now() + 480000 }
      }
    },
    async getTrackMv(t) {
      return {
        url: video,
        providerId: 'harbor',
        quality: '720p',
        title: t.title,
        durationSeconds: 8
      }
    },
    async getLyrics(t) {
      return { lyrics: '[00:00.00]' + t.title }
    },
    async isTrackLiked(id) {
      return liked.has(id)
    },
    async likeTrack(id, next) {
      if (next) liked.add(id)
      else liked.delete(id)
      return true
    }
  })
}
