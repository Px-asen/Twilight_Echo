'use strict'
const { execFileSync } = require('node:child_process')
const { writeFileSync, readFileSync } = require('node:fs')
const { join } = require('node:path')
const { evaluate } = require('./theme-visual-regression.cjs')
const { compareFiles, comparePixels } = require('./gpui-pixel-diff.cjs')
const { PNG } = require('pngjs')
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))

module.exports = async function searchParity({
  cdp,
  capture,
  candidateWindow,
  referenceWindow,
  readCandidateState,
  restartNative,
  captureOne,
  until,
  output,
  env
}) {
  const native = (...args) =>
    execFileSync(capture, args.map(String), { env, windowsHide: true, timeout: 15000 })
  const click = async (id) => {
    const r = await until(
      () => readCandidateState()?.elements?.[id]?.find((r) => r[2] > 0 && r[3] > 0),
      id
    )
    native(
      '--client-click',
      candidateWindow.hwnd,
      candidateWindow.pid,
      Math.round(((r[0] + r[2] / 2) * candidateWindow.dpi) / 96),
      Math.round(((r[1] + r[3] / 2) * candidateWindow.dpi) / 96)
    )
    await sleep(160)
  }
  const reference = (expression) => evaluate(cdp, expression)
  if (process.env.TWILIGHT_GPUI_SEARCH_FIXTURE === '1' || process.env.TWILIGHT_GPUI_PARITY_SCENES === 'album-actions') {
    // This is the seeded reference library's first launch: explicitly decline online enrichment.
    await until(
      () => reference("!!document.querySelector('dialog.metadata-setup[open] button')"),
      'first-library metadata choice'
    )
    await reference("document.querySelector('dialog.metadata-setup[open] button').click()")
    // A continuous mirror of an unfinished original index can still have zero
    // published recordings. A completed native catalog prompts just like the reference.
    const { DatabaseSync } = require('node:sqlite')
    const db = new DatabaseSync(join(output, 'gpui-profile/data/twilight.sqlite'),{readOnly:true})
    const has = db.prepare("SELECT 1 FROM catalog_memberships m JOIN catalog_native_bindings b ON b.id=m.source_id JOIN catalog_entities e ON e.id=b.recording WHERE e.kind='recording' LIMIT 1").get()
    db.close()
    if (has) await click('consent-decline')
    await until(
      () => reference("!document.querySelector('dialog.metadata-setup[open]')"),
      'metadata choice dismissed'
    )
  }
  await reference(
    "if(document.querySelector('.menu-btn')?.getAttribute('aria-expanded')!=='true')document.querySelector('.menu-btn')?.click()"
  )
  await until(
    () => reference('!!document.querySelector(\'[data-page-id="search"]\')'),
    'reference search navigation'
  )
  await reference('document.querySelector(\'[data-page-id="search"]\').click()')
  await until(
    () => reference("!!document.querySelector('.streaming-search-input')"),
    'reference search input'
  )
  await reference(
    "if(document.querySelector('.menu-btn')?.getAttribute('aria-expanded')==='true')document.querySelector('.menu-btn').click()"
  )
  await reference(
    'document.activeElement?.blur();document.getAnimations().filter(a=>Number.isFinite(a.effect.getComputedTiming().endTime)).forEach(a=>a.finish())'
  )
  await sleep(500)
  const collectLayout = (selector) =>
    reference(
      `(()=>{const root=[...document.querySelectorAll(${JSON.stringify(selector)})].find(e=>e.getBoundingClientRect().height>0);return {text:root.innerText,menu:document.querySelector('.menu-btn')?.getAttribute('aria-expanded'),scale:devicePixelRatio,elements:[root,...root.querySelectorAll('*')].filter(el=>el.getBoundingClientRect().width>0&&el.getBoundingClientRect().height>0).map(el=>({tag:el.tagName,className:el.getAttribute('class'),text:el.childElementCount===0?el.innerText:undefined,rect:el.getBoundingClientRect().toJSON(),styles:Object.fromEntries(['fontFamily','fontSize','fontWeight','lineHeight','color','backgroundColor','backgroundImage','border','borderRadius','padding','margin','gap','boxShadow'].map(k=>[k,getComputedStyle(el)[k]]))}))}})()`
    )
  if (!readCandidateState().menuOpen) await click('tb-menu')
  await click('nav-item-search')
  await until(
    () =>
      readCandidateState()?.page === 'search' &&
      readCandidateState()?.streaming?.searchStatus.native,
    'native search page'
  )
  if (readCandidateState().menuOpen) await click('tb-menu')
  await until(() => readCandidateState()?.menuOpen === false, 'native menu closed')
  if(process.env.TWILIGHT_GPUI_PARITY_SCENES === 'album-actions'){
    return require('./gpui-album-actions-smoke.cjs')({cdp,click,native,reference,until,candidateWindow,referenceWindow,readCandidateState,captureOne,output,collectLayout,restartNative})
  }
  const scenes = []
  async function takeReference(name, selector = '.streaming-page') {
    await reference(
      'document.activeElement?.blur();document.getAnimations().filter(a=>Number.isFinite(a.effect.getComputedTiming().endTime)).forEach(a=>a.finish())'
    )
    await sleep(450)
    if (await reference("!!document.querySelector('dialog[open]')"))
      throw Error('Reference dialog obscures ' + name)
    const layout = await collectLayout(selector)
    if (layout.menu !== 'false') throw Error('Reference sidebar should be closed')
    writeFileSync(join(output, name + '-layout.json'), JSON.stringify(layout, null, 2))
    const referenceCapture = captureOne(referenceWindow, 'electron-' + name)
    const referenceRepeat = captureOne(referenceWindow, 'electron-' + name + '-repeat')
    return { layout, referenceCapture, referenceRepeat }
  }
  async function pair(name, assertScene, { source, page = 'search' } = {}) {
    const { layout, referenceCapture, referenceRepeat } = source || (await takeReference(name))
    native(
      '--client-click',
      candidateWindow.hwnd,
      candidateWindow.pid,
      Math.round((20 * candidateWindow.dpi) / 96),
      Math.round((68 * candidateWindow.dpi) / 96)
    )
    await sleep(400)
    const state = readCandidateState()
    const sceneMatches =
      state?.page === page &&
      state.menuOpen === false &&
      state.dialog === null &&
      state.queue.total === 0 &&
      assertScene(layout, state.streaming, state)
    if (!sceneMatches) throw Error('Different scene before ' + name)
    writeFileSync(join(output, name + '-native.json'), JSON.stringify(state, null, 2))
    const candidateCapture = captureOne(candidateWindow, 'gpui-' + name)
    const candidateRepeat = captureOne(candidateWindow, 'gpui-' + name + '-repeat')
    const comparison = compareFiles(
      join(output, 'electron-' + name + '.png'),
      join(output, 'gpui-' + name + '.png'),
      join(output, name + '-comparison')
    )
    const stable = (which) =>
      comparePixels(
        ...['', '-repeat'].map((suffix) =>
          PNG.sync.read(readFileSync(join(output, which + '-' + name + suffix + '.png')))
        )
      ).passed
    const referenceStable = stable('electron'),
      candidateStable = stable('gpui')
    let picturedCovers
    if (name === 'search-albums') {
      // Verify the fixture art is actually decoded and painted, not just a nonempty handle.
      const colors = [
        [241, 161, 137],
        [205, 216, 173],
        [227, 185, 98]
      ]
      picturedCovers = Object.fromEntries(
        ['electron', 'gpui'].map((app) => {
          const { data } = PNG.sync.read(readFileSync(join(output, app + '-' + name + '.png')))
          const counts = colors.map(([r, g, b]) => {
            let count = 0
            for (let i = 0; i < data.length; i += 4)
              if (
                Math.abs(data[i] - r) <= 4 &&
                Math.abs(data[i + 1] - g) <= 4 &&
                Math.abs(data[i + 2] - b) <= 4
              )
                count++
            return count
          })
          return [app, counts]
        })
      )
      if (Object.values(picturedCovers).some((counts) => counts.some((n) => n < 1000)))
        throw Error('Incomplete captured album artwork: ' + JSON.stringify(picturedCovers))
    }
    scenes.push({
      picturedCovers,
      name,
      sceneMatches,
      referenceStable,
      candidateStable,
      comparison,
      referenceCapture,
      candidateCapture,
      referenceRepeat,
      candidateRepeat
    })
  }
  await pair(
    'search-empty',
    (layout, model) =>
      layout.text.includes('搜索歌曲、专辑、歌单和歌手') &&
      model.searchQuery === '' &&
      model.searchKind === 'songs'
  )
  const query = 'NoSuchAlbum'
  await reference("document.querySelector('.search-source-trigger').click()")
  await until(
    () =>
      reference(
        "Array.from(document.querySelectorAll('.search-source-option')).some(e=>e.textContent.includes('本地'))"
      ),
    'reference local source'
  )
  await reference(
    "Array.from(document.querySelectorAll('.search-source-option')).find(e=>e.textContent.includes('本地')).dispatchEvent(new MouseEvent('mousedown',{bubbles:true}))"
  )
  await reference(
    "Array.from(document.querySelectorAll('.search-tab-pill')).find(e=>e.textContent.trim()==='专辑').click()"
  )
  await reference(
    `(()=>{const input=document.querySelector('.streaming-search-input input');input.value=${JSON.stringify(query)};input.dispatchEvent(new Event('input',{bubbles:true}))})()`
  )
  await click('search-source-trigger')
  await until(
    () => readCandidateState()?.streaming?.searchStatus.sourceOpen,
    'native source picker'
  )
  const local = readCandidateState().streaming.searchStatus.sources.findIndex(
    ([id]) => id === 'local'
  )
  if (local < 0) throw Error('Missing local source')
  await click('search-source-opt-' + local)
  await click('native-search-kind-Albums')
  await click('streaming-unified-search')
  native('--text', candidateWindow.hwnd, candidateWindow.pid, query)
  await until(
    () =>
      reference(
        "document.querySelector('.search-view .placeholder-title')?.textContent==='无搜索结果'"
      ),
    'reference no matches'
  )
  await until(() => {
    const m = readCandidateState()?.streaming
    return (
      m?.searchQuery === query &&
      !m.searchLoading &&
      !m.searchError &&
      m.searchStatus.busy === false
    )
  }, 'native no matches')
  await pair(
    'search-local-album-miss',
    (layout, m) =>
      layout.text.includes('无搜索结果') &&
      layout.elements.some(
        (e) => e.className === 'search-tab-pill active' && e.text?.trim() === '专辑'
      ) &&
      layout.elements.some((e) => e.className === 'search-source-trigger' && e.rect.width > 0) &&
      m.searchKind === 'albums' &&
      m.searchSourceFilter === 'local' &&
      m.searchTotal === 0
  )
  if (process.env.TWILIGHT_GPUI_SEARCH_FIXTURE === '1') {
    await reference(
      "(()=>{const input=document.querySelector('.streaming-search-input input');input.value='Night';input.dispatchEvent(new Event('input',{bubbles:true}))})()"
    )
    await click('streaming-unified-search')
    native('--key', candidateWindow.hwnd, candidateWindow.pid, 'end')
    for (const _ of query) native('--key', candidateWindow.hwnd, candidateWindow.pid, 'backspace')
    native('--text', candidateWindow.hwnd, candidateWindow.pid, 'Night')
    await until(
      () => reference("document.querySelectorAll('.album-search-card').length===3"),
      'three reference albums'
    )
    await until(() => {
      const m = readCandidateState()?.streaming
      return (
        m?.searchQuery === 'Night' && !m.searchLoading && m.searchStatus.collections.length === 3
      )
    }, 'three native albums')
    await until(
      () =>
        reference(
          "Array.from(document.querySelectorAll('.album-search-card img')).filter(i=>i.complete&&i.naturalWidth>0).length===3"
        ),
      'three decoded reference covers'
    )
    await pair('search-albums', (layout, m) => {
      const names = layout.elements
        .filter((e) => e.className === 'playlist-grid-name')
        .map((e) => e.text.trim())
      return (
        names.length === 3 &&
        JSON.stringify(names) === JSON.stringify(m.searchStatus.collections.map((c) => c.title)) &&
        m.searchStatus.collections.every((c) => !!c.cover)
      )
    })
    const albumName = 'Night Garden'
    await reference("document.querySelector('.album-search-card').click()")
    await until(
      () =>
        reference(
          "document.querySelector('.album-detail-title')?.textContent.trim()==='Night Garden'"
        ),
      'reference local album route'
    )
    const detailSource = await takeReference('search-library-album', '.song-list')
    await reference("document.querySelector('.back-btn').click()")
    await until(
      () =>
        reference(
          "document.querySelector('.streaming-page')?.getBoundingClientRect().height>0&&document.querySelector('.streaming-search-input input')?.value==='Night'&&document.querySelectorAll('.album-search-card').length===3"
        ),
      'reference return to album results'
    )
    await click('search-collection-0')
    await until(() => {
      const s = readCandidateState()
      return (
        s?.page === 'albums' &&
        s.detailSection === 'albumDetail' &&
        s.searchLibraryDetail?.count === 2
      )
    }, 'native local album route')
    await pair(
      'search-library-album',
      (layout, m, state) =>
        layout.text.includes(albumName) &&
        layout.text.includes('Night Bloom') &&
        layout.text.includes('Night Rain') &&
        state.searchLibraryDetail.count === 2 &&
        [0, 1].every((i) =>
          state.elements['sl-row-' + i]?.some(
            (r) => r[2] > 0 && r[3] > 0 && r[1] < state.height - 80
          )
        ),
      { source: detailSource, page: 'albums' }
    )
    await click('tb-back')
    await until(() => {
      const s = readCandidateState()
      const m = s?.streaming
      return (
        s?.page === 'search' &&
        m.searchQuery === 'Night' &&
        m.searchKind === 'albums' &&
        m.searchSourceFilter === 'local' &&
        m.searchStatus.offset === 0 &&
        m.searchStatus.collections.length === 3
      )
    }, 'native return to album results')
    await reference(
      "Array.from(document.querySelectorAll('.search-tab-pill')).find(e=>e.textContent.trim()==='单曲').click()"
    )
    await click('native-search-kind-Songs')
    await until(
      () => reference("document.querySelectorAll('.search-view .track-title').length===6"),
      'six reference songs'
    )
    await until(() => {
      const m = readCandidateState()?.streaming
      return m?.searchKind === 'songs' && !m.searchLoading && m.searchTracks.length === 6
    }, 'six native songs')
    await pair('search-songs', (layout, m) => {
      const names = layout.elements
        .filter((e) => e.className === 'track-title')
        .map((e) => e.text.trim())
      return (
        names.length === 6 &&
        JSON.stringify(names) === JSON.stringify(m.searchTracks.map((t) => t.title))
      )
    })
  }
  const expectedKind = readCandidateState().streaming.searchKind
  await reference("document.querySelector('.back-btn').click()")
  await click('tb-back')
  await until(
    () =>
      reference(
        "document.querySelector('.streaming-search-input input')?.value===''&&document.querySelector('.streaming-page')?.innerText.includes('搜索歌曲、专辑、歌单和歌手')"
      ),
    'reference search cleared by title bar'
  )
  await until(() => {
    const s = readCandidateState()
    const m = s?.streaming
    return (
      s?.page === 'search' &&
      m.searchQuery === '' &&
      m.searchKind === expectedKind &&
      m.searchSourceFilter === 'local' &&
      !m.searchLoading
    )
  }, 'native search cleared by title bar')
  const valid = scenes.every((s) => s.referenceStable && s.candidateStable && s.sceneMatches)
  const passed = valid && scenes.every((s) => s.comparison.passed)
  writeFileSync(
    join(output, 'search-parity.json'),
    JSON.stringify({ valid, passed, titleBarBackClearedSearch: true, scenes }, null, 2)
  )
  console.log(
    JSON.stringify({
      output,
      valid,
      scenes: scenes.map((s) => ({ name: s.name, changedPixels: s.comparison.changedPixels }))
    })
  )
  process.exitCode = valid ? (passed ? 0 : 1) : 2
}
