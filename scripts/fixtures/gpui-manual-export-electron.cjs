'use strict'
const fs = require('node:fs')
const assert = require('node:assert/strict')
const fixture = require('./export-fixture.json')

exports.create = async ({ s, tracks, db }) => {
  const documents = fixture.entries.map(({ detached: _detached, ...track }) => ({
    ...tracks[0], ...track, fileName: track.filePath.split(/[\\/]/).pop() ?? '', cover: null
  }))
  db.replaceDocument({ version: 2, revision: 2, tracks: [...tracks, documents[0]], folders: ['C:/Music', 'Z:/Music'], exclusions: [] })
  const seed = [{
    id: 'source', name: fixture.name, trackIds: documents.map(t => t.id),
    trackSnapshots: Object.fromEntries(documents.map(t => [t.id, t])), createdAt: '2026-12-01'
  }]
  const api = Object.fromEntries(['preferencesPlaylistsLoad', 'preferencesPlaylistsMigrate', 'preferencesPlaylistsSave',
    'getTracksByIds', 'lookupTracksByPaths', 'getMetadata', 'queryTracks', 'queryCollections', 'syncPlaylistView']
    .map(name => [name, async (...args) => db[name](...args)]))
  const now = () => 1796100000000
  const repository = s.createPreferencesPlaylistRepository({
    legacy: { load: async () => ({ version: 2, revision: 1, savedAt: '2026-12-01T11:20:00Z', data: structuredClone(seed) }) },
    database: api, now
  })
  const playlists = new s.CorePlaylistService({
    runtime: { repository, now, newId: () => 'export-ref', clone: structuredClone,
      notify() { /* Export feedback belongs to the renderer. */ },
      identity: s.createLogicalTrackModel(() => undefined), versions: { ensure() { /* No version overrides in this fixture. */ }, revision: () => 0 } },
    database: api, preferencesTrackStates: async input => db.preferencesTrackStates(input),
    versions: { getRevision: () => 0, snapshot: () => ({ version: 1, tracks: { versions: [], families: [] } }) },
    changed() { /* Export does not mutate membership. */ }
  })
  await playlists.initialize()
  return {
    seq: 1, playlistRevision: () => playlists.getRevision(),
    handlesHost: () => false, handles: name => name.startsWith('playlists.'),
    async command(name, query) {
      switch (name) {
        case 'playlists.state': return playlists.state()
        case 'playlists.catalog': return playlists.catalog(query.offset, query.limit, query.revision)
        case 'playlists.collection': return playlists.collection(query)
        case 'playlists.members': return playlists.members(query)
        case 'playlists.membership': return playlists.membership(query.id, query.revision, query.ids)
        case 'playlists.favorites': return playlists.favorites(query.revision, query.tracks)
        case 'playlists.view': return playlists.view(query)
        case 'playlists.export': return playlists.exportDocument(query.id, query.revision, query.format)
        default: throw Error(name)
      }
    },
    async exercise({ win, js, wait, sleep, file }) {
      const devtools = win.webContents.debugger
      devtools.attach('1.3')
      const click = async selector => {
        const pos = await js(`(()=>{const e=document.querySelector(${JSON.stringify(selector)});if(!e)throw Error('missing '+${JSON.stringify(selector)});e.scrollIntoView({block:'nearest'});const r=e.getBoundingClientRect();const x=r.x+r.width/2,y=r.y+r.height/2;if(!e.contains(document.elementFromPoint(x,y)))throw Error('obstructed '+${JSON.stringify(selector)});return {x,y}})()`)
        for (const type of ['mouseMoved', 'mousePressed', 'mouseReleased'])
          await devtools.sendCommand('Input.dispatchMouseEvent', { type, ...pos, button: type === 'mouseMoved' ? 'none' : 'left', clickCount: type === 'mouseMoved' ? 0 : 1 })
        await sleep(180)
      }
      // Reach the shelf even if its slide-out navigation is occluded in the
      // hidden host; the card and export buttons use verified pointer hits.
      await js("(()=>{const e=document.querySelector('.menu-btn');if(e.getAttribute('aria-expanded')!=='true')e.click()})()")
      const library = '.side-menu button[title="音乐库"]'
      await wait('document.querySelector(' + JSON.stringify(library) + ') && document.querySelector(".menu-btn").getAttribute("aria-expanded") === "true"')
      await js(`(()=>{const e=document.querySelector(${JSON.stringify(library)});if(e.getAttribute('aria-expanded')!=='true')e.click()})()`)
      const shelf = '.side-menu [data-page-id="playlists"]'
      await wait('document.querySelector(' + JSON.stringify(shelf) + ')')
      await js('document.querySelector(' + JSON.stringify(shelf) + ').click()')
      const card = '[aria-label="打开' + fixture.name + '"]'
      await wait('document.querySelector(' + JSON.stringify(card) + ')')
      await click(card)
      const select = '.playlist-export-format select', trigger = '.playlist-export-controls > button'
      await wait('document.querySelectorAll(".track-row").length === 4 && document.querySelector(".playlist-export-controls > button")')
      assert.equal(await js('document.querySelector(' + JSON.stringify(select) + ').value'), 'm3u8')
      const options = await js('[...document.querySelector(' + JSON.stringify(select) + ').options].map(e=>e.value)')
      assert.deepEqual(options, ['m3u', 'm3u8', 'pls'])
      const observePage = () => js(`(() => {
        const selectors = ['.song-list', '.song-list-header', '.header-left', '.header-right',
          '.playlist-lifecycle-actions', '.search-box', '.view-stats', '.track-table thead', '.track-row']
        return Object.fromEntries(selectors.map(selector => {
          const element = document.querySelector(selector)
          if (!element) return [selector, null]
          const { x, y, width, height } = element.getBoundingClientRect()
          const { display, flex, flexWrap } = getComputedStyle(element)
          return [selector, { rect: [x, y, width, height], display, flex, flexWrap, text: element.innerText }]
        }))
      })()`)
      const states = []
      let page
      for (const format of ['m3u8', 'm3u', 'pls']) {
        const expected = fixture.files[format]
        if (format !== 'm3u8') {
          await js(`(()=>{const e=document.querySelector(${JSON.stringify(select)});e.value=${JSON.stringify(format)};e.dispatchEvent(new Event('change',{bubbles:true}))})()`)
          await sleep(100)
        }
        const download = new Promise((resolve, reject) => {
          const timeout = setTimeout(() => reject(Error('no download for ' + format)), 10000)
          win.webContents.session.once('will-download', (_event, item) => {
            const suggested = item.getFilename()
            item.setSavePath(file(expected.name))
            item.once('done', (_done, state) => {
              clearTimeout(timeout)
              if (state !== 'completed') reject(Error(format + ' download state: ' + state))
              else resolve(suggested)
            })
          })
        })
        const [, suggested] = await Promise.all([click(trigger), download])
        const data = fs.readFileSync(file(expected.name))
        assert.equal(suggested, expected.name)
        assert.equal(data.toString('utf8'), expected.contents)
        const status = '已导出 ' + format.toUpperCase() + ' 歌单'
        await wait('document.querySelector(".repair-status")?.textContent.trim() === ' + JSON.stringify(status))
        if (format === 'm3u8') page = await observePage()
        assert(!win.isVisible() && !win.isFocused())
        fs.writeFileSync(file('manual-export-' + format + '-saved.png'), (await win.webContents.capturePage()).toPNG())
        states.push({ format, suggested, bytes: data.length, status })
      }
      fs.writeFileSync(file('result.json'), JSON.stringify({ completed: true, hidden: true, options, states, page }, null, 2))
    }
  }
}
