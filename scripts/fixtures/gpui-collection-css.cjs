'use strict'
const fs = require('node:fs'), assert = require('node:assert/strict')
const compiler = require('./compiler.cjs')
const variants = {
  baseline: '',
  normal: '.song-list.collection-library .song-list-title{color:#b13368;font-size:19px}.artist-card,.folder-card{background:#e9b8c8;padding:3px}.local-album-card{padding:3px}.local-album-name{font-size:19px;color:#b13368}',
  authored: `.song-list:is(.collection-library,.folder-library){--collection-ink:#35665d;background-color:#eef5f3!important}
.song-list:is(.collection-library,.folder-library) .song-list-title{color:var(--collection-ink)!important;font-size:25px!important}
.collection-view-controls :is(select,input){color:#66507e!important;background-color:#eee8f4!important;border-color:#af9ac1!important}
.collection-library .search-box,.folder-library .search-box{background-color:#e2eeeb!important;border-color:#86a89e!important}
.collection-library .search-input,.folder-library .search-input{color:#35665d!important}
.artist-card,.folder-card{background-color:#e2ece8!important;background-image:none!important;border-color:#96b5a9!important;border-radius:20px!important}
.artist-card:hover,.folder-card:hover{background-color:#d2e3da!important;transform:translateY(-3px) scale(1.01)!important}
.artist-name,.playlist-name,.local-album-name{color:var(--collection-ink)!important}
.artist-count,.playlist-count,.local-album-meta{color:#7b5578!important}
.local-album-artist{color:#59768b!important}
.local-album-card:hover .local-album-name{color:#a05b24!important}
.az-index{background-color:#e2eee9!important;border-color:#96b5a9!important;backdrop-filter:none!important}
.az-index button.active{background-color:#35665d!important;color:white!important}
.az-index button:disabled{color:#b3c6bd!important}
html[data-theme=dark] .song-list:is(.collection-library,.folder-library){--collection-ink:#bddbd0;background-color:#1d292a!important}
html[data-theme=dark] :is(.artist-card,.folder-card){background-color:#293a38!important;border-color:#55796c!important}
html[data-theme=dark] :is(.artist-count,.playlist-count,.local-album-meta){color:#d7afd3!important}`,
  layout: `.song-list:is(.collection-library,.folder-library){padding-inline:38px!important}
.collection-library .card-grid,.folder-library .card-grid{grid-template-columns:repeat(auto-fill,minmax(218px,1fr))!important;gap:30px 18px!important}
.artist-card,.folder-card{padding:18px 14px 21px!important}
.local-album-info{padding:18px 7px 9px!important;gap:8px!important}
.local-album-name{font-size:17px!important;line-height:1.4!important;height:2.8em!important}
.artist-name,.playlist-name{font-size:17px!important;line-height:1.5!important}
.artist-count,.playlist-count{font-size:13px!important;line-height:1.5!important}
.collection-grid-layout.has-az-index{grid-template-columns:minmax(0,1fr) 32px!important;gap:12px!important}
.az-index button{width:24px!important;min-height:20px!important}`,
  container: `.song-list:is(.collection-library,.folder-library){background-color:#edf4f0!important}
@container te-song-list (max-width:800px){.card-grid{grid-template-columns:repeat(auto-fill,minmax(144px,1fr))!important;gap:18px 12px!important}.artist-name,.playlist-name,.local-album-name{color:#8c436c!important}}
@container te-song-list (max-width:640px){.card-grid{grid-template-columns:repeat(2,minmax(0,1fr))!important;gap:14px 9px!important}}`
}
exports.create = (...args) => require('./album-exercise.cjs').create(...args)
exports.prepareProject = project => {
  project.name = '专辑、艺人和文件夹网格 CSS'
  project.base.css = ''; project.base.structured = undefined; project.base.variables = {}; project.base.editor = undefined
  project.editor = undefined; project.tokens = { pureWhite: {}, dark: {} }; project.values = { pureWhite: {}, dark: {} }; project.css = ''
  return project
}
exports.importAsset = () => { throw Error('Collection CSS fixture has no asset import') }
exports.run = async ({ win, js, wait, sleep, file, db, tracks, settings }) => {
  const records = [], projects = {}, operations = []
  const ui = async selector => { await js(`(()=>{const e=document.querySelector(${JSON.stringify(selector)});if(!e||e.disabled)throw Error('missing enabled '+${JSON.stringify(selector)});e.click()})()`); await sleep(240) }
  const button = async (name, parent = 'document') => {
    await js(`(()=>{const e=[...${parent}.querySelectorAll('button,summary')].find(e=>e.getClientRects().length&&getComputedStyle(e).visibility!=='hidden'&&e.textContent.trim()===${JSON.stringify(name)});if(!e||e.disabled)throw Error('missing enabled '+${JSON.stringify(name)});e.click()})()`)
    await sleep(260)
  }
  const input = async (selector, value, event = 'input') => { await js(`(()=>{const e=document.querySelector(${JSON.stringify(selector)});if(!e||e.disabled)throw Error('missing input '+${JSON.stringify(selector)});e.value=${JSON.stringify(value)};e.dispatchEvent(new Event(${JSON.stringify(event)},{bubbles:true}))})()`); await sleep(420) }
  const close = async () => { if (await js('!!document.querySelector(".workshop-workspace:popover-open")')) await ui('[data-workshop-context-close]') }
  const saved = async css => {
    const profile = fs.readdirSync(file('.')).find(name => name.startsWith('profile-'))
    const folder = file(profile + '/appearance-workshop')
    for (let attempt = 0; attempt < 80; attempt++) {
      if (fs.existsSync(folder)) {
        const projects = fs.readdirSync(folder).filter(n => /^[a-f0-9-]{36}\.json$/.test(n)).map(n => JSON.parse(fs.readFileSync(folder + '/' + n))).sort((a, b) => b.revision - a.revision)
        const project = projects.find(p => css === undefined || p.css === css)
        if (project) return project
      }
      await sleep(100)
    }
    throw Error('Workshop draft was not saved')
  }
  const point = selector => js(`(()=>{const e=document.querySelector(${JSON.stringify(selector)});if(!e)throw Error('missing target '+${JSON.stringify(selector)});const r=e.getBoundingClientRect();return{x:Math.round(r.x+r.width/2),y:Math.round(r.y+r.height/2)}})()`)
  const move = async selector => { win.webContents.sendInputEvent({ type: 'mouseMove', ...(selector ? await point(selector) : { x: 15, y: 42 }) }); await sleep(330) }
  const mouse = async selector => { const p = await point(selector); for (const type of ['mouseMove', 'mouseDown', 'mouseUp']) win.webContents.sendInputEvent({ type, ...p, button: 'left', clickCount: 1 }); await sleep(350) }
  const style = async key => {
    // Source grid virtualization measures the first card's bounding rectangle.
    // End the preceding hover transform before changing layout declarations.
    await move(null)
    const css = compiler.compileWorkshopTheme(projects[key]).css
    await js(`(()=>{let e=document.getElementById('collection-css-original');if(!e){e=document.createElement('style');e.id='collection-css-original';document.head.append(e)}e.textContent=${JSON.stringify(css)}})()`)
    await sleep(450)
  }
  const cards = kind => kind === 'albums' ? '.local-album-card' : kind === 'artists' ? '.artist-card' : '.folder-card'
  const route = async kind => {
    if (!await js('document.querySelector(".side-menu")?.classList.contains("open")')) await mouse('.menu-btn')
    await js(`(()=>{const e=document.querySelector('.side-menu [data-page-id=${kind}]');if(!e)throw Error('missing route ${kind}');const group=e.closest('.menu-group')?.querySelector('.menu-group-toggle');if(group?.getAttribute('aria-expanded')==='false')group.click()})()`)
    await wait(`document.querySelector('.side-menu [data-page-id=${kind}]')?.getClientRects().length`)
    await mouse(`.side-menu [data-page-id=${kind}]`)
    await wait(`document.querySelector(${JSON.stringify(cards(kind))})`)
    if (await js('document.querySelector(".side-menu")?.classList.contains("open")')) await mouse('.menu-btn')
    await js('document.querySelector(".song-list").scrollTop=0'); await sleep(350)
  }
  const inspect = () => {
    const props = c => ({ color: c.color, background: c.backgroundColor, image: c.backgroundImage, border: c.borderTopColor, borderWidth: c.borderTopWidth, radius: c.borderTopLeftRadius, font: c.fontSize, family: c.fontFamily, weight: c.fontWeight, lineHeight: c.lineHeight, tracking: c.letterSpacing, padding: c.padding, margin: c.margin, gap: c.gap, columns: c.gridTemplateColumns, width: c.width, height: c.height, shadow: c.boxShadow, opacity: c.opacity, transform: c.transform, outline: c.outline, outlineOffset: c.outlineOffset, display: c.display, overflow: c.overflow, position: c.position, content: c.content })
    const desc = e => { const r = e.getBoundingClientRect(); return { tag: e.tagName.toLowerCase(), classes: e.className, scopes: [...e.attributes].map(a => a.name).filter(n => n.startsWith('data-v-')), text: e.textContent.trim(), rect: [r.x, r.y, r.width, r.height], ...props(getComputedStyle(e)), hover: e.matches(':hover'), focus: e.matches(':focus-visible'), current: e.getAttribute('aria-current'), disabled: e.disabled ?? null, index: e.dataset.collectionIndex, letter: e.dataset.collectionLetter, before: props(getComputedStyle(e, '::before')), imageLoaded: e instanceof HTMLImageElement ? [e.naturalWidth, e.naturalHeight] : null } }
    const selectors = ['.song-list', '.grid-view', '.song-list-header', '.title-group', '.title-line', '.song-list-title', '.view-stats', '.header-right', '.collection-view-controls', '.collection-view-controls label', '.collection-view-controls input', '.collection-view-controls select', '.search-box', '.search-input', '.search-clear', '.song-list-refresh', '.collection-grid-layout', '.card-grid', '.local-album-card', '.local-album-info', '.local-album-name', '.local-album-artist', '.local-album-meta', '.album-artwork', '.album-artwork-image', '.album-cover', '.artist-card', '.artist-cover', '.artist-cover-placeholder', '.artist-name', '.artist-count', '.folder-card', '.playlist-cover-placeholder', '.playlist-name', '.playlist-count', '.az-index', '.az-index button', '.grid-virtual-spacer', '.empty-state', '.empty-text', '.empty-hint']
    const list = document.querySelector('.song-list')
    return { viewport: [innerWidth, innerHeight], tone: document.documentElement.dataset.theme, scrollTop: list?.scrollTop, scrollHeight: list?.scrollHeight, activeElement: document.activeElement?.className, nodes: Object.fromEntries(selectors.map(selector => [selector, [...document.querySelectorAll(selector)].filter(e => !e.closest('[data-motion-snapshot]')).map(desc)])) }
  }
  const capture = async (name, kind, projectKey, keep = false) => {
    if (!keep) await move(null)
    await sleep(300); assert(!win.isVisible() && !win.isFocused())
    const computed = await js('(' + inspect.toString() + ')()')
    assert.equal(computed.nodes['.song-list'].length, 1, 'one actual SongList consumer')
    if (!name.includes('empty')) assert(computed.nodes[cards(kind)].length > 0, `${name}: populated cards missing`)
    if (kind !== 'folders') assert(computed.nodes[cards(kind)].length < 100, `${name}: virtualization missing`)
    if (name.endsWith('-layout') || name.endsWith('-layout-letter-m')) {
      const grid = computed.nodes['.card-grid'][0], card = computed.nodes[cards(kind)][0]
      const columns = grid.columns.trim().split(/\s+/).length, rowGap = Number.parseFloat(grid.gap)
      const padding = grid.padding.split(/\s+/).map(Number.parseFloat)
      const rows = Math.ceil((kind === 'folders' ? 27 : 416) / columns)
      const expected = rows * card.rect[3] + (rows - 1) * rowGap + padding[0] + (padding[2] ?? padding[0])
      assert(Math.abs(grid.rect[3] - expected) < 1, `${name}: stale virtual stride (${grid.rect[3]} versus ${expected})`)
    }
    const record = { name, kind, projectKey, computed }
    records.push(record)
    fs.writeFileSync(file(name + '.json'), JSON.stringify(record, null, 2))
    fs.writeFileSync(file(name + '.png'), (await win.webContents.capturePage(undefined, { stayHidden: true })).toPNG())
    fs.writeFileSync(file('collection-css-cases.json'), JSON.stringify({ variants, projects, tracks, records, operations }, null, 2))
    return record
  }
  const focus = async selector => {
    if (!win.webContents.debugger.isAttached()) win.webContents.debugger.attach('1.3')
    await win.webContents.debugger.sendCommand('Emulation.setFocusEmulationEnabled', { enabled: true })
    await js(`document.querySelector(${JSON.stringify(selector)}).focus()`)
    win.webContents.sendInputEvent({ type: 'keyDown', keyCode: 'Left' })
    win.webContents.sendInputEvent({ type: 'keyUp', keyCode: 'Left' })
    await sleep(350)
  }
  const key = async (selector, code) => {
    await focus(selector)
    win.webContents.sendInputEvent({ type: 'keyDown', keyCode: code })
    win.webContents.sendInputEvent({ type: 'char', keyCode: code === 'Enter' ? '\r' : ' ' })
    win.webContents.sendInputEvent({ type: 'keyUp', keyCode: code })
    await sleep(350)
  }
  try {
    await js('(()=>{const fixed=Date.now(),start=performance.now();Date.now=()=>fixed+Math.floor(performance.now()-start);window.previewBoundary=true})()')
    await ui('.appearance-btn'); await wait('document.querySelector(".appearance-page")')
    await ui('[aria-label="主题选项"]'); await button('高级工具'); await button('项目与发布'); await close(); await saved()
    for (const name of Object.keys(variants)) {
      await ui('[data-creator-part="inner-panel"]'); await wait('document.querySelector(".workshop-context-bar")')
      await button('更多', 'document.querySelector(".workshop-context-bar")'); await input('[aria-label="调整分组"]', '高级 CSS', 'change')
      await input('[aria-label="高级 CSS"]', variants[name]); projects[name] = await saved(variants[name]); await close()
    }
    await ui('.appearance-btn'); await wait('!document.querySelector(".appearance-creation-actions")'); await ui('.back-btn'); await wait('!document.querySelector(".appearance-page")')
    await js('window.shellWire("settings.update",{playerBar:{mode:"standard",modeSource:"user",visibility:"visible"},genreSeparators:";"}).then(window.compactFixture.settings)')
    for (const kind of ['albums', 'artists', 'folders']) {
      win.setContentSize(1180, 800); await sleep(300); await style('baseline'); await route(kind)
      await capture(kind + '-baseline', kind, 'baseline')
      await style('normal'); await capture(kind + '-normal', kind, 'normal')
      await style('authored'); await capture(kind + '-authored', kind, 'authored')
      await move(cards(kind)); await capture(kind + '-hover', kind, 'authored', true)
      await move(null); await focus(cards(kind))
      const focused = await capture(kind + '-focus', kind, 'authored', true)
      assert(focused.computed.nodes[cards(kind)][0].focus, kind + ': keyboard focus-visible missing')
      await js('document.activeElement.blur()'); await sleep(350)
      await style('layout'); await capture(kind + '-layout', kind, 'layout')
      if (kind !== 'folders') {
        await js('[...document.querySelectorAll(".az-index button")].find(e=>e.textContent.trim()==="M").click()'); await sleep(500)
        const jump = await capture(kind + '-layout-letter-m', kind, 'layout')
        assert(jump.computed.scrollTop > 500, 'actual alphabet scroll did not move')
        assert(jump.computed.nodes[cards(kind)].some(n => n.letter === 'M'), 'M must be in the rendered range')
        operations.push({ kind, operation: 'author-layout-jump-M', visibleIndices: jump.computed.nodes[cards(kind)].map(n => Number(n.index)), scroll: jump.computed.scrollTop })
      }
      await style('authored'); await route(kind)
      const target = cards(kind), before = await js(`document.querySelector(${JSON.stringify(target)}).textContent.trim()`)
      if (kind === 'albums') {
        await key(target, 'Enter'); await wait('document.querySelector(".album-detail-header")')
      } else if (kind === 'artists') {
        await key(target, 'Space'); await wait('!document.querySelector(".artist-card")&&document.querySelector(".song-list")')
      } else {
        await key(target, 'Enter'); await wait('!document.querySelector(".folder-card")&&document.querySelector(".track-row")')
      }
      operations.push({ kind, operation: kind === 'artists' ? 'Space-open' : 'Enter-open', before, after: await js('document.querySelector(".song-list").textContent.trim().slice(0,500)') })
      await route(kind); await js('window.shellWire("switchTone","dark").then(window.compactFixture.settings)'); await sleep(400)
      await capture(kind + '-dark', kind, 'authored')
      await js('window.shellWire("switchTone","pureWhite").then(window.compactFixture.settings)'); await style('container')
      for (const width of [760, 640]) { win.setContentSize(width, 800); await sleep(450); await capture(kind + '-container-' + width, kind, 'container') }
      await input('.search-input', 'no-matching-collection'); await wait('document.querySelector(".empty-state")')
      await capture(kind + '-empty', kind, 'container'); await input('.search-input', ''); await wait(`document.querySelector(${JSON.stringify(cards(kind))})`)
      win.setContentSize(1180, 800); await style('baseline'); await sleep(350); await capture(kind + '-restored', kind, 'baseline')
    }
    await js('document.getElementById("collection-css-original").remove()')
    const queryReadback = Object.fromEntries(['albums', 'artists', 'folders'].map(kind => {
      const result = db.queryCollections(kind, { offset: 0, limit: 1000, sort: 'title', direction: 'asc' })
      return [kind, { total: result.total, first: result.items.slice(0, 2), last: result.items.slice(-2) }]
    }))
    // Each directory also contributes to the configured C:/Music root.
    assert.equal(queryReadback.albums.total, 416); assert.equal(queryReadback.artists.total, 416); assert.equal(queryReadback.folders.total, 27)
    fs.writeFileSync(file('receipt.json'), JSON.stringify({ completed: true, hidden: true, originalRenderer: true, editorSaveReadback: true, records, operations, queryReadback, settings, method: 'UI-saved Workshop projects; compiled CSS on original live AlbumCard / SongList artist and folder consumers. Keyboard uses process-local complete down/char/up with document focus emulation. Native install lifecycle is verified separately.' }, null, 2))
  } catch (error) {
    fs.writeFileSync(file('failure.json'), JSON.stringify({ error: String(error), records: records.map(r => r.name), operations, text: await js('document.body.innerText') }, null, 2))
    fs.writeFileSync(file('failure.png'), (await win.webContents.capturePage(undefined, { stayHidden: true })).toPNG())
    throw error
  }
}
