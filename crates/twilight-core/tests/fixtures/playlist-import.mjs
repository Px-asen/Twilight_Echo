// Offline QA source. Does not request, store or inspect anyone's real authorization.
export async function activate(ctx) {
  let aborted = false
  let firstPages = 0
  let failedOnce = false
  await ctx.twilight.providers.register({
    id: 'qqmusic',
    name: 'Harbor Import',
    capabilities: ['playlist', 'search', 'playbackUrl'],
    async getPlaybackUrl() {
      return null
    },
    async searchSongs() {
      return { items: [], total: 0 }
    },
    async readPlaylistImportPage(id, offset, limit, opt) {
      if (!opt?.signal || opt.credentials || arguments.length !== 4)
        throw Error('Unexpected provider read context')
      if (id === '782') {
        if (offset === 0 && ++firstPages > 1) throw Error('read first page twice')
        if (offset === 100 && !failedOnce) {
          failedOnce = true
          throw Error('network timeout')
        }
      }
      if (id === '779' && offset > 0) {
        await new Promise((_, reject) => {
          const stop = () => {
            aborted = true
            reject(Error('cancelled'))
          }
          opt.signal.addEventListener('abort', stop, { once: true })
          if (opt.signal.aborted) stop()
        })
      }
      let n = id === '779' ? 130 : 205
      if (id === '781' && !aborted) throw Error('cancel did not reach prior read')
      if (id === '780' && offset > 0) n++
      const count = Math.min(limit, n - offset)
      return {
        name: '海港在线歌单',
        songs: Array.from({ length: count }, (_, i) => ({
          platform: 'qq',
          platformId: String((offset + i) % 19),
          title: '潮汐 ' + String(offset + i + 1),
          artist: 'Harbor Ensemble',
          duration: 91
        })),
        total: n,
        nextOffset: offset + count,
        hasMore: offset + count < n
      }
    }
  })
}
