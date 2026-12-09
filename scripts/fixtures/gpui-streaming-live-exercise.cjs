'use strict'
const fs = require('node:fs'), assert = require('node:assert/strict')
function describe() {
  const visible = element => element.getClientRects().length && !element.closest('[inert],[data-motion-snapshot]')
  const box = element => {
    const s = getComputedStyle(element), r = element.getBoundingClientRect()
    return { tag: element.tagName.toLowerCase(), classes: element.className, text: element.textContent.trim(), rect: [r.x, r.y, r.width, r.height], color: s.color, background: s.backgroundColor, image: s.backgroundImage, radius: s.borderTopLeftRadius, border: s.borderTopColor, borderWidth: s.borderTopWidth, shadow: s.boxShadow, font: s.fontSize, family: s.fontFamily, weight: s.fontWeight, lineHeight: s.lineHeight, tracking: s.letterSpacing, padding: s.padding, gap: s.gap, display: s.display, columns: s.gridTemplateColumns, opacity: s.opacity, transform: s.transform, hover: element.matches(':hover'), disabled: element.disabled ?? null, aria: element.getAttribute('aria-label'), src: element.tagName === 'IMG' ? element.currentSrc : undefined }
  }
  const selectors = ['.streaming-page', '.streaming-content', '.streaming-content-body', '.music-home', '.music-hero', '.music-hero-copy', '.music-hero h2', '.music-hero-actions', '.music-primary', '.music-hero-open', '.music-hero-foot', '.music-artwork', '.music-artwork img', '.music-orbit', '.music-artwork-caption', '.music-track-section', '.music-track', '.music-track-cover', '.music-track-meta strong', '.music-features', '.music-feature', '.music-feature-track', '.music-playlists', '.music-playlist', '.music-notice', '.music-skeleton', '.music-feature-empty', '.detail-stage', '.stage-hero', '.stage-cover-frame', '.stage-cover', '.stage-title', '.stage-chip', '.stage-actions', '.stage-btn-primary', '.stage-btn-ghost', '.track-tools', '.track-search', '.track-search input', '.track-count', '.track-tool-actions select', '.track-tool-actions button', '.stage-empty', '.stage-list', '.stage-list-head', '.stage-selection', '.stage-rows', '.stage-row', '.col-index', '.row-play-btn', '.row-title', '.row-artist', '.row-cover', '.col-like', '.col-album', '.col-time']
  selectors.push('.part-video-row','.part-video-cover','.part-disclosure','.part-video-title','.part-video-meta','.part-count','.part-now-playing','.part-video-artist','.part-pager','.part-range','.part-pagination','.part-pagination select','.part-pagination button','.part-collapse','.part-track')
  selectors.push('.social-stage','.row-artists','.row-artist-separator','.stage-title-row','.explicit-badge','.stage-tabs','.stage-tab','.stage-collection-card','.stage-collection-title','.stage-intro','.entity-metadata-panel')
  selectors.push('.streaming-content-header', '.streaming-header-copy', '.provider-switcher-trigger',
    '.provider-switcher-menu', '.provider-switcher-option')
  selectors.push('.player-bar', '.player-title', '.player-artist', '.favorite-btn', '.mode-btn-right', '.app-notice')
  return { viewport: [innerWidth, innerHeight], hidden: document.hidden, visibilityState: document.visibilityState, tone: document.documentElement.dataset.theme, page: window.shellDiagnostics?.().page, scrollTop: document.querySelector('.streaming-content')?.scrollTop, nodes: Object.fromEntries(selectors.map(selector => [selector, [...document.querySelectorAll(selector)].filter(visible).map(box)])), text: document.querySelector('.streaming-page')?.innerText }
}
exports.run = async ({ win, js, wait, sleep, file, host }) => {
  const records = []
  const input = async (selector, value, event = 'input') => { await js(`(()=>{const e=document.querySelector(${JSON.stringify(selector)});if(!e||e.disabled)throw Error('missing input '+${JSON.stringify(selector)});e.value=${JSON.stringify(value)};e.dispatchEvent(new Event(${JSON.stringify(event)},{bubbles:true}))})()`); await sleep(450) }
  const ui = async selector => { await js(`(()=>{const e=document.querySelector(${JSON.stringify(selector)});if(!e||e.disabled)throw Error('missing control '+${JSON.stringify(selector)});e.click()})()`); await sleep(300) }
  const point = selector => js(`(()=>{const e=document.querySelector(${JSON.stringify(selector)});if(!e)throw Error('missing pointer target');const r=e.getBoundingClientRect();return{x:Math.round(r.x+r.width*.52),y:Math.round(r.y+r.height*.5)}})()`)
  const move = async selector => { win.webContents.sendInputEvent({ type: 'mouseMove', ...(selector ? await point(selector) : { x: 12, y: 42 }) }); await sleep(240) }
  const click = async (selector, modifiers = []) => { const p = await point(selector); for (const type of ['mouseMove', 'mouseDown', 'mouseUp']) win.webContents.sendInputEvent({ type, ...p, button: 'left', clickCount: 1, modifiers }); await sleep(350) }
  const capture = async (name, keepHover = false) => {
    if (!keepHover) await move(null)
    await sleep(250)
    const computed = await js('(' + describe.toString() + ')()')
    assert.equal(computed.nodes['.streaming-page'].length, 1, 'live StreamingPage')
    const record = { name, computed, queue: host.commits.at(-1) ?? null }
    records.push(record); fs.writeFileSync(file(name + '.json'), JSON.stringify(record, null, 2)); fs.writeFileSync(file(name + '.png'), (await win.webContents.capturePage()).toPNG()); fs.writeFileSync(file('streaming-live-cases.json'), JSON.stringify(records, null, 2))
    return record
  }
  const nav = async () => {
    await ui('.menu-btn')
    await js("document.querySelector('.menu-group-toggle[aria-label=流媒体音乐][aria-expanded=false]')?.click()")
    await wait('document.querySelector("[data-page-id=streaming-home]")')
    await ui('[data-page-id=streaming-home]')
    if (await js('document.querySelector(".menu-btn")?.getAttribute("aria-expanded")==="true"')) await ui('.menu-btn')
  }
  const restart = async mode => { host.setMode(mode); const loaded = new Promise(resolve => win.webContents.once('did-finish-load', resolve)); win.reload(); await loaded; await wait('document.querySelector(".title-bar")'); await js('document.fonts.ready.then(()=>true)'); await nav() }
  const home = () => wait('document.querySelectorAll(".music-track").length===6')
  const scrollTop = async () => { await js('document.querySelector(".streaming-content").scrollTop=0'); await sleep(350) }
  const show = async selector => {
    await js(`(()=>{const e=document.querySelector(${JSON.stringify(selector)}),scroller=document.querySelector('.streaming-content');if(!e||!scroller)throw Error('missing scrolled target');scroller.scrollTop+=e.getBoundingClientRect().top-90})()`)
    await sleep(400)
  }
  const listDiagnosis = () => {
    const element = document.querySelector('.detail-stage'), parents = []
    for (let component = element?.__vueParentComponent; component; component = component.parent) {
      const p = component.props
      parents.push({name:component.type.__name??component.type.name,offset:p?.browseOffset,total:p?.browseTotal,tracks:p?.tracks?.length,rows:p?.browseRows?.length,first:p?.browseRows?.[0]?.track?.title,last:p?.browseRows?.at(-1)?.track?.title})
    }
    const list=document.querySelector('.stage-rows'),root=document.querySelector('.streaming-content')
    return {hidden:document.hidden,visibilityState:document.visibilityState,parents,rows:[...document.querySelectorAll('.row-title')].map(row=>row.textContent),scroll:root?.scrollTop,listTop:list?.getBoundingClientRect().top,listHeight:list?.getBoundingClientRect().height}
  }
  try {
    win.setContentSize(1180, 727)
    const providerId = process.env.TWILIGHT_GPUI_STREAMING_PARTS === '1' ? 'bili' : 'meridian'
    await js('window.shellWire("settings.update",'+JSON.stringify({streamingActiveProvider:providerId,trackActivationMode:'doubleClick'})+').then(window.compactFixture.settings)')
    await nav();
    if(process.env.TWILIGHT_GPUI_STREAMING_KEYFRAMES==='1'){await require('./gpui-streaming-keyframes.cjs')({win,js,ui,point,wait,sleep,file,host});return}
    await home(); await sleep(500)
    if(process.env.TWILIGHT_GPUI_STREAMING_MOTION==='1'){
      await require('./gpui-streaming-motion.cjs')({win,js,point,wait,sleep,file,host})
      return
    }
    if (process.env.TWILIGHT_GPUI_STREAMING_VISUAL === '1') {
      const before = host.transport(), widths = [1180, 920, 760, 640, 560]
      assert.equal(before.state, 'paused')
      assert.equal(before.position, 0)
      assert.equal(before.mode, 'listLoop')
      assert.deepEqual(before.favorite, { available: true, liked: false, loading: false })
      const resize = async width => { win.setContentSize(width, 727); await sleep(400); await scrollTop() }
      const tone = async value => {
        await js('window.shellWire("switchTone",' + JSON.stringify(value) + ').then(window.compactFixture.settings)')
        await sleep(400)
      }
      const shot = async (surface, width, theme = 'pureWhite') => {
        const { computed } = await capture(`visual-${surface}-${width}${theme === 'dark' ? '-dark' : ''}`)
        assert.deepEqual(computed.viewport, [width, 727])
        assert.equal(computed.tone, theme)
        assert.equal(computed.scrollTop, 0)
        assert.equal(computed.nodes['.music-notice'].length, 0)
        assert.equal(computed.nodes['.app-notice'].length, 0)
        assert.equal(computed.nodes['.provider-switcher-menu'].length, 0)
        assert.equal(computed.nodes['.stage-selection'].length, 0)
        assert.equal(computed.nodes['.player-title'][0].text, '01 · Daybreak')
        assert.equal(computed.nodes['.favorite-btn'].length, 1)
        assert.equal(computed.nodes[surface === 'home' ? '.music-hero' : '.stage-hero'].length, 1)
        if (surface === 'home') {
          assert.equal(computed.nodes['.provider-switcher-trigger'][0].disabled, true)
          assert.match(computed.nodes['.streaming-header-copy'][0].text, /下午好/)
        }
        else assert.match(computed.nodes['.stage-title'][0].text, /海岸日选/)
        assert.deepEqual(host.transport(), before)
      }
      for (const width of widths) { await resize(width); await shot('home', width) }
      await resize(1180); await tone('dark'); await shot('home', 1180, 'dark'); await tone('pureWhite')
      await click('.music-hero-open'); await wait('document.querySelector(".stage-row")')
      for (const width of widths) { await resize(width); await shot('detail', width) }
      await resize(1180); await tone('dark'); await shot('detail', 1180, 'dark')
      assert.equal(host.commits.length, 0, 'navigation submitted a playback queue')
      assert(!win.isVisible() && !win.isFocused())
      fs.writeFileSync(file('receipt.json'), JSON.stringify({ completed: true, originalRenderer: true,
        hiddenWindow: true, transport: before, records: records.map(record => record.name) }, null, 2))
      return
    }
    if (process.env.TWILIGHT_GPUI_STREAMING_SWITCHER === '1') {
      const trigger = '.provider-switcher-trigger', menu = '.provider-switcher-menu:popover-open'
      const option = '.provider-switcher-option'
      const key = async (keyCode, modifiers = []) => {
        for (const type of ['keyDown', 'keyUp']) win.webContents.sendInputEvent({ type, keyCode, modifiers })
        await sleep(220)
      }
      const preference = () => js('window.shellWire("settings.get").then(v=>v.settings.streamingActiveProvider)')
      const before = host.transport()
      assert.equal(before.state, 'paused')
      assert.equal(before.mode, 'listLoop')
      assert.deepEqual(before.favorite, { available: true, liked: false, loading: false })
      await wait('document.querySelector(".player-bar .favorite-btn")?.getAttribute("aria-pressed")==="false"')
      for (const width of [1180, 900, 760, 640, 560]) {
        win.setContentSize(width, 727); await sleep(340)
        const { computed } = await capture('switcher-closed-' + width)
        assert.equal(computed.nodes[trigger][0].text, 'Meridian Radio')
        assert.equal(computed.nodes[trigger][0].disabled, false)
        assert.equal(computed.nodes[trigger][0].rect[3], 38)
        assert.equal(computed.nodes['.favorite-btn'].length, 1, 'the same local occurrence retains its heart at ' + width)
      }
      win.setContentSize(640, 727); await sleep(340)
      await click(trigger)
      await wait(`document.querySelector(${JSON.stringify(menu)})`)
      const { computed: open } = await capture('switcher-open-640')
      assert.deepEqual(open.nodes[option].map(x => x.text), ['Meridian Radio', 'Harbor Radio'])
      assert.equal(open.nodes['.provider-switcher-menu'][0].rect[2], 220)
      await key('Escape')
      assert.equal(await js(`Boolean(document.querySelector(${JSON.stringify(menu)}))`), false)
      await click(trigger)
      await click('.music-hero h2')
      assert.equal(await js(`Boolean(document.querySelector(${JSON.stringify(menu)}))`), false)
      await click(trigger)
      await click(option + ':nth-child(2)')
      await wait('document.querySelector(".music-hero h2")?.textContent.includes("港湾日选")')
      await home()
      assert.equal(await preference(), 'meridian-alt')
      await capture('switcher-selected-640')
      assert.deepEqual(host.transport(), before)
      assert(!win.isVisible() && !win.isFocused())
      fs.writeFileSync(file('receipt.json'), JSON.stringify({ completed: true, originalRenderer: true,
        hiddenWindow: true, transport: before, preference: await preference(),
        records: records.map(record => record.name) }, null, 2))
      return
    }
    if (process.env.TWILIGHT_GPUI_STREAMING_ENTITIES === '1') {
      await ui('.music-hero-open'); await wait('document.querySelector(".stage-row")'); await show('.stage-list-head')
      assert.equal(await js('document.querySelectorAll(".stage-row:first-child .row-artist").length'), 2)
      assert.equal(await js('document.querySelector(".stage-row:nth-child(3) .row-artists")?.textContent.trim()'), '未知艺人')
      assert.equal(await js('document.querySelector(".stage-row:nth-child(3) .col-album")?.textContent.trim()'), '—')
      await capture('live-entities-artists')
      await click('.stage-row:first-child .row-artist:last-child'); await wait('document.querySelector(".social-stage .stage-row")'); await scrollTop()
      assert(host.trace.some(t=>t.kind==='provider'&&t.method==='fetchArtistTopSongs'&&t.args[0]==='right-id'),'second identically named artist must retain its own ID')
      await capture('live-entities-artist-right')
      const follow = '[...document.querySelectorAll(".social-stage .stage-actions button")].find(e=>e.textContent.trim()==="关注")'
      await js(`(()=>{const e=${follow};if(!e)throw Error('missing follow');e.click();return true})()`)
      await wait('document.querySelector(".social-stage .stage-actions")?.textContent.includes("已关注") || document.querySelector(".social-stage .stage-actions")?.textContent.includes("取消关注")')
      assert(host.trace.some(t=>t.kind==='provider'&&t.method==='followArtist'&&t.args[0]==='right-id'&&t.args[1]===true))
      await capture('live-entities-followed')
      await js('(()=>{const e=[...document.querySelectorAll(".stage-tab")].find(e=>e.textContent.includes("专辑"));if(!e)throw Error("missing album tab");e.click();return true})()')
      await wait('document.querySelector(".stage-collection-card")'); await capture('live-entities-albums')
      await ui('.stage-collection-card'); await wait('document.querySelector(".detail-stage[data-kind=album] .stage-row")'); await scrollTop(); await capture('live-entities-album')
      assert(host.trace.some(t=>t.kind==='provider'&&t.method==='fetchAlbumTracks'&&t.args[0]==='tidal-album'))
      await ui('.back-btn'); await wait('document.querySelector(".social-stage")'); await capture('live-entities-back-artist')
      await ui('.back-btn'); await wait('document.querySelector(".detail-stage[data-kind=rec]")'); await show('.stage-list-head'); await capture('live-entities-back-recommendation')
      fs.writeFileSync(file('receipt.json'),JSON.stringify({completed:true,entities:true,originalRenderer:true,originalBrowseService:true,artistIdentity:'right-id',followed:true,albumIdentity:'tidal-album',audioBackendExecuted:false,records:records.map(r=>r.name),providerCalls:host.trace.filter(t=>t.kind==='provider')},null,2));return
    }
    if (process.env.TWILIGHT_GPUI_STREAMING_ACTIONS === '1') {
      await ui('.music-hero-open'); await wait('document.querySelector(".stage-row")'); await show('.stage-list-head')
      const selectTwo = async () => {
        await click('.stage-row:nth-child(2)', ['control']); await wait('document.querySelector(".stage-selection")'); await show('.stage-selection')
        await click('.stage-row:nth-child(3)', ['shift']); await wait('document.querySelector(".stage-selection")?.textContent.replace(/\\s/g,"").includes("已选2首")')
      }
      await selectTwo(); await ui('.stage-selection .stage-mini-btn:not(.danger):not(.ghost)')
      await wait('document.querySelector(".stage-selection")?.textContent.includes("移出应用收藏")'); await capture('live-actions-favorited')
      const before = host.favorites()
      // The original renderer calls confirm synchronously. Record its real text;
      // this isolated host supplies acceptance, not a fabricated OS-dialog image.
      await js('(()=>{window.streamingActionConfirmations=[];window.confirm=message=>{window.streamingActionConfirmations.push(message);return true};return true})()')
      await ui('.stage-selection .danger'); await wait('!document.querySelector(".stage-selection")')
      const notices = await js('document.body.innerText')
      assert(notices.includes('0/2') && notices.includes('does not implement likeTrack'), 'unsupported provider removal must report two failures')
      await capture('live-actions-remove-unsupported')
      assert.deepEqual(host.favorites(), before, 'unsupported provider must leave persisted app favorites untouched')
      await selectTwo(); await wait('document.querySelector(".stage-selection")?.textContent.includes("移出应用收藏")'); await capture('live-actions-favorites-retained')
      await ui('.stage-selection .stage-mini-btn:not(.danger):not(.ghost)'); await wait('document.querySelector(".stage-selection")?.textContent.includes("加入应用收藏")'); await capture('live-actions-unfavorited')
      fs.writeFileSync(file('receipt.json'), JSON.stringify({completed:true,actions:true,originalRenderer:true,originalPlaylistService:true,realDatabase:true,unsupportedRemovalClearsSelection:true,unsupportedRemovalPreservesAppFavorites:true,unsupportedCalls:host.trace.filter(t=>t.kind==='provider-error'),confirmationMechanism:'original window.confirm call with isolated host response',confirmations:await js('window.streamingActionConfirmations'),favoriteBefore:before,favoriteAfter:host.favorites(),records:records.map(r=>r.name),audioBackendExecuted:false},null,2))
      return
    }
    if (process.env.TWILIGHT_GPUI_STREAMING_PARTS === '1') {
      await show('.music-playlists'); await ui('.music-playlist'); await wait('document.querySelector(".part-disclosure")'); await scrollTop()
      assert.equal(await js('document.querySelectorAll(".part-video-row").length'), 1)
      await capture('live-parts-collapsed')
      await ui('.part-disclosure'); await wait('document.querySelectorAll(".part-track").length===20'); await capture('live-parts-expanded-top')
      // A tall actual viewport keeps the 20-row pager visible at scroll zero.
      // Deep scroll retains the separately recorded original range-call defect.
      win.setContentSize(1180, 2100); await sleep(400); await scrollTop()
      await capture('live-parts-first-pager')
      await input('.part-pagination select', '1', 'change'); await wait('document.querySelectorAll(".part-track").length===2'); win.setContentSize(1180, 727); await sleep(350); await scrollTop(); await capture('live-parts-last-page')
      await ui('.part-track .row-play-btn'); await sleep(500)
      assert.equal(host.commits.at(-1)?.total, 22); assert.equal(host.commits.at(-1)?.index, 20)
      await capture('live-parts-playing-21')
      await js('window.shellWire("switchTone","dark").then(window.compactFixture.settings)'); await sleep(350); await capture('live-parts-dark')
      for (const width of [760, 640]) { win.setContentSize(width, 727); await sleep(350); await scrollTop(); await capture('live-parts-' + width) }
      win.setContentSize(1180, 727); await js('window.shellWire("switchTone","pureWhite").then(window.compactFixture.settings)'); await sleep(300)
      await ui('.part-collapse'); await wait('!document.querySelector(".part-track")'); await capture('live-parts-collapsed-playing')
      await input('.track-search input', '分P 21'); await wait('document.querySelectorAll(".part-track").length===1'); await capture('live-parts-filtered')
      fs.writeFileSync(file('receipt.json'), JSON.stringify({ completed: true, parts: true, originalRenderer: true, originalBrowseService: true, initialCount: 22, partPageSize: 20, selectedQueueIndex: 20, hiddenWindow:!win.isVisible(), focused:win.isFocused(), audioBackendExecuted: false, records: records.map(record => record.name), commits: host.commits }, null, 2))
      return
    }
    if (process.env.TWILIGHT_GPUI_STREAMING_TAIL === '1') {
      const initialVisibility = await js('({hidden:document.hidden,state:document.visibilityState})')
      assert(!win.isVisible()&&!win.isFocused())
      await show('.music-playlists'); await ui('.music-playlist'); await wait('document.querySelector(".stage-row:not(.skeleton-row)")'); await scrollTop(); await capture('live-playlist-tail-top')
      const states=[await js('('+listDiagnosis.toString()+')()')]
      for(const index of [190,200]) {
        await js(`(()=>{const s=document.querySelector('.streaming-content'),r=document.querySelector('.stage-rows');s.scrollTop+=r.getBoundingClientRect().top-90+${index}*64})()`)
        await sleep(850);states.push(await js('('+listDiagnosis.toString()+')()'));fs.writeFileSync(file('tail-diagnostics.json'),JSON.stringify({initialVisibility,states},null,2))
      }
      await wait('[...document.querySelectorAll(".row-title")].some(e=>e.textContent.includes("205"))')
      await capture('live-playlist-second-page')
      const pages = host.trace.filter(item => item.kind === 'provider' && item.method === 'fetchPlaylistTracksPage')
      assert(pages.some(page => page.args[1] === 200 && page.count === 11), 'actual second provider page')
      fs.writeFileSync(file('receipt.json'), JSON.stringify({ completed: true, tail: true, originalRenderer: true, originalBrowseService: true, initialVisibility, hiddenWindow:!win.isVisible(), focused:win.isFocused(), states, providerPaging: pages, audioBackendExecuted: false, records: records.map(record => record.name) }, null, 2))
      return
    }
    if (process.env.TWILIGHT_GPUI_STREAMING_SUPPLEMENT === '1') {
      await show('.music-features'); await capture('live-home-features')
      await show('.music-playlists'); await capture('live-home-playlists')
      await js('window.shellWire("switchTone","dark").then(window.compactFixture.settings)'); await sleep(350); await capture('live-home-playlists-dark')
      await show('.music-features'); await capture('live-home-features-dark')
      await js('window.shellWire("switchTone","pureWhite").then(window.compactFixture.settings)'); await scrollTop()
      await ui('.music-hero-open'); await wait('document.querySelector(".stage-row")'); await sleep(350)
      for (const width of [1180, 920, 760, 640]) { win.setContentSize(width, 727); await sleep(350); await scrollTop(); await capture('live-detail-top-' + width) }
      win.setContentSize(1180, 727); await sleep(350); await scrollTop()
      await js('window.shellWire("switchTone","dark").then(window.compactFixture.settings)'); await sleep(350); await capture('live-detail-top-dark')
      await js('window.shellWire("switchTone","pureWhite").then(window.compactFixture.settings)'); await show('.stage-list-head')
      await click('.stage-row:nth-child(2)', ['control']); await wait('document.querySelector(".stage-selection")'); await show('.stage-selection')
      await click('.stage-row:nth-child(3)', ['shift'])
      await wait('document.querySelector(".stage-selection")?.textContent.replace(/\\s/g,"").includes("已选2首")')
      await capture('live-detail-range-two')
      await ui('.stage-selection .ghost'); await scrollTop(); await ui('.back-btn'); await home(); await show('.music-playlists')
      host.setMode('detail-loading'); await ui('.music-playlist'); await wait('document.querySelector(".stage-list-skeleton")'); await scrollTop(); await capture('live-playlist-initial-loading')
      host.release(); await wait('document.querySelector(".stage-row:not(.skeleton-row)")'); await scrollTop(); await capture('live-playlist-loaded')
      await js("(()=>{const s=document.querySelector('.streaming-content'),r=document.querySelector('.stage-rows');s.scrollTop+=r.getBoundingClientRect().top-90+200*64})()")
      await wait('[...document.querySelectorAll(".row-title")].some(e=>e.textContent.includes("205"))')
      await capture('live-playlist-second-page')
      fs.writeFileSync(file('receipt.json'), JSON.stringify({ completed: true, supplement: true, originalRenderer: true, originalBrowseService: true, verifiedRangeCount: 2, providerPaging: host.trace.filter(item => item.kind === 'provider' && item.method === 'fetchPlaylistTracksPage'), audioBackendExecuted: false, records: records.map(record => record.name) }, null, 2))
      return
    }
    const baseline = await capture('live-home-baseline')
    assert.equal(baseline.computed.nodes['.music-feature-track'].length, 6)
    assert.equal(baseline.computed.nodes['.music-playlist'].length, 12)
    assert(baseline.computed.nodes['.music-hero-foot'][0].text.includes('24'), 'original home preview uses 24 from the 225-row session')
    await move('.music-track'); await capture('live-home-hover', true)
    const down = await point('.music-track'); win.webContents.sendInputEvent({ type: 'mouseDown', ...down, button: 'left', clickCount: 1 }); await sleep(160); await capture('live-home-active', true); win.webContents.sendInputEvent({ type: 'mouseUp', ...down, button: 'left', clickCount: 1 }); await sleep(500)
    assert.equal(host.commits.at(-1)?.total, 225, 'quick track starts the complete recommendation session')
    assert.equal(host.commits.at(-1).index, 0)
    await capture('live-home-playing')
    for (const width of [760, 640, 560]) { win.setContentSize(width, 727); await sleep(400); await capture('live-home-' + width) }
    win.setContentSize(1180, 727); await sleep(350)
    await js('window.shellWire("switchTone","dark").then(window.compactFixture.settings)'); await sleep(400); await capture('live-home-dark')
    await js('window.shellWire("switchTone","pureWhite").then(window.compactFixture.settings)'); await sleep(300)
    await click('.music-hero-open'); await wait('document.querySelector(".stage-row")'); await sleep(400)
    const detail = await capture('live-detail-baseline')
    assert(detail.computed.nodes['.track-count'][0].text.includes('225'), 'detail restores full session')
    assert.equal(detail.computed.nodes['.col-like'].length, 0, 'Meridian has no source-heart capability')
    await move('.stage-row:nth-child(2)'); await capture('live-detail-hover', true)
    await click('.stage-row:nth-child(2)', ['control']); await wait('document.querySelector(".stage-selection")'); await capture('live-detail-selected')
    await show('.stage-selection'); await click('.stage-row:nth-child(3)', ['shift']); await wait('document.querySelector(".stage-selection")?.textContent.replace(/\\s/g,"").includes("已选2首")'); await capture('live-detail-range-selected')
    await ui('.stage-selection .ghost'); await wait('!document.querySelector(".stage-selection")')
    await ui('.stage-row:nth-child(2) .row-play-btn'); await sleep(500)
    assert.equal(host.commits.at(-1).total, 225); assert.equal(host.commits.at(-1).index, 1)
    await capture('live-detail-playing')
    await input('.track-search input', 'Night Channel'); await wait('document.querySelector(".stage-row .row-title")?.textContent.includes("Night Channel")'); await capture('live-detail-filtered')
    await input('.track-search input', 'no-such-meridian-title'); await wait('document.querySelector(".stage-empty")'); await capture('live-detail-filter-empty')
    await ui('[aria-label="清除歌单搜索"]'); await wait('document.querySelectorAll(".stage-row").length>1')
    await input('.track-tool-actions select', 'title', 'change'); await capture('live-detail-title-sort')
    await ui('[aria-label="切换降序"]'); await capture('live-detail-title-desc')
    await input('.track-tool-actions select', 'default', 'change')
    for (const width of [920, 760, 640]) { win.setContentSize(width, 727); await sleep(400); await capture('live-detail-' + width) }
    win.setContentSize(1180, 727); await sleep(300)
    await js('window.shellWire("switchTone","dark").then(window.compactFixture.settings)'); await sleep(400); await capture('live-detail-dark')
    await js('window.shellWire("switchTone","pureWhite").then(window.compactFixture.settings)')
    await restart('loading'); await wait('document.querySelector(".music-skeleton")'); await capture('live-home-initial-loading'); host.release(); await home()
    await restart('empty'); await wait('document.querySelector(".music-hero") && !document.querySelector(".music-skeleton")'); await capture('live-home-empty-provider')
    await restart('error'); await wait('document.querySelector(".music-notice")'); await capture('live-home-error')
    host.setMode('normal'); await ui('.music-notice button'); await home(); await capture('live-home-recovered')
    fs.writeFileSync(file('receipt.json'), JSON.stringify({ completed: true, originalRenderer: true, originalBrowseService: true, originalQueueSubmission: true, queueSqliteBuilder: true, audioBackendExecuted: false, input: 'real Chromium pointer; native OS keyboard acceptance remains separate', provider: 'existing MIT discovery-provider with only deterministic artwork transport adapted', records: records.map(record => record.name), commits: host.commits }, null, 2))
  } catch (error) {
    fs.writeFileSync(file('failure.png'), (await win.webContents.capturePage()).toPNG())
    fs.writeFileSync(file('failure.json'), JSON.stringify({ error: error.stack, body: await js('document.body.innerText'), computed: await js('(' + describe.toString() + ')()') }, null, 2)); throw error
  } finally { host.release(); await host.shutdown() }
}
