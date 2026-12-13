// A disposable catalog shared by Electron/GPUI comparison and the isolated QuickJS integration test.
const base = 'http://recordings.example'
const jacketRoot = ''
const names = [
  'Breakwater',
  'Salt Meadow',
  'Far Horizons',
  'Night Channel',
  'First Light',
  'Sea Glass'
]
const jacket = (n) => (jacketRoot ? jacketRoot + '/cover/' + (n % 3) + '.png' : null)
function track(i, edition = 0) {
  const n = i === 144 ? 13 : i
  const id = edition + '-' + n
  return {
    id: 'meridian:' + id,
    source: 'meridian',
    sourceTrackId: id,
    title: names[n % names.length] + ' ' + (n + 1),
    artist: 'Meridian Ensemble',
    album: 'Tidal Almanac',
    duration: 20,
    cover: jacket(n),
    coverSource: jacket(n),
    fileName: id + '.wav',
    filePath: '',
    lyrics: null
  }
}
function list(n, tag = '全部', order = 'hot') {
  return {
    id: tag + '-' + order + '-' + n,
    name: names[n % names.length] + ' · ' + String(n + 1).padStart(2, '0'),
    creatorName: 'Coast Archive',
    trackCount: 211,
    playCount: 17940 * (n + 1),
    cover: jacket(n),
    coverSmall: jacket(n),
    coverSource: jacket(n),
    providerId: 'meridian'
  }
}
let edition = 0
let discoveryLoads = 0
export async function activate(ctx) {
  await ctx.twilight.providers.register({
    id: 'meridian',
    name: 'Meridian Radio',
    capabilities: ['library', 'playlist', 'playbackUrl'],
    ui: {
      icon: 'pi pi-compass',
      color: '#4a887c',
      streamingHome: { requiresLogin: false },
      streamingDiscovery: { supportsSort: true },
      streamingSections: [
        {
          id: 'daily',
          title: '海岸日选',
          eyebrow: 'COASTAL SELECTION',
          description: '来自海岸电台的每日精选。',
          icon: 'pi pi-calendar',
          method: 'fetchRecommendSongs'
        },
        {
          id: 'fm',
          title: '沿岸漫游',
          eyebrow: 'OPEN WATER',
          description: '打开沿岸漫游。',
          icon: 'pi pi-compass',
          method: 'fetchPersonalFm'
        },
        {
          id: 'radar',
          title: '夜航雷达',
          eyebrow: 'AFTER HOURS',
          description: '夜航音乐精选。',
          icon: 'pi pi-send',
          method: 'fetchPrivateContent'
        }
      ]
    },
    async fetchRecommendSongs() {
      const ed = ++edition
      return Array.from({ length: 225 }, (_, i) => track(i, ed))
    },
    async fetchPersonalFm() {
      return Array.from({ length: 8 }, (_, i) => track(101 + i, 4))
    },
    async fetchPrivateContent() {
      return Array.from({ length: 7 }, (_, i) => track(120 + i, 5))
    },
    async fetchRecommendPlaylists() {
      return Array.from({ length: 12 }, (_, i) => list(i))
    },
    async fetchPlaylistCategories() {
      return {
        hotTags: ['海岸', '夜航'],
        groups: [
          {
            id: 0,
            name: '主题',
            tags: [
              { name: '海岸', hot: true },
              { name: '夜航', hot: true },
              { name: '静海', hot: false }
            ]
          }
        ]
      }
    },
    async fetchDiscoveryPlaylists(tag, order, limit, offset) {
      const total = tag === '静海' ? 0 : 64
      const discoveryLoad = ++discoveryLoads
      return {
        items: Array.from({ length: Math.max(0, Math.min(limit, total - offset)) }, (_, i) => ({
          ...list(i + offset, tag, order),
          discoveryLoad
        })),
        offset,
        total,
        hasMore: offset + limit < total
      }
    },
    async fetchHighQualityPlaylists(tag, _limit, before) {
      return {
        items: before
          ? [list(1, tag, 'hq'), list(2, tag, 'hq')]
          : [list(0, tag, 'hq'), list(1, tag, 'hq')],
        total: 3,
        hasMore: !before,
        lasttime: before ? 0 : 5300
      }
    },
    // Original OnlineDashboard requests the full method; the native host may page the same album-sized list.
    async fetchPlaylistTracks() {
      return Array.from({ length: 211 }, (_, i) => track(i, 2))
    },
    async fetchPlaylistTracksPage(_id, offset = 0, limit = 200) {
      return {
        tracks: Array.from({ length: Math.max(0, Math.min(limit, 211 - offset)) }, (_, i) =>
          track(offset + i, 2)
        ),
        total: 211,
        hasMore: offset + limit < 211,
        nextOffset: offset + limit
      }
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
    }
  })
}
