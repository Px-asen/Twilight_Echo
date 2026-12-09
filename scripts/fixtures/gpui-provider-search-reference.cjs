'use strict'
// The original, unmodified Electron renderer receives the same four licensed/synthetic
// recording identities as the GPUI fixture. This host measures presentation, not cloud access.
const fs = require('node:fs')
const assert = require('node:assert/strict')
exports.open = ({ db, s, snap }) => {
  const rows = JSON.parse(
    fs.readFileSync(require('node:path').join(__dirname, 'provider-inputs.json'), 'utf8')
  )
  const registry = rows.map((row) => row.registration)
  const tracks = Object.fromEntries(rows.map((row) => [row.registration.id, row.track]))
  const searched = []
  const positions = new Map()
  let selected,
    sequence = 1
  function submit(q) {
    if (q.kind === 'begin') {
      const id = require('node:crypto').randomUUID()
      positions.set(id, q.selectedIndex)
      return db.buildLibraryQueue({
        kind: 'begin',
        id,
        order: 'original',
        contentRevision: db.getContentRevision()
      })
    }
    if (q.kind === 'append')
      return db.buildLibraryQueue({
        ...q,
        items: q.items.map((item) => {
          assert.equal(item.kind, 'provider')
          return {
            id: item.track.id,
            snapshot: { ...item.track, fileName: item.track.id, filePath: '', lyrics: null }
          }
        })
      })
    if (q.kind === 'commit') {
      const result = db.buildLibraryQueue({ ...q, selectedIndex: positions.get(q.id) })
      const queue = result.queue,
        entry = db.readLibraryQueue(queue.id, queue.index, 1).items[0]
      selected = {
        queue,
        id: entry.track?.id ?? entry.trackId ?? entry.id,
        occurrence: entry.occurrenceId
      }
      positions.delete(q.id)
      return result
    }
    return db.buildLibraryQueue(q)
  }
  return {
    handles: (n) =>
      [
        'providers.list',
        'providers.call',
        'search.songs',
        'playlists.favorites',
        'queue.submit'
      ].includes(n),
    read(n, p) {
      if (n === 'queue.submit') return submit(p)
      if (n === 'playlists.favorites') return { revision: 0, contains: p.items.map(() => false) }
      if (n === 'providers.list') return registry
      if (n === 'search.songs') return { items: [], logicalItems: [], total: 0, hasMore: false }
      if (p.method !== 'searchSongs') return { items: [], total: 0 }
      const [q] = p.args
      const track = tracks[p.providerId]
      searched.push([p.providerId, q])
      return q === '月光' ? { items: [track], total: 1 } : { items: [], total: 0 }
    },
    async exercise({ js, win, wait, sleep, file }) {
      await js("document.querySelector('.menu-btn')?.click()")
      await wait("!!document.querySelector('[data-page-id=search]')")
      await js("document.querySelector('[data-page-id=search]').click()")
      await wait("!!document.querySelector('.streaming-search-input input')")
      await js(
        "document.querySelector('.menu-btn')?.getAttribute('aria-expanded')==='true' && document.querySelector('.menu-btn').click()"
      )
      const states = {}
      for (const {
        registration: { id: provider, name: label },
        track: { id, title }
      } of rows) {
        await js("document.querySelector('.search-source-trigger').click()")
        const choice = `Array.from(document.querySelectorAll('.search-source-option')).find(e=>e.textContent.includes(${JSON.stringify(label)}))`
        await wait('!!' + choice)
        await js(choice + ".dispatchEvent(new MouseEvent('mousedown',{bubbles:true}))")
        await js(
          "(()=>{const i=document.querySelector('.streaming-search-input input');i.value='月光';i.dispatchEvent(new Event('input',{bubbles:true}));i.blur()})()"
        )
        const selector = '[data-te-track-id="' + id + '"]'
        await wait('!!document.querySelector(' + JSON.stringify(selector) + ')', 15000)
        assert(searched.some(([k, q]) => k === provider && q === '月光'))
        await sleep(450)
        assert(!win.isVisible() && !win.isFocused())
        const state = await js(
          `(()=>{const row=document.querySelector(${JSON.stringify(selector)});return {provider:document.querySelector('.search-source-trigger').textContent.trim(),id:row.dataset.teTrackId,title:row.getAttribute('aria-label'),text:row.innerText,rowBounds:row.getBoundingClientRect().toJSON(),shadow:getComputedStyle(row.closest('.track-table-wrapper')).boxShadow,toast:document.body.innerText.includes('读取收藏状态失败')}})()`
        )
        assert(state.title.includes(title))
        assert.equal(state.toast, false)
        fs.writeFileSync(
          file(provider + '-result.png'),
          (await win.webContents.capturePage()).toPNG()
        )
        selected = null
        await js(
          `document.querySelector(${JSON.stringify(selector)}).dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',bubbles:true}))`
        )
        for (let i = 0; i < 100 && !selected; i++) await sleep(30)
        assert.equal(
          selected?.id,
          id,
          'Original renderer queued a different recording: ' + JSON.stringify(selected)
        )
        const wire = snap()
        const projection = {
          ...wire,
          sequence: sequence++,
          track: s.projectCoreTrack(tracks[provider], selected.occurrence),
          queue: { ...wire.queue, ...selected.queue, occurrenceId: selected.occurrence },
          playback: {
            ...wire.playback,
            state: 'paused',
            duration: tracks[provider].duration,
            durationSeconds: tracks[provider].duration
          }
        }
        await js(`window.compactFixture.publish(${JSON.stringify(projection)})`)
        await wait(
          'document.querySelector(' +
            JSON.stringify(selector) +
            ')?.classList.contains("track-playing")'
        )
        await sleep(350)
        fs.writeFileSync(
          file(provider + '-selected.png'),
          (await win.webContents.capturePage()).toPNG()
        )
        state.playing = await js(
          `(()=>{const row=document.querySelector(${JSON.stringify(selector)});return {bounds:row.getBoundingClientRect().toJSON(),background:getComputedStyle(row).background,activeToken:getComputedStyle(row).getPropertyValue('--te-active-bg').trim(),titleColor:getComputedStyle(row.querySelector('.track-title')).color,notice:document.body.innerText.includes('已开始播放'),text:row.innerText}})()`
        )
        state.queued = selected.id
        states[provider] = state
        await js(
          `window.compactFixture.publish(${JSON.stringify({ ...wire, sequence: sequence++ })})`
        )
      }
      fs.writeFileSync(file('provider-reference.json'), JSON.stringify(states, null, 2))
    }
  }
}
