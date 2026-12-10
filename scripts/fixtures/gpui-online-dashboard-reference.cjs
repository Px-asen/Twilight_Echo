'use strict'
// Original OnlineDashboard, useOnlineHome and the provider fixture's authored methods.
// The temporary shell records reads; audio playback is exercised separately by native Bridge PCM.
const fs = require('node:fs'),
  assert = require('node:assert/strict')
exports.open = async (db) => {
  let plugin
  await (
    await import('./dashboard-provider.mjs')
  ).activate({
    twilight: {
      providers: {
        register: async (p) => {
          plugin = p
        }
      }
    }
  })
  const calls = [],
    commits = [],
    selected = new Map(),
    queueErrors = []
  // Adapt the original renderer upload to the original library database's private queue builder.
  // No foreground audio or user's library is attached to this test host.
  const queueSubmit = (p) => {
    if (p.kind === 'begin') {
      const id = require('node:crypto').randomUUID()
      selected.set(id, p.selectedIndex)
      return db.buildLibraryQueue({
        kind: 'begin',
        id,
        order: 'original',
        contentRevision: db.getContentRevision()
      })
    }
    if (p.kind === 'append') {
      const items = p.items.map((item) => {
        assert.equal(item.kind, 'provider')
        const t = item.track
        return { id: t.id, snapshot: { ...t, fileName: t.id + '.wav', filePath: '', lyrics: null } }
      })
      return db.buildLibraryQueue({ ...p, items })
    }
    if (p.kind === 'commit') {
      const result = db.buildLibraryQueue({ ...p, selectedIndex: selected.get(p.id) })
      const q = result.queue,
        ids = []
      for (let i = 0; i < q.total; i += 100) {
        ids.push(
          ...db.readLibraryQueue(q.id, i, 100).items.map((x) => x.track?.id ?? x.trackId ?? x.id)
        )
      }
      commits.push({ total: q.total, index: q.index, selected: ids[q.index], ids })
      selected.delete(p.id)
      return result
    }
    return db.buildLibraryQueue(p)
  }
  const registry = [
    {
      id: plugin.id,
      name: plugin.name,
      capabilities: plugin.capabilities,
      ui: plugin.ui,
      supportedMethods: Object.keys(plugin).filter((k) => typeof plugin[k] === 'function')
    }
  ]
  return {
    handles: (n) => ['providers.list', 'providers.call', 'queue.submit'].includes(n),
    async read(n, p) {
      if (n === 'queue.submit') {
        try {
          return queueSubmit(p)
        } catch (e) {
          queueErrors.push([p.kind, e.message])
          throw e
        }
      }
      if (n === 'providers.list') return registry
      assert.equal(p.providerId, plugin.id)
      calls.push(p.method)
      return plugin[p.method](...(p.args || []))
    },
    async exercise({ js, win, wait, sleep, file }) {
      const state = () =>
        js(
          `(()=>({title:document.querySelector('.online-hero h2').textContent, songs:Array.from(document.querySelectorAll('.online-recommendations [data-te-track-id]'),e=>e.dataset.teTrackId),lists:Array.from(document.querySelectorAll('.online-playlists .online-playlist strong'),e=>e.textContent),provider:document.querySelector('.online-source-picker select').value,scroll:document.querySelector('.online-home').scrollTop}))()`
        )
      const shot = async (key) => {
        await sleep(350)
        assert(!win.isVisible() && !win.isFocused())
        fs.writeFileSync(file(key + '.png'), (await win.webContents.capturePage()).toPNG())
        return state()
      }
      await wait(
        "document.querySelectorAll('.online-playlists .online-playlist').length===6 && document.querySelectorAll('.online-recommendations [data-te-track-id]').length===6",
        42000
      )
      const initial = await shot('online-top')
      await js("document.querySelector('.online-source-heading').scrollIntoView({block:'start'})")
      const shelf = await shot('online-shelves')
      await js("document.querySelector('[aria-label=刷新在线推荐]').click()")
      await wait("!document.querySelector('.online-discovery').matches('[aria-busy=true]')")
      const refreshed = await shot('online-refresh')
      assert.equal(initial.provider, 'meridian')
      assert.equal(initial.songs.length, 6)
      assert.equal(initial.lists.length, 6)
      assert.notDeepEqual(initial.songs, refreshed.songs)
      const submitted = async (selector, count) => {
        await js(
          `document.querySelectorAll(${JSON.stringify(selector)})[${count === 1 ? 5 : 0}].click()`
        )
        for (let i = 0; i < 80 && commits.length < count; i++) await sleep(50)
        assert.equal(
          commits.length,
          count,
          JSON.stringify({
            queueErrors,
            calls,
            text: await js("document.querySelector('.online-notice')?.textContent")
          })
        )
      }
      await submitted('.online-recommendations [data-te-track-id]', 1)
      assert.deepEqual(
        [commits[0].total, commits[0].index, commits[0].selected],
        [12, 5, refreshed.songs[5]]
      )
      await submitted('.online-playlists .online-playlist', 2)
      assert.deepEqual([commits[1].total, commits[1].index], [211, 0])
      fs.writeFileSync(
        file('online-reference.json'),
        JSON.stringify({ initial, shelf, refreshed, calls, commits }, null, 2)
      )
    }
  }
}
