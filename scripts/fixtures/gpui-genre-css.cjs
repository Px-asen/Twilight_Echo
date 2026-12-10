'use strict'
const fs = require('node:fs'), assert = require('node:assert/strict')
const compiler = require('./compiler.cjs')
const variants = {
  baseline: '',
  normal: '.genre-library .song-list-title{color:#ae4267;font-size:19px}.genre-card-title{font-size:17px;color:#bf4677}',
  authored: `.song-list.genre-library{background-color:#eef5f1!important}.genre-library .song-list-title{color:#35665d!important}.genre-sort-control select{color:#685478!important}.genre-card{border-radius:16px!important}.genre-card-title{color:#f5d4e3!important}.genre-card-scrim{background:linear-gradient(180deg,transparent 35%,rgba(13,40,35,.7))!important}.genre-card:hover .genre-card-title{color:#fff!important}html[data-theme=dark] .song-list.genre-library{background-color:#1c2927!important}`,
  layout: `.song-list.genre-library{padding-inline:38px!important}.genre-library .card-grid{grid-template-columns:repeat(3,minmax(0,1fr))!important;grid-auto-rows:230px!important;gap:26px 18px!important}.genre-card-title{font-size:31px!important;line-height:1.3!important}.genre-card-overlay{inset:52% 24px 8%!important}`
}
exports.create = (...args) => require('./album-exercise.cjs').create(...args)
exports.prepareProject = project => {
  project.name = '流派封面拼图 CSS'
  project.base.css = ''; project.base.structured = undefined; project.base.variables = {}; project.base.editor = undefined
  project.editor = undefined; project.tokens = { pureWhite: {}, dark: {} }; project.values = { pureWhite: {}, dark: {} }; project.css = ''
  return project
}
exports.importAsset = () => { throw Error('Genre CSS fixture has no asset import') }
exports.run = async ({ win, js, wait, sleep, file, db, tracks }) => {
  // The reused date-label fixture freezes Date.now. Vue rejects a click when
  // its timestamp is not newer than a newly mounted listener (custom Remove).
  // Keep deterministic dates while giving renderer interactions a real clock.
  await js('(()=>{const fixed=Date.now(),start=performance.now();Date.now=()=>fixed+Math.floor(performance.now()-start)})()')
  const records = [], projects = {}, operations = []
  const live = selector => `[...document.querySelectorAll(${JSON.stringify(selector)})].find(e=>!e.closest('[data-motion-snapshot]'))`
  const ui = async selector => {
    await wait(`(()=>{const e=${live(selector)};return e&&!e.disabled})()`)
    await js(`(()=>{const e=${live(selector)};if(!e||e.disabled)throw Error('missing enabled '+${JSON.stringify(selector)});e.click()})()`)
    await sleep(240)
  }
  const button = async (name, parent = 'document') => {
    await js(`(()=>{const e=[...${parent}.querySelectorAll('button,summary')].find(e=>e.getClientRects().length&&getComputedStyle(e).visibility!=='hidden'&&e.textContent.trim()===${JSON.stringify(name)});if(!e||e.disabled)throw Error('missing enabled '+${JSON.stringify(name)});e.click()})()`)
    await sleep(250)
  }
  const input = async (selector, value, event = 'input') => {
    await wait(`document.querySelector(${JSON.stringify(selector)}) && !document.querySelector(${JSON.stringify(selector)}).disabled`)
    await js(`(()=>{const e=document.querySelector(${JSON.stringify(selector)});if(!e||e.disabled)throw Error('missing input '+${JSON.stringify(selector)});e.value=${JSON.stringify(value)};e.dispatchEvent(new Event(${JSON.stringify(event)},{bubbles:true}))})()`)
    await sleep(500)
  }
  const close = async () => { if (await js('!!document.querySelector(".workshop-workspace:popover-open")')) await ui('[data-workshop-context-close]') }
  const saved = async css => {
    const profile = fs.readdirSync(file('.')).find(name => name.startsWith('profile-')), folder = file(profile + '/appearance-workshop')
    for (let attempt = 0; attempt < 80; attempt++) {
      if (fs.existsSync(folder)) {
        const found = fs.readdirSync(folder).filter(name => /^[a-f0-9-]{36}\.json$/.test(name))
          .map(name => JSON.parse(fs.readFileSync(folder + '/' + name))).sort((a, b) => b.revision - a.revision)
          .find(project => css === undefined || project.css === css)
        if (found) return found
      }
      await sleep(100)
    }
    throw Error('Workshop draft was not saved')
  }
  const point = selector => js(`(()=>{const e=document.querySelector(${JSON.stringify(selector)});if(!e)throw Error('missing target '+${JSON.stringify(selector)});const r=e.getBoundingClientRect();return{x:Math.round(r.x+r.width/2),y:Math.round(r.y+r.height/2)}})()`)
  const move = async selector => { win.webContents.sendInputEvent({ type: 'mouseMove', ...(selector ? await point(selector) : { x: 15, y: 42 }) }); await sleep(350) }
  const mouse = async selector => { const p = await point(selector); for (const type of ['mouseMove', 'mouseDown', 'mouseUp']) win.webContents.sendInputEvent({ type, ...p, button: 'left', clickCount: 1 }); await sleep(400) }
  const style = async key => {
    await move(null)
    const css = compiler.compileWorkshopTheme(projects[key]).css
    await js(`(()=>{let e=document.getElementById('genre-css-original');if(!e){e=document.createElement('style');e.id='genre-css-original';document.head.append(e)}e.textContent=${JSON.stringify(css)}})()`)
    await sleep(450)
  }
  const inspect = () => {
    const props = c => ({ color: c.color, background: c.backgroundColor, image: c.backgroundImage, border: c.borderTopColor, borderWidth: c.borderTopWidth, radius: c.borderTopLeftRadius, font: c.fontSize, family: c.fontFamily, weight: c.fontWeight, lineHeight: c.lineHeight, tracking: c.letterSpacing, padding: c.padding, margin: c.margin, gap: c.gap, columns: c.gridTemplateColumns, autoRows: c.gridAutoRows, gridColumn: c.gridColumn, width: c.width, height: c.height, shadow: c.boxShadow, textShadow: c.textShadow, filter: c.filter, opacity: c.opacity, transform: c.transform, outline: c.outline, outlineOffset: c.outlineOffset, display: c.display, overflow: c.overflow, position: c.position, inset: c.inset, aspectRatio: c.aspectRatio })
    const desc = e => { const r = e.getBoundingClientRect(); return { tag: e.tagName.toLowerCase(), classes: e.className, text: e.textContent.trim(), rect: [r.x, r.y, r.width, r.height], ...props(getComputedStyle(e)), hover: e.matches(':hover'), focus: e.matches(':focus-visible'), disabled: e.disabled ?? null, index: e.dataset.collectionIndex, imageLoaded: e instanceof HTMLImageElement ? [e.naturalWidth, e.naturalHeight] : null, source: e instanceof HTMLImageElement ? e.currentSrc : null } }
    const selectors = ['.song-list', '.grid-view', '.song-list-header', '.title-group', '.title-line', '.song-list-title', '.genre-sort-control', '.genre-sort-control select', '.header-right', '.genre-view-controls', '.genre-add-trigger', '.genre-workspace-toggle', '.search-box', '.search-input', '.genre-add-bar', '.genre-add-input', '.genre-add-submit', '.genre-add-cancel', '.genre-quick-suggestions', '.genre-quick-chip', '.card-grid', '.genre-card', '.genre-card-bg', '.genre-card-watermark', '.genre-card-scrim', '.genre-card-overlay', '.genre-card-title', '.genre-card-remove', '.empty-state', '.empty-text']
    const list = document.querySelector('.song-list'), probe = document.createElement('div')
    probe.style.cssText = 'position:absolute;width:100cqi;height:0;visibility:hidden;pointer-events:none'
    list.append(probe); const queryWidth = probe.getBoundingClientRect().width; probe.remove()
    return { viewport: [innerWidth, innerHeight], tone: document.documentElement.dataset.theme, scrollTop: list.scrollTop, queryWidth, sort: document.querySelector('.genre-sort-control select')?.value, nodes: Object.fromEntries(selectors.map(selector => [selector, [...document.querySelectorAll(selector)].filter(e => !e.closest('[data-motion-snapshot]')).map(desc)])) }
  }
  const capture = async (name, projectKey, keep = false) => {
    if (!keep) await move(null)
    await sleep(300); assert(!win.isVisible() && !win.isFocused())
    const computed = await js('(' + inspect.toString() + ')()')
    assert.equal(computed.nodes['.song-list'].length, 1)
    if (!name.includes('empty')) assert(computed.nodes['.genre-card'].length > 0)
    const record = { name, projectKey, computed }; records.push(record)
    fs.writeFileSync(file(name + '.json'), JSON.stringify(record, null, 2))
    fs.writeFileSync(file(name + '.png'), (await win.webContents.capturePage(undefined, { stayHidden: true })).toPNG())
    fs.writeFileSync(file('genre-css-cases.json'), JSON.stringify({ variants, projects, tracks, records, operations }, null, 2))
    return record
  }
  try {
    await ui('.appearance-btn'); await wait('document.querySelector(".appearance-page")')
    await ui('[aria-label="主题选项"]'); await button('高级工具'); await button('项目与发布'); await close(); await saved()
    for (const key of Object.keys(variants)) {
      await ui('[data-creator-part="inner-panel"]'); await wait('document.querySelector(".workshop-context-bar")')
      await button('更多', 'document.querySelector(".workshop-context-bar")'); await input('[aria-label="调整分组"]', '高级 CSS', 'change')
      await input('[aria-label="高级 CSS"]', variants[key]); projects[key] = await saved(variants[key]); await close()
    }
    await ui('.appearance-btn'); await wait('!document.querySelector(".appearance-creation-actions")'); await ui('.back-btn'); await wait('!document.querySelector(".appearance-page")')
    await js('window.shellWire("settings.update",{playerBar:{mode:"standard",modeSource:"user",visibility:"visible"},genreSeparators:";"}).then(window.compactFixture.settings)')
    if (!await js('document.querySelector(".side-menu")?.classList.contains("open")')) await mouse('.menu-btn')
    await js('(()=>{const e=document.querySelector(".side-menu [data-page-id=genres]");if(!e)throw Error("missing Genres route");const toggle=e.closest(".menu-group")?.querySelector(".menu-group-toggle");if(toggle?.getAttribute("aria-expanded")==="false")toggle.click()})()')
    await wait('document.querySelector(".side-menu [data-page-id=genres]")?.getClientRects().length'); await mouse('.side-menu [data-page-id=genres]')
    await wait('document.querySelector(".genre-card")'); if (await js('document.querySelector(".side-menu")?.classList.contains("open")')) await mouse('.menu-btn')
    win.setContentSize(1180, 800); await sleep(450); await style('baseline')
    const base = await capture('genre-baseline', 'baseline')
    assert.equal(base.computed.nodes['.genre-sort-control select'][0].text.replaceAll(/\s/g, ''), '按歌曲数量按名称A-Z按名称Z-A按最近添加')
    await style('normal'); await capture('genre-normal', 'normal')
    await style('authored'); await capture('genre-authored', 'authored')
    await move('.genre-card'); await capture('genre-hover', 'authored', true)
    if (!win.webContents.debugger.isAttached()) win.webContents.debugger.attach('1.3')
    await win.webContents.debugger.sendCommand('Emulation.setFocusEmulationEnabled', { enabled: true })
    await js('document.querySelector(".genre-card").focus()'); win.webContents.sendInputEvent({ type: 'keyDown', keyCode: 'Left' }); win.webContents.sendInputEvent({ type: 'keyUp', keyCode: 'Left' })
    await sleep(400); assert((await capture('genre-focus', 'authored', true)).computed.nodes['.genre-card'][0].focus)
    await js('document.activeElement.blur()'); await style('layout'); await capture('genre-layout', 'layout')
    await style('authored'); await js('window.shellWire("switchTone","dark").then(window.compactFixture.settings)'); await sleep(450); await capture('genre-dark', 'authored')
    await js('window.shellWire("switchTone","pureWhite").then(window.compactFixture.settings)'); await style('baseline')
    for (const width of [760, 600, 440]) { win.setContentSize(width, 800); await sleep(450); await capture('genre-container-' + width, 'baseline') }
    win.setContentSize(1180, 800); await sleep(400)
    for (const mode of ['name-asc', 'name-desc', 'added-newest', 'trackCount-desc']) {
      await input('.genre-sort-control select', mode, 'change')
      const record = await capture('genre-sort-' + mode, 'baseline')
      operations.push({ mode, order: record.computed.nodes['.genre-card'].map(e => e.text) })
    }
    await ui('.genre-add-trigger'); await capture('genre-add-open', 'baseline')
    await input('.genre-add-input', '  Night Shelf  '); await ui('.genre-add-submit'); await wait('[...document.querySelectorAll(".genre-card-title")].some(e=>e.textContent.trim()==="Night Shelf")')
    await capture('genre-custom-added', 'baseline')
    const stored = await js('JSON.parse(localStorage.getItem("twilight-echo:user-custom-genres:v1"))'); assert(stored.includes('Night Shelf'))
    await js(`(()=>{window.genreRemoveEvents=[];for(const capture of [true,false])document.addEventListener('click',e=>window.genreRemoveEvents.push({capture,target:e.target.className,trusted:e.isTrusted,prevented:e.defaultPrevented}),capture);const e=${live('.genre-card-remove')};if(!e)throw Error('missing custom remove');e.scrollIntoView({block:'center'})})()`)
    await sleep(400); await move('.genre-card-remove'); await capture('genre-custom-remove-ready', 'baseline', true)
    await mouse('.genre-card-remove')
    fs.writeFileSync(file('genre-remove-observation.json'), JSON.stringify(await js(`(()=>({stored:JSON.parse(localStorage.getItem('twilight-echo:user-custom-genres:v1')),events:window.genreRemoveEvents,names:[...document.querySelectorAll('.genre-card-title')].filter(e=>!e.closest('[data-motion-snapshot]')).map(e=>e.textContent.trim()),scrollTop:document.querySelector('.song-list').scrollTop}))()`), null, 2))
    await wait('![...document.querySelectorAll(".genre-card-title")].filter(e=>!e.closest("[data-motion-snapshot]")).some(e=>e.textContent.trim()==="Night Shelf")')
    await js('document.querySelector(".song-list").scrollTop=0'); await sleep(350)
    await capture('genre-custom-removed', 'baseline'); assert(!(await js('JSON.parse(localStorage.getItem("twilight-echo:user-custom-genres:v1"))')).includes('Night Shelf'))
    await input('.search-input', 'no-matching-genre'); await wait('document.querySelector(".empty-state")'); await capture('genre-search-empty', 'baseline')
    await input('.search-input', ''); await wait('document.querySelector(".genre-card")'); await capture('genre-restored', 'baseline')
    await js('document.getElementById("genre-css-original").remove()')
    const queryReadback = db.queryCollections('genres', { offset: 0, limit: 1000, genreSeparators: ';' })
    fs.writeFileSync(file('receipt.json'), JSON.stringify({ completed: true, hidden: true, originalRenderer: true, editorSaveReadback: true, records, operations, queryReadback, storedCustom: stored }, null, 2))
  } catch (error) {
    fs.writeFileSync(file('failure.json'), JSON.stringify({ error: String(error), records: records.map(r => r.name), operations, text: await js('document.body.innerText') }, null, 2))
    fs.writeFileSync(file('failure.png'), (await win.webContents.capturePage(undefined, { stayHidden: true })).toPNG())
    throw error
  }
}
