'use strict'
const fs = require('node:fs'),
  assert = require('node:assert/strict')

exports.create = async ({ s, tracks, db, queue, playback, snap, window }) => {
  const trace = [],
    initial = db.createLibraryQueue({ sort: 'title', direction: 'asc' }, 'a1')
  const assignQueue = (result) => {
    const q = result.queue ?? result
    Object.assign(queue, q, { occurrenceId: q.selectedEntryId })
  }
  assignQueue(initial)
  const entries = () =>
    db
      .readLibraryQueue(queue.id, 0, 200)
      .items.map((row) => ({
        entryId: row.queueEntryId,
        trackId: row.track.id,
        title: row.track.title,
        artist: row.track.artist
      }))
  const original = entries().find((row) => row.trackId === 'a2').entryId
  let revision = 1,
    id = 0,
    failCreate = true
  let document = [
    { id: 'queue-selection', name: 'Queue selection', trackIds: [], createdAt: '2026-11-25' },
    { id: 'retry-playlist', name: 'Retry playlist', trackIds: ['a2'], createdAt: '2026-11-25' }
  ]
  const envelope = () => ({
    version: 2,
    revision,
    savedAt: '2026-11-25',
    data: structuredClone(document)
  })
  const host = { seq: 1, playlistRevision: () => playlists.getRevision() }
  let delayedSave = null
  const publish = async () => {
    host.seq++
    const win = window()
    if (win && !win.isDestroyed())
      await win.webContents.executeJavaScript(
        'window.compactFixture.publish(' + JSON.stringify(snap()) + ')'
      )
  }
  const playlists = new s.CorePlaylistService({
    runtime: {
      now: () => 1795564800000,
      newId: () => 'new-playlist-' + ++id,
      clone: structuredClone,
      notify() {
        // Toast presentation stays in the original renderer.
      },
      identity: s.createLogicalTrackModel(() => undefined),
      versions: {
        ensure() {
          // All fixture tracks are single-version local recordings.
        },
        revision: () => 0
      },
      repository: {
        load: async () => envelope(),
        save: async (next, expected) => {
          assert.equal(expected, revision)
          document = structuredClone(next)
          revision++
          return envelope()
        }
      }
    },
    database: Object.fromEntries(
      [
        'lookupTracksByPaths',
        'getTracksByIds',
        'getMetadata',
        'queryTracks',
        'queryCollections',
        'syncPlaylistView'
      ].map((name) => [name, async (...args) => db[name](...args)])
    ),
    versions: {
      getRevision: () => 0,
      snapshot: () => ({ version: 1, revision: 0, recordings: [], releases: [], sources: [] })
    },
    changed() {
      // command() publishes the actual updated snapshot after the mutation.
    }
  })
  await playlists.initialize()
  Object.assign(host, {
    inspect: () => ({ entries: entries(), playlists: structuredClone(document), trace }),
    holdNextSave(fail = false) {
      assert.equal(delayedSave, null)
      let release
      const promise = new Promise((resolve) => { release = resolve })
      const gate = { entered: false, fail, promise, release }
      delayedSave = gate
      return gate
    },
    handles: (name) =>
      name.startsWith('queue.') ||
      [
        'playlists.state',
        'playlists.catalog',
        'playlists.membership',
        'playlists.edit',
        'playlists.addQueueEntries',
        'playlists.saveQueue'
      ].includes(name),
    async command(name, p) {
      if (name === 'queue.page') {
        const page = db.readLibraryQueue(p.id, p.offset, p.limit, { expectedRevision: p.revision })
        return {
          ...page,
          id: queue.id,
          items: page.items.map((row) => ({
            ...row,
            occurrenceId: row.queueEntryId,
            track: row.track && s.projectCoreTrack(row.track, row.queueEntryId)
          }))
        }
      }
      if (name === 'playlists.state') return playlists.state()
      if (name === 'playlists.catalog') return playlists.catalog(p.offset, p.limit, p.revision)
      if (name === 'playlists.membership') return playlists.membership(p.id, p.revision, p.ids)
      let result
      if (name === 'queue.insert') {
        const items = p.items.map((item) => {
          assert.equal(item.kind, 'occurrence')
          const page = db.readLibraryQueue(item.queueId, 0, 1, {
            expectedRevision: item.revision,
            occurrenceId: item.occurrenceId
          })
          assert(page.items[0]?.track)
          return { id: page.items[0].track.id }
        })
        result = db.insertCorePlaybackQueue(p.id, p.revision, {
          kind: 'insert',
          items,
          afterEntryId: p.afterEntryId,
          beforeEntryId: p.beforeEntryId
        })
        assignQueue(result)
      } else if (name === 'queue.edit') {
        result = db.editLibraryQueue(p.id, p.revision, p.edit)
        assignQueue(result)
      } else if (name === 'playlists.edit') {
        if (p.edit.kind === 'create' && failCreate) {
          failCreate = false
          trace.push({
            command: name,
            payload: p,
            error: '创建失败，请重试',
            entries: entries(),
            playlists: document
          })
          throw Error('创建失败，请重试')
        }
        result = await playlists.edit(p.revision, p.edit)
      } else if (name === 'playlists.saveQueue') {
        const gate = delayedSave
        let failure
        try {
          result = await playlists.saveTrackPages(p.name, p.revision, async (append) => {
            let count = 0, libraryRevision
            for (let offset = 0; ; offset += 200) {
              const page = db.readLibraryQueue(p.queue.id, offset, 200, { expectedRevision: p.queue.revision })
              libraryRevision ??= page.libraryRevision
              assert.equal(page.libraryRevision, libraryRevision)
              const tracks = page.items.flatMap((item) => item.track ? [s.libraryQueueTrack(item.track, item.queueEntryId)] : [])
              count += tracks.length
              await append(tracks)
              if (offset + 200 >= page.total) break
            }
            if (!count) throw Error('队列中没有可保存的歌曲')
            const current = db.readLibraryQueue(p.queue.id, 0, 1, { expectedRevision: p.queue.revision })
            assert.equal(current.libraryRevision, libraryRevision)
            if (gate?.fail) throw Error('delayed save failure')
          })
        } catch (error) { failure = error }
        if (gate) {
          gate.entered = true
          await gate.promise
          delayedSave = null
        }
        if (failure) throw failure
      } else if (name === 'playlists.addQueueEntries') {
        const additions = p.occurrenceIds.map((occurrenceId) => {
          const page = db.readLibraryQueue(p.queue.id, 0, 1, {
            expectedRevision: p.queue.revision,
            occurrenceId
          })
          assert(page.items[0]?.track)
          return s.libraryQueueTrack(page.items[0].track, occurrenceId)
        })
        result = await playlists.edit(p.revision, { kind: 'add', id: p.id, tracks: additions })
      } else throw Error('unexpected queue command: ' + name)
      await publish()
      trace.push({
        command: name,
        payload: p,
        result,
        entries: entries(),
        playlists: structuredClone(document),
        current: queue.occurrenceId,
        playing: playback.state === 'playing'
      })
      return result
    },
    async exercise({ win, js, wait, sleep, file }) {
      win.webContents.debugger.attach('1.3')
      const click = async (selector) => {
        const bounds = await js(
          `(()=>{const e=document.querySelector(${JSON.stringify(selector)});if(!e)throw Error(${JSON.stringify(selector)});e.scrollIntoView({block:'nearest'});const b=e.getBoundingClientRect();return{x:b.x+b.width/2,y:b.y+b.height/2}})()`
        )
        for (const type of ['mouseMoved', 'mousePressed', 'mouseReleased'])
          await win.webContents.debugger.sendCommand('Input.dispatchMouseEvent', {
            type,
            ...bounds,
            button: type === 'mouseMoved' ? 'none' : 'left',
            clickCount: type === 'mouseMoved' ? 0 : 1
          })
        await sleep(350)
      }
      const key = async (key, code, vk, modifiers = 0) => {
        for (const type of ['keyDown', 'keyUp'])
          await win.webContents.debugger.sendCommand('Input.dispatchKeyEvent', {
            type,
            key,
            code,
            windowsVirtualKeyCode: vk,
            modifiers
          })
        await sleep(350)
      }
      const row = () =>
        `.library-queue-row[data-queue-index="${entries().findIndex((e) => e.entryId === original)}"]`
      const disabled = (selector) =>
        wait(`document.querySelector(${JSON.stringify(selector)})?.disabled`)
      const shot = async (name) => {
        await sleep(300)
        assert(!win.isVisible() && !win.isFocused())
        const ui = await js(
          `(()=>{const styles={};for(const [name,selector]of Object.entries({drawer:'.library-queue-drawer',row:'.library-queue-row',rowActions:'.library-queue-row-actions',dialog:'.queue-playlist-dialog',title:'.queue-playlist-dialog h3',target:'.queue-playlist-target',section:'.queue-playlist-section h4',item:'.queue-playlist-item',strong:'.queue-playlist-item strong',description:'.queue-playlist-item small',create:'.queue-playlist-create',inputShell:'.queue-playlist-name-input',input:'#queue-playlist-new-name',actions:'.queue-playlist-create-actions',submit:'.queue-playlist-create-actions .primary',close:'.queue-playlist-actions button',error:'.queue-playlist-error'})){styles[name]=[...document.querySelectorAll(selector)].map(e=>{const s=getComputedStyle(e);return{text:e.innerText,bounds:e.getBoundingClientRect().toJSON(),font:s.font,fontFamily:s.fontFamily,fontSize:s.fontSize,fontWeight:s.fontWeight,lineHeight:s.lineHeight,padding:s.padding,gap:s.gap,borderRadius:s.borderRadius,disabled:e.disabled}})}return{styles,text:document.body.innerText,diagnostics:window.shellDiagnostics()}})()`
        )
        fs.writeFileSync(
          file(name + '.json'),
          JSON.stringify(
            {
              ...ui,
              entries: entries(),
              playlists: document,
              trace,
              hidden: true,
              currentTrack: tracks[queue.index]?.id ?? null,
              playing: playback.state === 'playing'
            },
            null,
            2
          )
        )
        fs.writeFileSync(file(name + '.png'), (await win.webContents.capturePage()).toPNG())
      }
      await click('.player-bar-shell [aria-label="播放列表"]')
      await wait('document.querySelectorAll(".library-queue-row").length>=4')
      await shot('queue-initial')
      await click(row() + ' button[title="下一首播放"]')
      assert.equal(entries().length, 13)
      assert.equal(entries()[1].trackId, 'a2')
      assert.notEqual(entries()[1].entryId, original)
      await wait(
        'document.querySelector(".library-queue-row")?.getAttribute("aria-setsize")==="13"'
      )
      await shot('queue-next')
      await click(row() + ' button[title="添加到队尾"]')
      await shot('queue-tail')
      assert.equal(entries().length, 14)
      assert.equal(entries().at(-1).trackId, 'a2')
      assert.notEqual(entries().at(-1).entryId, original)
      await js(
        `document.querySelector(${JSON.stringify(row() + ' button[title="添加到队尾"]')}).focus()`
      )
      await key('ArrowUp', 'ArrowUp', 38, 1)
      assert.equal(entries()[1].entryId, original)
      const from = row(),
        to = `.library-queue-row[data-queue-index="${entries().findIndex((e) => e.trackId === 'a4')}"]`
      await js(
        `(()=>{const from=document.querySelector(${JSON.stringify(from)}),to=document.querySelector(${JSON.stringify(to)}),data=new DataTransfer();from.dispatchEvent(new DragEvent('dragstart',{bubbles:true,dataTransfer:data}));to.dispatchEvent(new DragEvent('dragover',{bubbles:true,cancelable:true,dataTransfer:data}));to.dispatchEvent(new DragEvent('drop',{bubbles:true,cancelable:true,dataTransfer:data}));from.dispatchEvent(new DragEvent('dragend',{bubbles:true,dataTransfer:data}));})()`
      )
      await sleep(400)
      assert.deepEqual(
        entries()
          .slice(0, 5)
          .map((e) => e.trackId),
        ['a1', 'a2', 'a3', 'a2', 'a4']
      )
      assert.equal(entries()[3].entryId, original)
      const hover = await js(`(()=>{const e=document.querySelector(${JSON.stringify(row()+' button[title="添加到歌单"]')}),b=e.getBoundingClientRect();return{x:b.x+b.width/2,y:b.y+b.height/2}})()`)
      await win.webContents.debugger.sendCommand('Input.dispatchMouseEvent', {type:'mouseMoved',...hover,button:'none'})
      await shot('queue-reordered')
      await click(row() + ' button[title="添加到歌单"]')
      await disabled('[aria-label="添加到歌单 Retry playlist"]')
      await shot('queue-picker')
      assert(
        await js(
          'document.querySelector(".queue-playlist-target").textContent.includes("02 · Tide · Mira Chen")'
        )
      )
      await click('[aria-label="添加到歌单 Queue selection"]')
      await wait('!document.querySelector(".queue-playlist-dialog")')
      assert.deepEqual(document.find((p) => p.id === 'queue-selection').trackIds, ['a2'])
      await shot('queue-added')
      await click(row() + ' button[title="添加到歌单"]')
      await disabled('[aria-label="添加到歌单 Queue selection"]')
      await shot('queue-already-member')
      await click('.queue-playlist-item.create')
      await wait('document.querySelector("#queue-playlist-new-name")')
      await click('#queue-playlist-new-name')
      await win.webContents.debugger.sendCommand('Input.insertText', { text: 'Recovered playlist' })
      await click('.queue-playlist-create-actions button.primary')
      await wait(
        'document.querySelector(".queue-playlist-error")?.textContent.includes("创建失败")'
      )
      await shot('queue-create-error')
      await js('document.querySelector(".queue-playlist-actions").scrollIntoView({block:"nearest"})')
      await shot('queue-create-error-visible')
      assert(!document.some((p) => p.name === 'Recovered playlist'))
      await click('.queue-playlist-create-actions button.primary')
      await wait('!document.querySelector(".queue-playlist-dialog")')
      assert.deepEqual(document.find((p) => p.name === 'Recovered playlist').trackIds, ['a2'])
      await shot('queue-created')
      await click(row() + ' button[title="添加到歌单"]')
      await disabled('[aria-label="添加到歌单 Recovered playlist"]')
      await shot('queue-created-membership')
      assert.equal(playback.state, 'paused')
      assert.equal(tracks[queue.index].id, 'a1')
      fs.writeFileSync(
        file('queue-actions.json'),
        JSON.stringify(
          {
            trace,
            entries: entries(),
            playlists: document,
            current: 'a1',
            playing: false,
            originalA2: original,
            hidden: true,
            backend:
              'original LibraryDatabase and CorePlaylistService; DOM clicks, CDP keys, HTML DragEvents'
          },
          null,
          2
        )
      )
      await click('.queue-playlist-actions button')
      await click('.playlist-tool-danger')
      await wait('!document.querySelector(".library-queue-drawer")')
      assert.equal(entries().length, 0)
      await shot('queue-cleared')
    }
  })
  return host
}
