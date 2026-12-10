'use strict'
const fs = require('node:fs'),
  path = require('node:path'),
  assert = require('node:assert/strict')
const observations = [
  ['a12', 5400, 3, '2026-11-25'],
  ['a3', 4800, 2, '2026-11-23'],
  ['a2', 1800, 9, '2026-10-18'],
  ['a1', 360, 4, '2026-11-25']
]
exports.service = async ({ s, tracks, db, profile }) => {
  const log = [],
    disk = path.join(profile, 'listening.json')
  fs.writeFileSync(disk, JSON.stringify({ days: {}, tracks: {} }))
  const make = async () => {
    const serv = new s.CoreStatisticsService({
      repository: {
        load: async () => JSON.parse(fs.readFileSync(disk, 'utf8')),
        recover: async () => null,
        publish: async () => fs.writeFileSync(disk, JSON.stringify(serv.exportData()))
      },
      resolveLocalTracks: async (ids) =>
        db.queryTracks({ ids, sort: 'playlist', limit: 100 }).tracks,
      now: () => Date.parse('2026-11-25T14:30:00+08:00'),
      timers: { setTimeout, clearTimeout },
      changed: () => {}
    })
    await serv.initialize()
    return serv
  }
  const host = {
    statistics: await make(),
    log,
    prepared: null,
    async seed() {
      await host.statistics.shutdown()
      const v = JSON.parse(fs.readFileSync(disk, 'utf8'))
      for (const [id, sec, plays, day] of observations)
        s.recordListeningSeconds(
          v,
          tracks.find((t) => t.id === id),
          sec,
          Date.parse(day + 'T12:00:00+08:00'),
          plays
        )
      fs.writeFileSync(disk, JSON.stringify(v))
      host.statistics = await make()
    },
    handles: (n) => ['statistics.overview', 'statistics.tracks', 'queue.fromQuery'].includes(n),
    async read(n, p) {
      if (n === 'statistics.overview') return host.statistics.overview()
      if (n === 'statistics.tracks') return host.statistics.projectPage(p)
      const q = db.createLibraryQueue(p.query, p.selectedId)
      const members = db.readLibraryQueue(q.id, 0, 100)
      const ids = members.items.map((x) => x.track?.id ?? x.trackId ?? x.id)
      log.push({ query: p.query, index: q.index, selected: p.selectedId, ids })
      return q
    }
  }
  return host
}
exports.exercise = async ({ win, js, wait, sleep, file, measure, shelfHost, debug }) => {
  const rows = () =>
    js(
      "Array.from(document.querySelectorAll('.chart-row'),r=>({id:r.dataset.teTrackId??null,title:r.querySelector('.chart-title').textContent,artist:r.querySelector('.chart-sub').textContent,plays:r.querySelector('.chart-plays').textContent}))"
    )
  const grid = () =>
    js(
      "Array.from(document.querySelectorAll('.gallery-tile'),r=>({title:r.querySelector('.gallery-name').textContent,count:r.querySelector('.gallery-count').textContent,artist:r.querySelector('.gallery-artist').textContent}))"
    )
  const shot = async (n, sel) => {
    const desired = n === '04-albums' ? 284 : 110
    const align = () =>
      js(
        `(()=>{const node=document.querySelector(${JSON.stringify(sel)});const b=node.closest('.content-block').querySelector(':scope > .block-head > button').getBoundingClientRect();node.closest('.home').scrollBy({top:b.y+b.height/2-${desired},behavior:'instant'})})()`
      )
    await align()
    await sleep(350)
    await align()
    win.webContents.sendInputEvent({ type: 'mouseMove', x: 18, y: 70 })
    await sleep(400)
    assert(!win.isVisible() && !win.isFocused())
    fs.writeFileSync(file(n + '.png'), (await win.webContents.capturePage()).toPNG())
    let state = await js('(' + measure.toString() + ')()')
    state.headerCenter = await js(
      `(()=>{const b=document.querySelector(${JSON.stringify(sel)}).closest('.content-block').querySelector(':scope > .block-head > button').getBoundingClientRect();return b.y+b.height/2})()`
    )
    state.rows = await rows()
    state.albums = await grid()
    state.month = await js("document.querySelector('.cal-month')?.textContent")
    state.summary = await js("document.querySelector('.cal-summary')?.textContent")
    fs.writeFileSync(file(n + '.json'), JSON.stringify(state, null, 2))
  }
  await wait("document.querySelectorAll('.chart-row').length===6")
  await shot('04-fallback', '.footprint-grid')
  assert.deepEqual(
    (await rows()).map((r) => r.id),
    ['a1', 'a2', 'a3', 'a4', 'a5', 'a6']
  )
  assert((await rows()).every((r) => r.plays === '还未播放'))
  await shelfHost.seed()
  await new Promise((resolve) => {
    win.webContents.once('did-finish-load', resolve)
    win.webContents.reload()
  })
  await wait("document.querySelector('.chart-row')?.dataset.teTrackId==='a12'")
  await shot('04-ranked', '.footprint-grid')
  assert.deepEqual(
    (await rows()).map((r) => r.id),
    ['a12', 'a3', 'a2', 'a1']
  )
  await js("document.querySelector('.cal-nav-btn[title=上个月]').click()")
  await shot('04-october', '.cal-panel')
  assert.equal(
    await js("document.querySelector('.cal-summary').innerText"),
    '1 天在听 · 共 30 分钟'
  )
  await js("document.querySelector('.cal-nav-btn[title=下个月]').click()")
  await shot('04-albums', '.gallery-grid')
  assert.deepEqual(
    (await grid()).map((x) => x.title),
    ['Glass Hours', 'After Rain', 'Field Notes']
  )
  await js("document.querySelector('.chart-row[data-te-track-id=a3]').click()")
  await wait("document.querySelector('.chart-list')")
  for (let i = 0; shelfHost.log.length < 1 && i < 30; i++) await sleep(60)
  assert.equal(shelfHost.log[0].selected, 'a3')
  assert.equal(shelfHost.log[0].ids[shelfHost.log[0].index], 'a3')
  assert.equal(shelfHost.log[0].ids.length, 12)
  await js("document.querySelector('.gallery-tile').click()")
  for (let i = 0; shelfHost.log.length < 2 && i < 30; i++) await sleep(60)
  assert.equal(shelfHost.log[1].query.sort, 'trackNumber')
  assert.deepEqual(shelfHost.log[1].ids, ['a1', 'a2', 'a5', 'a8', 'a11'])
  fs.writeFileSync(file('04-queues.json'), JSON.stringify(shelfHost.log, null, 2))
  const nav = async (title, id) => {
    const lookup = `Array.from(document.querySelectorAll('.home .block-more')).find(e=>e.textContent.includes(${JSON.stringify(title)}))`
    await wait(lookup)
    await js(`${lookup}.scrollIntoView({block:'center',behavior:'instant'})`)
    await sleep(150)
    await js(`${lookup}.click()`)
    await wait(
      `document.querySelector('[data-page-id=${id}]')?.getAttribute('aria-current')==='page'`
    )
    win.webContents.sendInputEvent({ type: 'keyDown', keyCode: 'Escape' })
    win.webContents.sendInputEvent({ type: 'keyUp', keyCode: 'Escape' })
    await wait(
      "document.querySelector('[data-page-id=local-home]')?.getAttribute('aria-current')==='page' && document.querySelector('.footprint-grid')"
    )
  }
  await nav('全部专辑', 'albums')
  await nav('最近播放', 'recent')
  await debug()
}
