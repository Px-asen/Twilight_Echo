'use strict'
// Actual layout and wheel/focus behavior from the pinned, unchanged Rhine bundle.
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const fixture = require('./rhine-reference-host.cjs')

function readLayout() {
  const properties = ['display', 'position', 'top', 'right', 'bottom', 'left', 'width', 'height', 'fontFamily', 'fontSize', 'fontWeight', 'lineHeight', 'letterSpacing', 'color', 'background', 'textAlign', 'whiteSpace', 'overflowWrap', 'paddingTop', 'paddingRight', 'paddingBottom', 'paddingLeft', 'marginTop', 'marginRight', 'marginBottom', 'marginLeft', 'rowGap', 'columnGap', 'gridTemplateColumns', 'borderTopWidth', 'borderBottomWidth', 'overflowY', 'scrollbarWidth', 'opacity']
  const style = (e, pseudo) => { const s = getComputedStyle(e, pseudo); return Object.fromEntries(properties.map(k => [k, s[k]])) }
  const describe = e => { const r = e.getBoundingClientRect(); return { tag: e.tagName, id: e.id, className: e.className, text: e.textContent, box: { x: r.x, y: r.y, width: r.width, height: r.height }, style: style(e), scrollTop: e.scrollTop, scrollHeight: e.scrollHeight, clientHeight: e.clientHeight, clientWidth: e.clientWidth, offsetWidth: e.offsetWidth, hidden: e.hidden, tabIndex: e.tabIndex } }
  const selectors = ['.music-app', '#music-detail', '.music-back', '.card-caption', '.card-caption>span', '.card-caption>small', '#album-detail-content', '.detail-overline', '.detail-overline>span', '.detail-album-navigation', '.detail-album-navigation button', '#album-detail-content>h1', '.detail-artist', '.album-facts', '.album-facts>div', '.album-facts small', '.album-facts span', '.music-tabs', '.music-tabs button', '.music-tabs button span', '#album-tab-content', '.track-row', '.track-number', '.track-name strong', '.track-name small', '.track-format', '.track-duration', '.album-about', '.album-about>small', '.album-about>p', '.introduction-actions', '.introduction-actions button', '.source-note', '.source-note span', '.source-note code', '.genre-tags', '.genre-tags span', '.producer-section', '.producer-section h3', '.producer-section p', '.producer-list', '.producer-list>div', '.music-bottomline']
  const detail = document.querySelector('#music-detail')
  const app = document.querySelector('.music-app'), appStyle = getComputedStyle(app), vignette = document.querySelector('.music-vignette')
  const vars = ['--music-night-mix', '--music-side-veil-opacity', '--music-night-veil-start', '--music-night-veil-mid', '--music-night-veil-end', '--music-day-veil-start', '--music-day-veil-mid', '--music-day-veil-end', '--music-day-top-clear', '--music-day-bottom-clear']
  return { viewport: [innerWidth, innerHeight], layout: app.dataset.layout, theme: app.dataset.theme, dayReading: app.dataset.dayReading, activeElement: document.activeElement?.id, selected: window.rhineMusic.selectedAlbum.id, phase: window.rhineMusic.presentation.phase, camera: window.rhineMusic.stats().cameraPosition, veil: style(detail, '::before'), vignette: { before: style(vignette, '::before'), after: style(vignette, '::after'), variables: Object.fromEntries(vars.map(k => [k, appStyle.getPropertyValue(k)])) }, elements: Object.fromEntries(selectors.map(s => [s, [...document.querySelectorAll(s)].slice(0, 18).map(describe)])) }
}

module.exports = async function (openCase, sleep, out) {
  const coverDirectory = path.resolve(__dirname, '../../.cache/parity/batch75-20261128/rhine-transport-reference-r3/fixtures')
  const library = fixture.library(12)
  for (let i = 0; i < 12; i++) fs.copyFileSync(path.join(coverDirectory, `cover-${i}.png`), path.join(out, 'fixtures', `cover-${i}.png`))
  library.albums.forEach((album, i) => { album.coverUrl = `/fixtures/cover-${i % 12}.png` })
  const album = library.albums[0]
  album.description = Array.from({ length: 8 }, (_, i) => `第 ${i + 1} 段：在晨雾中寻找方向，让微光穿过无声的海。每一次回声，都有新的坐标。The archive keeps a quiet record of space, texture and time.`).join('\n\n')
  album.tracks = Array.from({ length: 18 }, (_, i) => ({ ...album.tracks[i % 3], id: `${album.id}-track-${i}`, trackNumber: i + 1, relativePath: `synthetic/${album.id}/${i}.flac` }))
  fs.writeFileSync(path.join(out, 'fixtures', 'library-album-layout.json'), JSON.stringify(library, null, 2))
  const c = await openCase('album-layout', { library, reduced: true }, [390, 844])
  const records = []
  const shot = async name => {
    c.w.webContents.invalidate(); await sleep(900)
    const layout = await c.js(`(${readLayout.toString()})()`)
    assert.equal(layout.selected, 'album-0000')
    records.push({ name, ...layout })
    await c.shot(name)
  }
  const scroll = async delta => {
    const p = await c.js('(()=>{const r=document.querySelector("#album-detail-content").getBoundingClientRect();return{x:Math.round(r.x+r.width*.5),y:Math.round(r.y+r.height*.65)}})()')
    c.w.webContents.sendInputEvent({ type: 'mouseMove', ...p })
    c.w.webContents.sendInputEvent({ type: 'mouseWheel', ...p, deltaX: 0, deltaY: delta, canScroll: true })
    await sleep(500)
  }
  await c.key('.rhine-loading', 'Enter'); await c.ready()
  await c.click('[data-action="open"]'); await c.until('rhineMusic.presentation.phase==="detail" && document.querySelector("#music-detail").dataset.transition==="open"')
  await shot('portrait-day-tracks')
  await scroll(-520); assert.ok(await c.js('document.querySelector("#album-detail-content").scrollTop>200'))
  await shot('portrait-day-tracks-scroll')
  await scroll(5000); await c.click('#tab-about'); await shot('portrait-day-about')
  await scroll(-550); assert.ok(await c.js('document.querySelector("#album-detail-content").scrollTop>200'))
  await shot('portrait-day-about-scroll')
  await c.click('.theme-switch button[data-theme="night"]'); await shot('portrait-night-about-scroll')
  const saved = await c.js('document.querySelector("#album-detail-content").scrollTop')
  await c.click('#open-lyrics'); await c.until('document.querySelector("#music-lyrics").dataset.transition==="open"')
  await shot('portrait-night-lyrics')
  await c.click('[data-action="close-lyrics"]'); await c.until('rhineMusic.presentation.content==="album" && rhineMusic.presentation.phase==="detail"')
  await shot('portrait-night-about-return')
  const restored = await c.js('document.querySelector("#album-detail-content").scrollTop')
  assert.ok(Math.abs(saved - restored) < 2, `Album scroll was not restored: ${saved} -> ${restored}`)
  await scroll(5000); await c.click('#tab-tracks'); await shot('portrait-night-tracks')
  c.w.setContentSize(1440, 960); await shot('desktop-night-tracks')
  await c.key('#album-detail-content', 'Escape'); await c.until('rhineMusic.presentation.phase==="archive"')
  const calls = await c.parent('reference.snapshot().calls')
  assert.ok(!calls.some(row => ['player.play', 'player.toggle'].includes(row.method)))
  await c.finish({ records, noAudioPlayback: true, hidden: true, wheelInput: true, checks: { aboutScrollRestored: true, escapedToShelf: true }, scope: 'Portrait Album actual DOM/CSS, scroll, tracks/about, day/night and Lyrics return; same PNG covers as optical evidence' })
}
