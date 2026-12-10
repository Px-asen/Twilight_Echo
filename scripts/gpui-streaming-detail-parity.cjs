// Both desktop programs use the same installed, signed-out-capable catalog fixture.
const fs = require('node:fs'),
  path = require('node:path'),
  { evaluate } = require('./theme-visual-regression.cjs')
const assert = require('node:assert/strict'),
  { execFileSync } = require('node:child_process')
module.exports = async ({
  output,
  cdp,
  until,
  capture,
  captureOne,
  referenceWindow: sw,
  candidateWindow: nw,
  readCandidateState: ui,
  env
}) => {
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
  const hit = async (id, kind = '--client-click') => {
    const b = await until(() => ui()?.elements?.[id]?.[0], id, 10000)
    let z = nw.dpi / 96
    execFileSync(
      capture,
      [
        kind,
        String(nw.hwnd),
        String(nw.pid),
        String(Math.round((b[0] + b[2] / 2) * z)),
        String(Math.round((b[1] + b[3] / 2) * z))
      ],
      { env, windowsHide: true }
    )
  }
  const pair = async (name) => {
    await sleep(550)
    captureOne(sw, 'electron-' + name)
    captureOne(nw, 'gpui-' + name)
  }
  const ref = (s) => evaluate(cdp, s),
    record = (name, value) =>
      fs.writeFileSync(path.join(output, name + '.json'), JSON.stringify(value, null, 2))
  const click = async (selector) =>
    until(
      () =>
        ref(
          '(()=>{const e=document.querySelector(' +
            JSON.stringify(selector) +
            ');if(!e)return false;e.click();return true})()'
        ),
      selector,
      7500
    )
  const observe = () =>
    ref(
      "(()=>{let b=e=>{let r=e.getBoundingClientRect(),s=getComputedStyle(e);return {tag:e.tagName,c:e.className,text:e.innerText?.trim().slice(0,80),rect:[r.x,r.y,r.width,r.height],font:s.fontSize,bg:s.backgroundColor}};return {body:document.body.innerText.slice(0,2000),nav:[...document.querySelectorAll('[data-page-id]')].map(x=>[x.dataset.pageId,x.innerText,x.getAttribute('aria-disabled')]),regions:[...document.querySelectorAll('.streaming-page section,.streaming-page header,.streaming-page h1,.streaming-page h2,.streaming-page h3,.streaming-page input,.streaming-page button,.streaming-page [role=row],.streaming-page tr,.playlist-card,.detail-view > *, .library-view > *')].slice(0,80).map(b)}})()"
    )
  const referenceQueue = (total, index) =>
    until(
      () =>
        ref(
          '(()=>{const q=window.__streamingQueue;return q&&q.total===' +
            Number(total) +
            '&&q.index===' +
            Number(index) +
            '?q:null})()'
        ),
      'original queue ' + total + ' @ ' + index,
      12000
    )
  try {
    await ref(
      "window.api.core.onMessage(({message})=>{if(message.kind==='state'&&message.snapshot.queue){const {total,index,occurrenceId}=message.snapshot.queue;window.__streamingQueue={total,index,occurrenceId}}});true"
    )
    await ref(
      "document.querySelector('dialog.metadata-setup[open] button')?.click();document.querySelector('[aria-label=展开导航]')?.click();document.querySelector('.menu-group-toggle[aria-label=流媒体音乐][aria-expanded=false]')?.click();true"
    )
    await click('[data-page-id=library]')
    const card = await until(
      () =>
        ref(
          "(()=>{const e=[...document.querySelectorAll('.library-view *')].find(e=>e.children.length===0&&e.textContent.trim()==='Tide Tables');if(!e)return null;return {cls:e.className,parent:e.parentElement.className,parent2:e.parentElement.parentElement.className}})()"
        ),
      'source provider library',
      10000
    )
    await ref(
      "if(document.querySelector('.menu-btn')?.getAttribute('aria-expanded')==='true')document.querySelector('.menu-btn').click();true"
    )
    if (ui()?.elements?.['consent-decline']) await hit('consent-decline')
    if (!ui().menuOpen) await hit('tb-menu')
    if (!ui().expandedGroups?.includes('streaming')) await hit('nav-group-streaming')
    await hit('nav-child-library')
    await until(() => ui()?.page === 'library', 'native library', 8000)
    if (ui().menuOpen) await hit('tb-menu')
    await until(() => ui()?.elements?.['stream-card-tides']?.length, 'native live playlist', 12000)
    await pair('stream-library')
    record('library-reference', await observe())
    record('playlist-card', card)
    record('library-native', ui())
    await ref(
      "[...document.querySelectorAll('.library-view *')].find(e=>!e.children.length&&e.textContent.trim()==='Tide Tables').click();true"
    )
    await until(
      () => ref("document.querySelector('.detail-view')?.innerText.includes('First Light')"),
      'source first provider page',
      10000
    )
    await hit('stream-card-tides')
    await until(
      () => ui()?.elements?.['stream-row-play-1']?.length,
      'native second occurrence',
      9000
    )
    await pair('stream-detail')
    record('detail-reference', await observe())
    record('detail-native', ui())
    if (process.env.TWILIGHT_GPUI_STREAM_ACTIONS === '1') {
      await require('./gpui-streaming-actions-parity.cjs')({
        output,
        ref,
        hit,
        click,
        ui,
        pair,
        record,
        until,
        sleep,
        capture,
        nw,
        sw,
        cdp,
        env,
        referenceQueue
      })
      return
    }
    if (process.env.TWILIGHT_GPUI_STREAM_SCROLL === '1') {
      const visible = () => {
        const s = ui()
        return Object.entries(s.elements)
          .flatMap(([k, r]) => {
            const m = /^stream-row-(\d+)$/.exec(k),
              b = r[0]
            return m && b && b[1] >= 48 && b[1] + b[3] < s.height - 80 ? [+m[1]] : []
          })
          .sort((a, b) => a - b)
      }
      let scale = 48,
        prev
      const pathTaken = []
      for (let attempt = 0; attempt < 100; attempt++) {
        const v = visible()
        if (v.includes(201)) break
        const i = v[Math.floor(v.length / 2)] ?? 0
        if (prev && Math.abs(i - prev.i) > 1)
          scale = Math.max(12, Math.min(220, (Math.abs(i - prev.i) * 64) / Math.abs(prev.steps)))
        const raw = ((201 - i) * 64) / scale,
          steps = Math.sign(raw) * Math.max(1, Math.min(60, Math.round(Math.abs(raw))))
        const z = nw.dpi / 96
        execFileSync(
          capture,
          [
            '--scroll',
            String(nw.hwnd),
            String(nw.pid),
            String(Math.round(600 * z)),
            String(Math.round(525 * z)),
            String(-steps * 120)
          ],
          { env, windowsHide: true }
        )
        prev = { i, steps }
        pathTaken.push({ i, steps, scale, range: [v[0], v.at(-1)] })
        await sleep(230)
      }
      record('scroll-gestures', pathTaken)
      assert.ok(
        visible().includes(201),
        'able to scroll to a real second-window occurrence: ' + visible()
      )
      await hit('stream-row-play-201')
      await until(
        () => ui()?.queue?.total === 405 && ui().queue.current_index === 201,
        'scrolled native row retains the full queue',
        10000
      )
      record('scrolled-row', {
        visible: visible(),
        queue: ui().queue,
        title: ui().playingStage?.title
      })
      const expose = (cmd) =>
        execFileSync(capture, [cmd, String(sw.hwnd), String(sw.pid)], { env, windowsHide: true })
          .toString()
          .trim()
      const top = expose('--expose-pointer-target') === 'true'
      try {
        await cdp.send('Page.bringToFront')
        const trace = []
        let low = 0,
          high = null,
          next = 0
        for (let i = 0; i < 44; i++) {
          const move =
            "(()=>{const l=document.querySelector('.stage-rows');let c=l.parentElement;while(c&&!(c.scrollHeight>c.clientHeight&&/(auto|scroll|overlay)/.test(getComputedStyle(c).overflowY)))c=c.parentElement;if(!c)return false;c.scrollTop=OFFSET;return true})()"
          await ref(move.replace('OFFSET', String(next)))
          await sleep(220)
          const info = await ref(
            "(()=>{const r=[...document.querySelectorAll('.stage-rows .stage-row')];return {visible:document.visibilityState,rows:r.map(e=>({index:Number(e.querySelector('.row-play-btn')?.textContent.trim()),title:e.querySelector('.row-title')?.textContent.trim()})),total:document.querySelector('.stage-rows')?.getBoundingClientRect().height,rowHeight:r[0]?.getBoundingClientRect().height}})()"
          )
          trace.push({ top: next, ...info })
          if (info.rows.some((r) => r.title === 'Cape Mendocino')) break
          if (!info.rows.length || info.rows[0].index > 202) high = next
          else low = next
          next = high == null ? next + 640 : Math.round((low + high) / 2)
          if (next === trace.at(-1).top) break
        }
        record('source-scroll-gestures', trace)
        await until(
          () =>
            ref(
              '!!document.querySelector(\'.stage-row[aria-label^="Cape Mendocino"] .row-play-btn\')'
            ),
          'source second window',
          8000
        )
        await ref(
          'document.querySelector(\'.stage-row[aria-label^="Cape Mendocino"] .row-play-btn\').click();true'
        )
        const sourceRow = await until(
          () =>
            ref(
              "document.querySelector('.stage-row.playing .row-title')?.innerText==='Cape Mendocino'&&document.querySelector('.stage-row.playing')?.getAttribute('aria-label')"
            ),
          'source plays the selected second-page song',
          10000
        )
        record('source-scrolled-selection', {
          row: sourceRow,
          queue: await referenceQueue(405, 201)
        })
      } finally {
        if (!top) expose('--restore-pointer-target')
      }
      return
    }
    const nrequests = () => {
      try {
        return JSON.parse(fs.readFileSync(path.join(output, 'film-requests.json'), 'utf8')).filter(
          (r) => r.path === '/song.wav' && r.host === 'movie-fixture.example'
        )
      } catch {
        return []
      }
    }
    assert.equal(
      nrequests().length,
      0,
      'library/detail must not prefetch recordings before playback'
    )
    await ref("document.querySelectorAll('.stage-row .row-play-btn')[1].click();true")
    await hit('stream-row-play-1')
    await until(
      () => nrequests().some((r) => r.track === 'harbor:001'),
      'native decoder opened clicked occurrence',
      15000
    )
    await until(() => ui()?.queue?.total === 405, 'all 405 queue occurrences', 8000)
    assert.equal(ui().queue.current_index, 1)
    record('queue-after-row', ui().queue)
    record('reference-queue-after-row', await referenceQueue(405, 1))
    assert.ok(
      nrequests().every((r) => ['harbor:001', 'harbor:002'].includes(r.track)),
      'only now and next receive audio leases'
    )
    const sourcePlaying = await until(
      () =>
        ref(
          "document.querySelector('.stage-row.playing,.stage-row.is-playing,.stage-row .row-play-btn.playing')?.closest('.stage-row')?.innerText"
        ),
      'reference selected track',
      12000
    )
    assert.match(sourcePlaying, /Station 001/)
    await pair('stream-playing')
    // The button belongs to this provider and occurrence, not the local favorites table.
    await until(
      () => ui()?.currentFavorite?.available && !ui().currentFavorite.loading,
      'provider heart',
      6000
    )
    await hit('pb-fav')
    await click('.player-bar .favorite-btn:not(:disabled)')
    await until(
      () => ui()?.currentFavorite?.liked && !ui().currentFavorite.loading,
      'native provider liked',
      6000
    )
    await until(
      () =>
        ref(
          "document.querySelector('.player-bar .favorite-btn')?.getAttribute('aria-pressed')==='true'"
        ),
      'reference provider liked',
      6000
    )
    record('favorite-after-like', ui().currentFavorite)
    await hit('pb-next')
    await ref(
      "document.querySelector('.player-bar .next-btn,.player-bar [title=下一首],.player-bar [aria-label=下一首]')?.click();true"
    )
    await until(
      () =>
        ui()?.queue?.current_index === 2 &&
        ui()?.currentFavorite?.available &&
        !ui().currentFavorite.loading &&
        !ui().currentFavorite.liked,
      'next occurrence has independent heart',
      8000
    )
    await ref(
      "document.querySelector('.track-search input').value='Cape Mendocino';document.querySelector('.track-search input').dispatchEvent(new Event('input',{bubbles:true}));true"
    )
    await hit('stream-filter')
    execFileSync(capture, ['--text', String(nw.hwnd), String(nw.pid), 'Cape Mendocino'], {
      env,
      windowsHide: true
    })
    await until(
      () =>
        ui()?.providerLibrary?.query === 'Cape Mendocino' && ui().providerLibrary.filtered === 1,
      'native song on second provider cursor',
      9000
    )
    await until(
      () => ref("document.querySelector('.stage-row .row-title')?.innerText==='Cape Mendocino'"),
      'source filtered second-page song',
      9000
    )
    record('filtered-list', ui().providerLibrary)
    await pair('stream-filtered')
    await hit('stream-row-play-0')
    await ref("document.querySelector('.stage-row .row-play-btn').click();true")
    await until(
      () => ui()?.queue?.total === 1 && ui().playingStage?.title === 'Cape Mendocino',
      'filtered selection plays the filtered collection',
      10000
    )
    assert.ok(nrequests().some((r) => r.track === 'harbor:201'))
    record('filtered-queue', ui().queue)
    record('reference-filtered-queue', await referenceQueue(1, 0))
    await hit('stream-row-0', '--client-right-click')
    await ref(
      "document.querySelector('.stage-row').dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,clientX:310,clientY:515,button:2}));true"
    )
    await until(
      () =>
        ref(
          "[...document.querySelectorAll('[role=menuitem]')].some(e=>e.innerText.trim()==='播放 MV')"
        ),
      'source row movie action',
      8000
    )
    await ref(
      "[...document.querySelectorAll('[role=menuitem]')].find(e=>e.innerText.trim()==='播放 MV').click();true"
    )
    await hit('stream-menu-0-item-2')
    await until(
      () =>
        ui()?.movie?.ready &&
        ui().movie.mode === 'cinema' &&
        ui().movie.track === 'harbor:201' &&
        ui().movie.frames > 1,
      'native filtered row cinema decoded',
      30000
    )
    await until(
      () =>
        ref(
          "!!document.querySelector('.playing-mv-backdrop--cinema')&&document.querySelector('.playing-mv-video')?.readyState>=2"
        ),
      'reference filtered row cinema decoded',
      30000
    )
    record('movie-from-collection', ui().movie)
  } catch (e) {
    record('last-source', await observe())
    record('last-native', ui())
    throw e
  }
}
