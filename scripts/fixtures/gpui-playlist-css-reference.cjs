'use strict'
const fs = require('node:fs'), assert = require('node:assert/strict')
const original = require('./shelf-library-base.cjs')
exports.seed = (...args) => {
  const playlists = original.seed(...args)
  // A landscape specimen exercises contain and rounded clipping; the other
  // three real descriptors retain their original icon fallbacks.
  playlists.find(playlist => playlist.id === 'shelf-manual').cover = 'data:image/svg+xml,' + encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" width="96" height="64"><path fill="#294f48" d="M0 0h96v64H0z"/><path fill="#e1bd83" d="M0 0h32v64H0z"/><circle fill="#b7759a" cx="65" cy="32" r="19"/></svg>')
  return playlists
}

exports.run = async ({ win, js, wait, sleep, file, saved, click }) => {
  const cases = JSON.parse(fs.readFileSync(file('playlist-css-cases.json'), 'utf8'))
  const records = [], initial = saved()
  fs.writeFileSync(file('receipt.json'),JSON.stringify({records,completed:false},null,2))
  await js('(()=>{' + fs.readFileSync(file('playlist-trial.js'), 'utf8') + ';return true})()')
  await win.webContents.debugger.sendCommand('Emulation.setFocusEmulationEnabled', { enabled: true })
  const field = async (selector, value, event = 'input') => {
    await js(`(()=>{const e=document.querySelector(${JSON.stringify(selector)});if(!e)throw Error('missing field');e.value=${JSON.stringify(value)};e.dispatchEvent(new Event(${JSON.stringify(event)},{bubbles:true}))})()`)
    await sleep(200)
  }
  const showShelf = async () => {
    await js(`(()=>{const menu=document.querySelector('.menu-btn');if(menu.getAttribute('aria-expanded')!=='true')menu.click();const library=document.querySelector('.side-menu button[title="音乐库"]');if(library?.getAttribute('aria-expanded')!=='true')library?.click()})()`)
    await wait('document.querySelector(\'.side-menu [data-page-id="playlists"]\')')
    await js('document.querySelector(\'.side-menu [data-page-id="playlists"]\').click()')
    await wait('document.querySelector(".playlist-library")')
    if (await js('document.querySelector(".side-menu")?.classList.contains("open")')) await js('document.querySelector(".menu-btn").click()')
    await sleep(250)
  }
  const point = selector => js(`(()=>{const e=document.querySelector(${JSON.stringify(selector)});if(!e)throw Error('missing pointer target');e.scrollIntoView({block:'nearest'});const r=e.getBoundingClientRect();return{x:Math.round(r.x+r.width/2),y:Math.round(r.y+r.height/2)}})()`)
  const focusByKeyboard = async selector => {
    await js('document.activeElement?.blur()')
    for (let i = 0; i < 100; i++) {
      for (const type of ['keyDown', 'keyUp']) await win.webContents.debugger.sendCommand('Input.dispatchKeyEvent', { type, key: 'Tab', code: 'Tab', windowsVirtualKeyCode: 9 })
      await sleep(20)
      if (await js(`document.activeElement?.matches(${JSON.stringify(selector)})`)) return
    }
    throw Error('Keyboard tab did not reach ' + selector)
  }
  const describe = () => {
    const selectors = ['.application-playlists-page', '.playlist-content', '.playlist-library', '.library-header', '.library-header h1', '.library-actions', '.library-actions button', '.library-toolbar', '.library-toolbar label', '.library-toolbar input', '.playlist-grid', '.playlist-card', '.card-open', '.card-cover', '.card-cover img', '.card-cover>i', '.card-copy', '.card-kind', '.card-copy strong', '.card-copy small', '.card-actions', '.card-actions button', '.empty-state', '.empty-state strong', '.create-overlay', '.create-dialog', '.create-dialog h2', '.create-dialog input', '.create-dialog p', '.create-dialog footer', '.create-dialog button', '.song-list', '.table-view', '.song-list-header', '.header-left', '.title-group', '.title-line', '.song-list-title', '.view-stats', '.repair-status', '.library-repair-status', '.library-play-actions', '.library-play-actions button', '.header-right', '.playlist-lifecycle-actions', '.playlist-action-group', '.playlist-action-group>button', '.playlist-export-controls', '.playlist-export-format', '.playlist-export-format select', '.playlist-export-format i', '.playlist-export-controls button', '.track-table-wrapper', '.track-table', '.track-row', '.track-title', '.track-artist', '.selection-toolbar']
    const desc = e => { const s = getComputedStyle(e), r = e.getBoundingClientRect(); return { tag: e.tagName.toLowerCase(), classes: e.className, id: e.id, text: e.textContent.trim(), rect: [r.x,r.y,r.width,r.height], color:s.color, background:s.backgroundColor, border:s.borderTopColor, borderWidth:s.borderTopWidth, borderInlineStart:s.borderInlineStart, radius:s.borderTopLeftRadius, font:s.fontSize, weight:s.fontWeight, lineHeight:s.lineHeight, tracking:s.letterSpacing, padding:s.padding, margin:s.margin, gap:s.gap, columns:s.gridTemplateColumns, display:s.display, opacity:s.opacity, shadow:s.boxShadow, outline:s.outline, transform:s.transform, objectFit:s.objectFit, image:e.tagName==='IMG'?{source:e.currentSrc,width:e.naturalWidth,height:e.naturalHeight,complete:e.complete}:null, hover:e.matches(':hover'), focus:e.matches(':focus-visible'), focusWithin:e.matches(':focus-within'), disabled:e.disabled??null, busy:e.getAttribute('aria-busy'), label:e.getAttribute('aria-label'), value:e.value??null, scopes:[...e.attributes].map(a=>a.name).filter(a=>a.startsWith('data-v-')) } }
    return { viewport:[innerWidth,innerHeight], tone:document.documentElement.dataset.theme, documentFocused:document.hasFocus(), active:document.activeElement?desc(document.activeElement):null, trial:!!document.getElementById('workshop-trial'), barMode:document.querySelector('[data-te-playbar-mode]')?.dataset.tePlaybarMode, nodes:Object.fromEntries(selectors.map(selector=>[selector,[...document.querySelectorAll(selector)].map(desc)])) }
  }
  for (const item of cases) {
    assert.equal(item.project?.css, item.css, item.name + ': original UI-saved project absent')
    await js('window.playlistTrial.stop()')
    await showShelf()
    if (await js('!!document.querySelector(".create-dialog")')) await click('.create-dialog footer button')
    await field('[aria-label="搜索歌单"]', '')
    await wait('document.querySelectorAll(".playlist-card").length===4')
    await wait('(()=>{const image=document.querySelector(".card-cover img");return image?.complete&&image.naturalWidth===96&&image.naturalHeight===64})()')
    await js('window.shellWire("switchTone",' + JSON.stringify(item.tone || 'pureWhite') + ').then(window.compactFixture.settings)')
    win.setContentSize(item.width, 900)
    await sleep(250)
    if (item.page === 'manual') {
      await click('[aria-label="打开夜车录音"]')
      await wait('document.querySelector(".playlist-lifecycle-actions") && document.querySelectorAll(".track-row").length===1')
      assert((await js('document.querySelector(".track-row").textContent')).includes('Daybreak'))
      assert(!(await js('document.querySelector(".track-row").textContent')).includes('旧盘录音'))
    }
    await js('window.playlistTrial.start(' + JSON.stringify(item.project) + ',' + JSON.stringify(item.tone || 'pureWhite') + ')')
    if (item.query !== undefined) await field('[aria-label="搜索歌单"]', item.query)
    if (item.createError) { await click('.library-actions button'); await click('.create-dialog footer .primary'); await wait('document.querySelector(".create-dialog [role=alert]")') }
    if (item.exportFormat) await field('[aria-label="导出歌单格式"]', item.exportFormat, 'change')
    if (item.repairPending) { await click('[aria-label="重新定位缺失文件"]'); await wait('document.querySelector(".playlist-lifecycle-actions button[aria-busy=true]:disabled")') }
    win.webContents.sendInputEvent({ type:'mouseMove', ...(item.hoverTarget ? await point(item.hoverTarget) : {x:10,y:42}) })
    if (item.focusTarget) await focusByKeyboard(item.focusTarget)
    await sleep(350)
    const state = await js('(' + describe.toString() + ')()')
    assert(!win.isVisible() && !win.isFocused())
    fs.writeFileSync(file('production-' + item.name + '.png'), (await win.webContents.capturePage()).toPNG())
    fs.writeFileSync(file('production-' + item.name + '.json'), JSON.stringify(state, null, 2))
    assert.equal(state.viewport[0], item.width); assert.equal(state.tone, item.tone || 'pureWhite'); assert(state.trial); assert.equal(state.barMode,'compact')
    if (item.focusTarget) assert(state.nodes[item.focusTarget]?.some(n=>n.focus) || await js(`document.activeElement?.matches(${JSON.stringify(item.focusTarget)}) && document.activeElement.matches(':focus-visible')`),item.name+': keyboard focus-visible absent: '+JSON.stringify(state.active))
    if (item.hoverTarget) assert(state.nodes[item.hoverTarget].some(n=>n.hover))
    records.push({name:item.name,state,project:item.project,page:item.page})
    fs.writeFileSync(file('receipt.json'),JSON.stringify({records,completed:false},null,2))
    if (item.repairPending) { await js('window.shellWire("fixture.playlistRepairRelease")'); await wait('!document.querySelector(".playlist-lifecycle-actions button:disabled")') }
  }
  await js('window.playlistTrial.stop()')
  await showShelf(); await field('[aria-label="搜索歌单"]',''); await sleep(200)
  assert.deepEqual(saved(), initial, 'CSS fixtures changed playlist persistence')
  fs.writeFileSync(file('restored.png'), (await win.webContents.capturePage()).toPNG())
  fs.writeFileSync(file('receipt.json'),JSON.stringify({records,completed:true,hidden:true,restored:true,persistenceReadback:true,method:'Original four-card Core repository and saved Workshop projects; source createWorkshopTrial on production PlaylistLibraryPage and SongList; real pointer/keyboard and delayed openFolder cancellation'},null,2))
}
