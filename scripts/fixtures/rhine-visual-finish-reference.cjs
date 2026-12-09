'use strict'
const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')

function readVisual() {
  const props = ['display', 'visibility', 'opacity', 'fontFamily', 'fontSize', 'fontWeight', 'lineHeight', 'letterSpacing', 'gap', 'paddingTop', 'paddingRight', 'paddingBottom', 'paddingLeft', 'marginTop', 'marginRight', 'marginBottom', 'marginLeft', 'width', 'height', 'maxWidth', 'gridTemplateColumns', 'overflow', 'whiteSpace', 'backgroundColor', 'backdropFilter', 'transform', 'clipPath']
  const box = r => [r.x, r.y, r.width, r.height]
  const read = e => {
    const s = getComputedStyle(e), texts = [], walker = document.createTreeWalker(e, NodeFilter.SHOW_TEXT)
    let n
    while ((n = walker.nextNode())) {
      if (!n.textContent.trim()) continue
      const range = document.createRange(); range.selectNodeContents(n)
      texts.push({ text: n.textContent, parent: n.parentElement.className, boxes: [...range.getClientRects()].map(box) })
    }
    return { text: e.textContent, box: box(e.getBoundingClientRect()), style: Object.fromEntries(props.map(k => [k, s[k]])), texts }
  }
  const selectors = ['.music-header', '.music-brand', '.music-brand strong', '.music-brand>span', '.music-brand i', '.music-topnav', '.music-topnav>button', '.music-topnav>button>svg', '.theme-switch', '.theme-switch>button', '.theme-switch>button>span', '.minimal-transport', '.minimal-transport>button', '#transport-track>span', '.music-view-toggle', '.music-view-toggle>svg', '.music-view-toggle>span', '.music-view-toggle>kbd', '.music-eyebrow', '.selection-rule', '#selection-code', '#selection-code-number', '#selection-format', '#selection-genre', '#selection-title', '#selection-title .music-title-slot', '#selection-title .music-title-face', '.music-detail', '#album-detail-content', '#album-detail-content>h1', '#album-detail-content .music-title-main', '#album-detail-content .music-title-translation', '.detail-artist', '.album-facts span', '.music-tabs', '.album-about>p', '.producer-section', '.producer-section p']
  const stage = document.querySelector('.music-app')
  return { viewport: [innerWidth, innerHeight], selected: window.rhineMusic.selectedAlbum.id, layout: stage.dataset.layout, transition: stage.dataset.transitionControl, phase: window.rhineMusic.presentation.phase, scroll: document.getElementById('album-detail-content').scrollTop, elements: Object.fromEntries(selectors.map(s => [s, [...document.querySelectorAll(s)].map(read)])) }
}

function shelfTitleState() {
  const title = document.getElementById('selection-title')
  const callout = title.closest('.album-callout')
  const probe = callout.querySelector('.music-title-probe')
  const music = window.rhineMusic
  const stats = music.stats()
  const box = node => {
    const r = node.getBoundingClientRect()
    return [r.x, r.y, r.width, r.height]
  }
  const read = node => {
    const css = getComputedStyle(node)
    return {
      text: node.textContent, box: box(node), kind: node.className,
      transform: css.transform, clip: css.clipPath, opacity: css.opacity
    }
  }
  const css = getComputedStyle(callout)
  const titleCss = getComputedStyle(title)
  const siblings = [...callout.children].filter(e => e !== title && e !== probe)
    .map(e => {
      const s = getComputedStyle(e)
      const height = s.display === 'none' ? 0 : e.getBoundingClientRect().height +
        parseFloat(s.marginTop) + parseFloat(s.marginBottom)
      return { id: e.id, className: e.className, height }
    })
  const budget = Math.max(28, callout.clientHeight - siblings.reduce((n, e) => n + e.height, 0) -
    parseFloat(css.paddingTop) - parseFloat(css.paddingBottom) -
    parseFloat(titleCss.marginTop) - parseFloat(titleCss.marginBottom))
  return {
    viewport: [innerWidth, innerHeight], phase: music.presentation.phase,
    selected: music.selectedAlbum.id, label: title.getAttribute('aria-label'),
    selectionPhase: stats.selectionPhase, placementSettled: stats.musicPlacement?.settled,
    lighting: stats.selectionLight?.experiment?.mode,
    budget, siblings, callout: box(callout), probeFont: getComputedStyle(probe).fontSize,
    box: box(title), slots: [...title.querySelectorAll('.music-title-slot')]
      .filter(node => getComputedStyle(node).visibility !== 'hidden')
      .map(node => ({
        ...read(node),
        faces: [...node.querySelectorAll('.music-title-face')].filter(face => face.textContent).map(read)
      })),
    activeAnimations: title.getAnimations({ subtree: true }).filter(a => a.pending ||
      (a.playState === 'running' && Number.isFinite(a.effect.getComputedTiming().endTime))).length
  }
}

module.exports = async function (openCase, sleep, out, followup = false) {
  const inputs = path.resolve(__dirname, '../../.cache/parity/batch101-20261129/rhine-motion-reference-r2/fixtures')
  const library = JSON.parse(fs.readFileSync(path.join(inputs, 'library-motion.json')))
  const album = library.albums[7]
  album.description = Array.from({ length: 5 }, (_, i) => `第 ${i + 1} 段：在晨雾中寻找方向，让微光穿过无声的海。每一次回声，都有新的坐标。The archive keeps a quiet record of space, texture and time.`).join('\n\n')
  for (let i = 0; i < 12; i++) fs.copyFileSync(path.join(inputs, `cover-${i}.png`), path.join(out, 'fixtures', `cover-${i}.png`))
  fs.writeFileSync(path.join(out, 'fixtures', 'library-visual-finish.json'), JSON.stringify(library, null, 2))
  const c = await openCase('visual-finish', { library, reduced: true, settings: true }, followup === 'settled-wide' ? [1711, 1079] : [1440, 960])
  await c.key('.rhine-loading', 'Enter'); await c.ready()
  if (followup === 'fonts') {
    assert.equal(c.w.isVisible(), false); assert.equal(c.w.isFocused(), false)
    const debug = c.w.webContents.debugger
    debug.attach('1.3')
    const fonts = {}
    try {
      await debug.sendCommand('DOM.enable')
      await debug.sendCommand('CSS.enable')
      const { root } = await debug.sendCommand('DOM.getDocument', { depth: -1, pierce: true })
      const { nodeId: frameId } = await debug.sendCommand('DOM.querySelector', { nodeId: root.nodeId, selector: '#guest' })
      const { node: frame } = await debug.sendCommand('DOM.describeNode', { nodeId: frameId, depth: 1, pierce: true })
      assert.ok(frame.contentDocument?.nodeId, 'missing original iframe document')
      for (const selector of ['.music-view-toggle', '.music-view-toggle>kbd']) {
        const { nodeId } = await debug.sendCommand('DOM.querySelector', { nodeId: frame.contentDocument.nodeId, selector })
        assert.ok(nodeId, `missing ${selector}`)
        fonts[selector] = await debug.sendCommand('CSS.getPlatformFontsForNode', { nodeId })
      }
    } finally { debug.detach() }
    await c.finish({ hidden: true, fonts, records: [{ name: 'overview-fonts', ...await c.js(`(${readVisual.toString()})()`) }], checks: { actualPlatformFonts: true, existingSourceImagesReused: true } })
    return
  }
  for (let i = 0; i < 7; i++) { await c.key('#music-browse', 'ArrowDown'); await sleep(120) }
  const records = []
  if (followup === 'settled' || followup === 'settled-wide') {
    const viewports = followup === 'settled-wide'
      ? [['large-fresh', 1711, 1079], ['desktop-fields', 1440, 960], ['large-from-desktop', 1711, 1079]]
      : [['desktop-fields', 1440, 960], ['compact-header', 1100, 700], ['narrow-header', 700, 390], ['portrait-header', 390, 844], ['large-header', 1711, 1079]]
    for (const [name, width, height] of viewports) {
      c.w.setContentSize(width, height)
      const start = Date.now()
      let stable = 0, signature = null, title
      while (Date.now() - start < 6000 && stable < 4) {
        await sleep(140)
        title = await c.js(`(${shelfTitleState.toString()})()`)
        const fit = title.viewport[0] === width && title.viewport[1] === height &&
          title.selected === album.id && title.label === album.title && title.phase === 'archive' &&
          title.selectionPhase === 'settled' && title.placementSettled && title.lighting === 'baseline' &&
          title.activeAnimations === 0 && title.slots.length > 0
        const next = fit ? JSON.stringify(title) : null
        stable = next === null ? 0 : next === signature ? stable + 1 : 1
        signature = next
      }
      assert.equal(stable, 4, `${name}: shelf title did not settle: ${JSON.stringify(title)?.slice(0, 300)}`)
      records.push({ name, settledMs: Date.now() - start, title, ...await c.js(`(${readVisual.toString()})()`) })
      await c.shot(name)
      fs.writeFileSync(path.join(out, 'visual-finish', 'progress.json'), JSON.stringify(records, null, 2))
    }
    await c.finish({ records, hidden: true, checks: { referenceTitleAndGeometrySettled: true } })
    return
  }
  const shot = async (name, width, height) => {
    if (width) c.w.setContentSize(width, height)
    await sleep(500)
    const data = await c.js(`(${readVisual.toString()})()`)
    assert.ok(data.selected)
    records.push({ name, ...data })
    if (followup !== 'controls') await c.shot(name)
    fs.writeFileSync(path.join(out, 'visual-finish', 'progress.json'), JSON.stringify(records, null, 2))
  }
  if (followup === 'controls') {
    // Read missing computed styles; reuse the already accepted source PNGs.
    for (const [name, width, height] of [['desktop-fields', 1440, 960], ['compact-header', 1100, 700], ['narrow-header', 700, 390], ['portrait-header', 390, 844], ['large-header', 1711, 1079]]) await shot(name, width, height)
    c.w.setContentSize(1440, 960); await sleep(500)
    await c.click('[data-action=open]'); await c.until('rhineMusic.presentation.phase==="detail"')
    await shot('desktop-album')
    await c.click('.theme-switch [data-theme=night]'); await shot('desktop-album-night')
    await shot('portrait-album-night', 390, 844)
    await c.finish({ records, hidden: true, checks: { computedStylesOnly: true, existingSourceImagesReused: true } })
    return
  }
  if (followup === 'large') {
    await shot('large-header', 1711, 1079)
    await c.finish({ records, hidden: true, checks: { nativeActualViewportMatched: true } })
    return
  }
  if (followup) {
    await shot('large-header', 1800, 1100)
    await shot('tight-header', 350, 760)
    c.w.setContentSize(1440, 960); await sleep(500)
    await c.click('#transport-track'); await c.until('window.rhineMusic.presentation.phase==="detail" && window.rhineMusic.selectedAlbum.id==="album-0000"')
    await shot('current-track-located')
    assert.equal(await c.js('document.querySelector(".detail-album-navigation").hidden'), false)
    await c.click('[data-action=next]'); await c.until('window.rhineMusic.selectedAlbum.id==="album-0001" && window.rhineMusic.presentation.phase==="detail"')
    await shot('shared-artist-next')
    await c.finish({ records, hidden: true, checks: { largeAndTightHeader: true, currentTrackLocatesAlbum: true, sharedArtistNavigation: true } })
    return
  }
  await shot('desktop-fields', 1440, 960)
  await shot('compact-header', 1100, 700)
  await shot('narrow-header', 700, 390)
  await shot('portrait-header', 390, 844)
  await c.click('[data-action=settings]'); await c.click('#show-song-transition-control'); await c.click('[data-action=close-panel]')
  await shot('portrait-transition-off')
  await shot('narrow-transition-off', 700, 390)
  await c.click('[data-action=settings]'); await c.click('#show-song-transition-control'); await c.click('[data-action=close-panel]')
  c.w.setContentSize(390, 844); await sleep(500)
  await c.click('[data-action=open]'); await c.until('rhineMusic.presentation.phase==="detail"')
  await shot('portrait-album')
  await c.click('#tab-about'); await shot('portrait-about')
  await c.click('#tab-tracks'); await shot('desktop-album', 1440, 960)
  await c.click('#tab-about'); await shot('desktop-about')
  const calls = await c.parent('reference.snapshot().calls')
  assert.ok(!calls.some(c => ['player.play', 'player.toggle'].includes(c.method)))
  await c.finish({ records, hidden: true, checks: { noAudioPlayback: true, originalCssAndRanges: true } })
}
