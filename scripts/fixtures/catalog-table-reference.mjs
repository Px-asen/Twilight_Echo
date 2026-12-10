import { createApp, h, ref } from 'vue'
import { createPinia, setActivePinia } from 'pinia'
import SongList from '@renderer/components/SongList.vue'
import { installMusicCoreFixture } from '@renderer/components/musicCore.fixture.mjs'
import { useMusicStore } from '@renderer/stores/useMusicStore.ts'
import '@renderer/assets/base.css'
import '@renderer/assets/primeicons.css'
import tracks from './catalog-table-tracks.json'

window.catalogReady = (async () => {
  const library = tracks.map(([id, title, artist, album, sampleRate, bitDepth, duration]) => ({
    id,
    title,
    artist,
    album,
    sampleRate,
    bitDepth,
    duration,
    source: 'local',
    format: 'wav',
    filePath: 'C:/Music/' + id + '.wav',
    fileName: id + '.wav',
    size: 0,
    cover: null,
    lyrics: null
  }))
  window.api = {
    library: { getStorageMode: async () => 'sqlite', onChanged: () => () => {} },
    data: { loadPlaybackBookmarks: async () => null },
    providers: { list: async () => [] }
  }
  const pinia = createPinia()
  setActivePinia(pinia)
  const active = ref(null)
  window.catalogPlayer = {
    currentTrack: active,
    isPlaying: ref(false),
    currentTime: ref(0),
    queue: ref([]),
    playTrack: (t) => {
      active.value = t
    },
    playTrackFromPosition: (t) => {
      active.value = t
    },
    setPlayMode() {
      throw new Error('Unexpected playback call during catalog selection: setPlayMode')
    },
    playNextTrack() {
      throw new Error('Unexpected playback call during catalog selection: playNextTrack')
    },
    appendQueueTracks() {
      throw new Error('Unexpected playback call during catalog selection: appendQueueTracks')
    }
  }
  await installMusicCoreFixture({ revision: 1, authoritative: [], localTracks: library })
  const previous = window.api.core.request
  window.api.core.request = async (id, r) =>
    ['library.tracks', 'tags.list', 'library.metadata'].includes(r.name)
      ? { ok: true, value: await window.catalogQuery(r.name, r.payload) }
      : previous(id, r)
  await useMusicStore().loadPlaylists()
  const app = createApp({
    render: () =>
      h(SongList, {
        category: 'allSongs',
        filter: null,
        hasPlayer: false,
        transitionName: 'page-up'
      })
  })
  app.use(pinia)
  app.mount('#app')
})()
