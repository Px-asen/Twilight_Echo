
// Both rails are part of the same browse response. Share concurrent reads only;
// refreshing the page must never return a previous account's recommendations.
let youtubeHomeRequest
let youtubeHomeGeneration = 0
async function youtubeHomeRail(kind) {
  const generation = youtubeHomeGeneration
  if (!youtubeHomeRequest || youtubeHomeRequest.generation !== generation) {
    const request = { generation }
    request.promise = innertubePost('browse', { browseId: 'FEmusic_home' })
      .then(parseYoutubeHome)
      .then(result => {
        if (generation !== youtubeHomeGeneration) throw new Error('YouTube Music 账号已变化')
        return result
      })
      .finally(() => {
        if (youtubeHomeRequest === request) youtubeHomeRequest = null
      })
    youtubeHomeRequest = request
  }
  return (await youtubeHomeRequest.promise)[kind]
}

function parseYoutubeHome(data) {
  const sections = nav(data, [...SINGLE_COLUMN_TAB, ...SECTION_LIST], true)
  if (!Array.isArray(sections)) throw new Error('YouTube Music 首页数据格式异常')
  const songs = new Map()
  const playlists = new Map()
  for (const section of sections) {
    const shelf = section.musicCarouselShelfRenderer || section.musicShelfRenderer
    for (const item of shelf?.contents || []) {
      const row = item?.[MRLIR]
      const tile = item?.[MTRIR]
      if (!row && !tile) continue
      const title = row ? getItemText(row, 0) : nav(tile, TITLE_TEXT, true)
      if (!title) continue
      const link = row ? getFlexColumnItem(row, 0)?.text?.runs?.[0] : tile.title.runs[0]
      const endpoint = (row || tile).navigationEndpoint || link?.navigationEndpoint
      const browseId = endpoint?.browseEndpoint?.browseId
      const thumbnails = nav(row || tile, row ? THUMBNAILS : THUMBNAIL_RENDERER, true) || []
      if (browseId) {
        // Album and artist play buttons start radio; they aren't playlist IDs or songs.
        if (browseId.startsWith('VL') && browseId.length > 2 && playlists.size < 6) {
          const id = browseId.slice(2)
          playlists.set(id, { id, name: title, cover: thumbnails[thumbnails.length - 1]?.url || null })
        }
        continue
      }
      const videoId = endpoint?.watchEndpoint?.videoId || row?.playlistItemData?.videoId ||
        nav(row || tile, [...(row ? [...PLAY_BUTTON, 'playNavigationEndpoint'] : THUMBNAIL_OVERLAY_NAVIGATION), ...WATCH_VIDEO_ID], true)
      if (!videoId || songs.has(videoId) || songs.size >= 12) continue
      const runs = row ? getFlexColumnItem(row, 1)?.text?.runs : tile.subtitle?.runs
      const meta = parseSongRuns(runs || [], true)
      songs.set(videoId, normalizeTrack({ ...meta, videoId, title, thumbnails }))
    }
  }
  return { songs: [...songs.values()], playlists: [...playlists.values()] }
}
