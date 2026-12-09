'use strict'
const { execFileSync } = require('node:child_process')
const { writeFileSync } = require('node:fs')
const { join } = require('node:path')
const { evaluate } = require('./theme-visual-regression.cjs')
const { compareFiles } = require('./gpui-pixel-diff.cjs')
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))

module.exports = async function playlistParity(context) {
  const {
    cdp,
    capture,
    candidateWindow,
    referenceWindow,
    readCandidateState,
    captureOne,
    until,
    output,
    env
  } = context
  const native = (args) =>
    execFileSync(capture, args.map(String), { env, windowsHide: true, timeout: 15000 })
  const click = async (id) => {
    const box = await until(
      () => readCandidateState()?.elements?.[id]?.find((r) => r[2] > 0 && r[3] > 0),
      id
    )
    native([
      '--client-click',
      candidateWindow.hwnd,
      candidateWindow.pid,
      Math.round(((box[0] + box[2] / 2) * candidateWindow.dpi) / 96),
      Math.round(((box[1] + box[3] / 2) * candidateWindow.dpi) / 96)
    ])
    await sleep(180)
  }
  await evaluate(
    cdp,
    `(()=>{const menu=document.querySelector('.menu-btn');if(menu?.getAttribute('aria-expanded')!=='true')menu?.click()})()`
  )
  await until(
    async () => await evaluate(cdp, `!!document.querySelector('[data-page-id="playlists"]')`),
    'reference playlist navigation'
  )
  await evaluate(cdp, `document.querySelector('[data-page-id="playlists"]').click()`)
  await until(
    async () => await evaluate(cdp, `!!document.querySelector('.playlist-library')`),
    'reference playlist page'
  )
  if (!readCandidateState().menuOpen) await click('tb-menu')
  if (!readCandidateState()?.expandedGroups?.includes('local-library'))
    await click('nav-group-local-library')
  await click('nav-child-playlists')
  await until(() => readCandidateState()?.localRoute === 'playlists', 'native playlist page')
  const newReference = () =>
    evaluate(
      cdp,
      `Array.from(document.querySelectorAll('.library-actions button')).find(e=>e.textContent.trim()==='新建歌单').click()`
    )
  await newReference()
  await until(
    async () => await evaluate(cdp, `!!document.querySelector('.create-dialog input')`),
    'reference create input'
  )
  await evaluate(
    cdp,
    `(()=>{const input=document.querySelector('.create-dialog input');input.value='夜间收藏';input.dispatchEvent(new Event('input',{bubbles:true}));document.querySelector('.create-dialog .primary').click()})()`
  )
  await until(
    async () =>
      await evaluate(
        cdp,
        `document.querySelector('.card-copy strong')?.textContent==='夜间收藏'&&!document.querySelector('.create-dialog')`
      ),
    'reference durable create'
  )
  await click('pl-new-btn')
  await until(() => readCandidateState()?.dialog === '新建歌单', 'native create dialog')
  native(['--text', candidateWindow.hwnd, candidateWindow.pid, '夜间收藏'])
  await click('dlg-confirm')
  await until(
    () =>
      !readCandidateState()?.dialog &&
      readCandidateState()?.playlists?.some((p) => p.title === '夜间收藏' && p.track_count === 0),
    'native durable create'
  )
  const referenceNames = await evaluate(
    cdp,
    `Array.from(document.querySelectorAll('.card-copy strong')).map(e=>e.textContent)`
  )
  const candidateNames = readCandidateState().playlists.map((p) => p.title)
  if (JSON.stringify(referenceNames) !== JSON.stringify(candidateNames))
    throw Error('Playlist data/order differ: ' + JSON.stringify({ referenceNames, candidateNames }))
  const scenes = []
  const pair = async (name) => {
    await evaluate(
      cdp,
      'document.activeElement?.blur();document.getAnimations().filter(a=>Number.isFinite(a.effect.getComputedTiming().endTime)).forEach(a=>a.finish())'
    )
    if (name === 'playlist-create')
      native(['--key', candidateWindow.hwnd, candidateWindow.pid, 'tab'])
    else
      native([
        '--client-click',
        candidateWindow.hwnd,
        candidateWindow.pid,
        Math.round((1100 * candidateWindow.dpi) / 96),
        Math.round((250 * candidateWindow.dpi) / 96)
      ])
    await sleep(500)
    if (
      name === 'playlist-create' &&
      (!readCandidateState()?.dialog ||
        !(await evaluate(cdp, `!!document.querySelector('.create-dialog')`)))
    )
      throw Error('create dialog changed before capture')
    const captures = []
    for (const suffix of ['', '-repeat']) {
      captures.push(captureOne(referenceWindow, 'electron-' + name + suffix))
      captures.push(captureOne(candidateWindow, 'gpui-' + name + suffix))
    }
    const comparison = compareFiles(
      join(output, 'electron-' + name + '.png'),
      join(output, 'gpui-' + name + '.png'),
      join(output, name + '-comparison')
    )
    const referenceStable = compareFiles(
      join(output, 'electron-' + name + '.png'),
      join(output, 'electron-' + name + '-repeat.png'),
      join(output, name + '-reference-stability')
    ).passed
    const candidateStable = compareFiles(
      join(output, 'gpui-' + name + '.png'),
      join(output, 'gpui-' + name + '-repeat.png'),
      join(output, name + '-candidate-stability')
    ).passed
    const pointerStable = captures.every(
      (c) => c.pointer.x === captures[0].pointer.x && c.pointer.y === captures[0].pointer.y
    )
    const sceneStable =
      name !== 'playlist-create' ||
      (readCandidateState()?.dialog === '新建歌单' &&
        (await evaluate(cdp, `!!document.querySelector('.create-dialog')`)))
    scenes.push({
      name,
      ...comparison,
      referenceStable,
      candidateStable,
      pointerStable,
      sceneStable,
      captures
    })
    const selectors = [
      '.side-menu',
      '.menu-items',
      '.menu-nav',
      '.menu-item',
      '.menu-group-toggle',
      '.item-label',
      '.item-icon',
      '.menu-children',
      '.menu-child',
      '.menu-bottom',
      '.menu-separator',
      '.menu-toolbar',
      '.title-bar',
      '.menu-btn',
      '.title-bar-icon',
      '.player-bar',
      '.playlist-library',
      '.library-header',
      'h1',
      '.library-actions',
      '.library-actions button',
      '.library-toolbar',
      '.library-toolbar label',
      '.library-toolbar input',
      '.playlist-grid',
      '.playlist-card',
      '.card-open',
      '.card-cover',
      '.card-copy',
      '.card-kind',
      '.card-copy strong',
      '.card-copy small',
      '.card-actions',
      '.create-overlay',
      '.create-dialog',
      '.create-dialog h2',
      '.create-dialog input',
      '.create-dialog footer'
    ]
    const metrics = await evaluate(
      cdp,
      `(()=>{const selectors=${JSON.stringify(selectors)};return {width:innerWidth,height:innerHeight,scale:devicePixelRatio,body:document.body.innerText,elements:Object.fromEntries(selectors.map(key=>{const el=document.querySelector(key);if(!el)return[key,null];const style=getComputedStyle(el);return[key,{rect:el.getBoundingClientRect().toJSON(),styles:Object.fromEntries(['fontFamily','fontSize','fontWeight','lineHeight','color','backgroundColor','border','borderRadius','padding','gap','height','width','margin','boxShadow'].map(k=>[k,style[k]]))}]}))}})()`
    )
    writeFileSync(join(output, name + '-layout.json'), JSON.stringify(metrics, null, 2))
    writeFileSync(
      join(output, name + '-native.json'),
      JSON.stringify(readCandidateState(), null, 2)
    )
  }
  await pair('playlist-library')
  await newReference()
  await click('pl-new-btn')
  await until(() => readCandidateState()?.dialog === '新建歌单', 'native second create dialog')
  await pair('playlist-create')
  const valid = scenes.every(
    (s) => s.referenceStable && s.candidateStable && s.pointerStable && s.sceneStable
  )
  const report = {
    strictAcceptance: valid && scenes.every((s) => s.passed),
    valid,
    scenes,
    reference: { ...referenceWindow, ...scenes[0].captures[0] },
    candidate: { ...candidateWindow, ...scenes[0].captures[1] },
    mouseRepositioned: env.TWILIGHT_CAPTURE_KEEP_POINTER !== '1'
  }
  writeFileSync(join(output, 'playlist-report.json'), JSON.stringify(report, null, 2))
  console.log(JSON.stringify(report, null, 2))
  process.exitCode = !valid ? 2 : report.strictAcceptance ? 0 : 1
}
