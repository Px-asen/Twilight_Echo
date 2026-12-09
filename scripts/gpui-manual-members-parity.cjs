'use strict'
// Actual manual/mixed playlist UI; disposable native DB is read-only for verifying membership and occurrence identity.
const fs = require('node:fs'),
  path = require('node:path'),
  assert = require('node:assert/strict')
const { execFileSync } = require('node:child_process'),
  { DatabaseSync } = require('node:sqlite'),
  { evaluate } = require('./theme-visual-regression.cjs')
const id = 'pl_harbor_manual',
  related = 'pl_harbor_reference',
  remote = 'meridian:edition-7'
exports.prepare = ({ root, output, referenceProfile, nativeProfile }) => {
  const states = {}
  for (const name of fs.readdirSync(path.join(root, 'resources/plugins'))) {
    const file = path.join(root, 'resources/plugins', name, 'plugin.json')
    if (fs.existsSync(file))
      states[JSON.parse(fs.readFileSync(file)).id] = {
        enabled: false,
        source: 'bundled',
        activeVersion: '1.0.0',
        installedAt: '2026-10-01T00:00:00Z',
        updatedAt: '2026-10-01T00:00:00Z'
      }
  }
  for (const [f, data] of [
    [path.join(referenceProfile, 'plugin-state.json'), states],
    [
      path.join(nativeProfile, 'data/plugin-data/plugin-states.json'),
      { version: 1, plugins: states }
    ]
  ]) {
    fs.mkdirSync(path.dirname(f), { recursive: true })
    fs.writeFileSync(f, JSON.stringify(data))
  }
  const source = {
    id: remote,
    source: 'meridian',
    filePath: remote,
    fileName: 'Alternate edition',
    title: 'Alternate edition',
    artist: 'Harbor Ensemble',
    album: 'Editions',
    duration: 91,
    size: 0,
    cover: null,
    lyrics: null
  }
  const doc = {
    version: 2,
    revision: 3,
    data: [
      [id, 'Harbor edits', [remote, 'visual-search:0', 'visual-search:1']],
      [related, 'Harbor companion', [remote]]
    ].map(([id, name, trackIds]) => ({
      id,
      name,
      trackIds,
      trackSnapshots: { [remote]: source },
      createdAt: '2026-10-01T00:00:00Z'
    }))
  }
  for (const base of [referenceProfile, path.join(output, 'fixture-legacy')]) {
    fs.mkdirSync(base, { recursive: true })
    fs.writeFileSync(path.join(base, 'playlists.json'), JSON.stringify(doc))
  }
}
exports.check = async ({
  output,
  cdp,
  until,
  capture,
  captureOne,
  referenceWindow: sw,
  candidateWindow: nw,
  readCandidateState: ui,
  nativeProfile,
  env
}) => {
  const ref = (e) => evaluate(cdp, e),
    sleep = (ms) => new Promise((r) => setTimeout(r, ms)),
    z = nw.dpi / 96
  const input = (cmd, ...args) =>
    execFileSync(capture, [cmd, String(nw.hwnd), String(nw.pid), ...args.map(String)], {
      env,
      windowsHide: true,
      timeout: 8000
    })
  const hit = async (id, cmd = '--client-click') => {
    const r = await until(
      () => ui()?.elements?.[id]?.find((r) => r[2] > 0 && r[3] > 0),
      'available ' + id,
      9000
    )
    input(cmd, Math.round((r[0] + r[2] * 0.5) * z), Math.round((r[1] + r[3] / 2) * z))
  }
  const act = (sel, text) =>
    until(
      () =>
        ref(
          `(()=>{const a=[...document.querySelectorAll(${JSON.stringify(sel)})].find(x=>${text ? 'x.textContent.trim()===' + JSON.stringify(text) : 'true'});if(!a)return false;a.click();return true})()`
        ),
      text || sel,
      10000
    )
  const pair = async (tag) => {
    await sleep(380)
    captureOne(sw, 'electron-manual-' + tag)
    captureOne(nw, 'gpui-manual-' + tag)
  }
  const db = new DatabaseSync(path.join(nativeProfile, 'data', 'twilight.sqlite'), {
    readOnly: true
  })
  const records = () =>
    db
      .prepare(
        'SELECT playlist_id,entry_id,track_id FROM playlist_items WHERE playlist_id IN (?,?) ORDER BY playlist_id,position'
      )
      .all(id, related)
  try {
    await ref(
      "document.querySelector('dialog.metadata-setup[open] button')?.click();if(document.querySelector('.menu-btn')?.getAttribute('aria-expanded')==='false')document.querySelector('.menu-btn').click();true"
    )
    if (ui()?.elements?.['consent-decline']) await hit('consent-decline')
    await act('[data-page-id=playlists]')
    if (!ui().menuOpen) await hit('tb-menu')
    if (!ui().expandedGroups?.includes('local-library')) await hit('nav-group-local-library')
    await hit('nav-child-playlists')
    if (ui().menuOpen) await hit('tb-menu')
    await ref(
      "if(document.querySelector('.menu-btn')?.getAttribute('aria-expanded')==='true')document.querySelector('.menu-btn').click();true"
    )
    await until(
      () =>
        ref(
          "[...document.querySelectorAll('.playlist-card')].find(e=>e.querySelector('.card-copy strong')?.textContent==='Harbor edits')?.click()===undefined && !!document.querySelector('.song-list')"
        ),
      'open reference manual'
    )
    await hit('pl-card-' + id)
    await until(
      () => ui()?.playlistView?.id === id && ui()?.playlistView?.count === 3,
      'three occurrences'
    )
    const sourceRows = () =>
      ref("[...document.querySelectorAll('.track-table .track-row')].map(e=>e.innerText)")
    await until(
      async () => (await sourceRows()).some((s) => s.includes('Alternate edition')),
      'remote snapshot in source manual playlist'
    )
    const before = records(),
      index = before.filter((r) => r.playlist_id === id).findIndex((r) => r.track_id === remote)
    assert.notEqual(index, -1)
    await pair('detail')
    await ref(
      "(()=>{const e=[...document.querySelectorAll('.track-table .track-row')].find(e=>e.innerText.includes('Alternate edition'));const r=e.getBoundingClientRect();e.dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,clientX:r.left+140,clientY:r.top+12}));return true})()"
    )
    await hit('sl-row-' + index, '--client-right-click')
    await act('.menu-item', '选择播放来源')
    // for the provider-only row: append, next, copy, favorite, then choose playback source.
    await hit('library-context-item-4')
    await until(
      () => ui()?.elements?.['import-source-search-input']?.length,
      'native source picker'
    )
    await pair('source-picker')
    await ref(
      "(()=>{const i=document.querySelector('.source-picker input');i.value='Night Crossing';i.dispatchEvent(new Event('input',{bubbles:true}));return true})()"
    )
    await hit('import-source-search-input')
    input('--key', 'end')
    for (const _ of 'Alternate edition Harbor Ensemble') input('--key', 'backspace')
    input('--text', 'Night Crossing')
    await act('.source-picker .search-row button')
    await hit('import-source-search')
    await until(
      () =>
        ref(
          "[...document.querySelectorAll('.source-picker .results li')].some(e=>e.innerText.includes('Night Crossing'))"
        ),
      'real source search result'
    )
    await until(
      () => ui()?.elements?.['import-source-use-0']?.length,
      'native source search result'
    )
    await pair('search')
    await act('.source-picker .results li button', '使用')
    await hit('import-source-use-0')
    const both = await until(
      () => {
        const r = records()
        return r.filter((x) => x.track_id === 'visual-search:2').length === 2 && r
      },
      'updated same track reference in two saved playlists',
      12000
    )
    for (const original of before.filter((v) => v.track_id === remote))
      assert.ok(
        both.find(
          (v) =>
            v.playlist_id === original.playlist_id &&
            v.entry_id === original.entry_id &&
            v.track_id === 'visual-search:2'
        ),
        'selected replacement retained occurrence'
      )
    await until(
      async () => (await sourceRows()).some((s) => s.includes('Night Crossing')),
      'source replacement committed'
    )
    fs.writeFileSync(
      path.join(output, 'manual-members-scenarios.json'),
      JSON.stringify(
        {
          source: 'fixture',
          originalVisibleRows: 3,
          replacedPlaylists: 2,
          originalMemberIdsRetained: true,
          matchedLocalTrack: 'Night Crossing'
        },
        null,
        2
      )
    )
  } catch (e) {
    fs.writeFileSync(
      path.join(output, 'manual-members-failure.json'),
      JSON.stringify(
        {
          e: String(e),
          rows: records(),
          view: ui()?.playlistView,
          elements: Object.keys(ui()?.elements || {}).filter((k) =>
            /source|context|sl-row|playlist-sort/.test(k)
          )
        },
        null,
        2
      )
    )
    throw e
  } finally {
    db.close()
  }
}
