'use strict'
// Shared additional catalog semantics for real Electron and native entity links.
module.exports = function installEntityFixture(provider) {
  let followed = false
  const originals = Object.fromEntries(Object.entries(provider).filter(([, value]) => typeof value === 'function'))
  const map = (track, index) => ({ ...track, artist: index === 2 ? '' : '同名艺人 / 同名艺人', artists: index === 2 ? [] : [{ id: 'wrong-id', name: '同名艺人' }, { id: 'right-id', name: '同名艺人' }], album: index === 2 ? '' : '潮汐档案', albumId: index === 2 ? null : 'tidal-album' })
  for (const method of ['fetchRecommendSongs', 'fetchPersonalFm', 'fetchPrivateContent', 'fetchPlaylistTracks', 'fetchPlaylistTracksPage']) {
    provider[method] = async (...args) => {
      const result = await originals[method](...args)
      return Array.isArray(result) ? result.map(map) : { ...result, tracks: result.tracks.map(map) }
    }
  }
  if (!provider.capabilities.includes('search')) provider.capabilities.push('search')
  provider.searchArtists = async () => ({ items: [{ id: 'wrong-id', name: '同名艺人', picUrl: null }, { id: 'right-id', name: '同名艺人', picUrl: null }], total: 2 })
  provider.fetchArtistTopSongs = async id => (await originals.fetchPersonalFm()).slice(0, 4).map((track, i) => ({ ...map(track, i), title: `${id} · Movement ${i + 1}` }))
  provider.fetchArtistAlbums = async id => [{ id: 'tidal-album', name: '潮汐档案', artist: '同名艺人', artistId: id, trackCount: 3, isExplicit: true, cover: null }]
  provider.fetchArtistPlaylists = async () => []
  provider.fetchArtistIntro = async id => `当前艺人身份：${id}。海岸室内乐与现场录音。`
  provider.fetchArtistFollowState = async () => followed
  provider.followArtist = async (_id, next) => { followed = next; return true }
  provider.fetchAlbumTracks = async id => (await originals.fetchPrivateContent()).slice(0, 3).map((track, i) => ({ ...map(track, i), title: `${id} · Track ${i + 1}` }))
}
