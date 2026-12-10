// The real provider is installed into both isolated hosts by gpui-app-parity.
// Use native HWND input for the GPUI surface and Vue's actual rendered buttons in Electron.
const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')
const { execFileSync } = require('node:child_process')
const { evaluate } = require('./theme-visual-regression.cjs')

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
  const ref = (expr) => evaluate(cdp, expr)
  const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
  const record = (key, data) =>
    fs.writeFileSync(path.join(output, key + '.json'), JSON.stringify(data, null, 2))
  const doc = () => ui()?.discoveryPages
  const ready = (pred) => {
    const s = doc()
    return s && !s.busy && pred(s) && s
  }
  const client = (mode, ...args) =>
    execFileSync(capture, [mode, String(nw.hwnd), String(nw.pid), ...args.map(String)], {
      env,
      windowsHide: true
    })
  const hits = []
  const hit = async (key) => {
    let b = await until(() => ui()?.elements?.[key]?.[0], 'native ' + key, 12000)
    const scale = nw.dpi / 96
    const h = ui().height
    for (
      let i = 0;
      !key.startsWith('tb-') &&
      !key.startsWith('nav-') &&
      i < 12 &&
      (b[1] + Math.min(b[3] / 2, 36) < 48 || b[1] + Math.min(b[3] / 2, 36) >= h - 78);
      i++
    ) {
      const y = b[1] + Math.min(b[3] / 2, 36),
        delta = y < 48 ? 600 : -Math.max(360, Math.min(2160, Math.round((y - h * 0.55) / 80) * 120))
      client('--scroll', Math.round(600 * scale), Math.round(h * 0.67 * scale), delta)
      await sleep(230)
      b = await until(() => ui()?.elements?.[key]?.[0], 'native visible ' + key, 4000)
    }
    const coords = [
      Math.round((b[0] + b[2] / 2) * scale),
      Math.round((b[1] + Math.min(b[3] / 2, 36)) * scale)
    ]
    if (key.startsWith('disc-') || key.startsWith('stream-')) {
      // GPUI hit-testing/hover uses the real window-relative cursor; the Electron and
      // GPUI clients alternate foreground ownership throughout this workflow.
      client('--prepare-only', Math.round(ui().width * scale), Math.round(h * scale))
      const mouse = JSON.parse(client('--hover', ...coords).toString())
      if (!mouse.pointsAtTarget)
        throw Error('Native target obscured: ' + key + ' ' + JSON.stringify(mouse))
      hits.push({ key, b, coords, mouse })
      client('--click', ...coords)
    } else client('--client-click', ...coords)
  }
  const sourceClick = async (sel, text) =>
    until(
      () =>
        ref(
          '(()=>{const list=[...document.querySelectorAll(' +
            JSON.stringify(sel) +
            ')];const el=' +
            (text
              ? 'list.find(e=>e.textContent.trim()===' + JSON.stringify(text) + ')'
              : 'list[0]') +
            ';if(!el)return false;el.click();return true})()'
        ),
      'Electron ' + sel + ' ' + (text ?? ''),
      10000
    )
  const pair = async (name) => {
    if (process.env.TWILIGHT_GPUI_STREAM_INPUT_ONLY === '1') return
    await sleep(550)
    captureOne(sw, 'electron-' + name)
    captureOne(nw, 'gpui-' + name)
  }
  const nav = async (route) => {
    await ref(
      "if(!document.querySelector('[data-page-id=" +
        route +
        "]')?.getClientRects().length){document.querySelector('[aria-label=展开导航]')?.click();document.querySelector('.menu-group-toggle[aria-label=流媒体音乐][aria-expanded=false]')?.click()}true"
    )
    await sourceClick('[data-page-id="' + route + '"]')
    await ref(
      "if(document.querySelector('.menu-btn')?.getAttribute('aria-expanded')==='true')document.querySelector('.menu-btn').click();true"
    )
    if (!ui().menuOpen) await hit('tb-menu')
    if (!ui().expandedGroups?.includes('streaming')) await hit('nav-group-streaming')
    await hit('nav-child-' + route)
    await until(() => ui()?.page === route, 'native route ' + route, 10000)
    if (ui().menuOpen) await hit('tb-menu')
  }
  const back = async () => {
    await ref(
      "document.activeElement?.blur();window.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true,cancelable:true}));true"
    )
    await hit('tb-back')
  }
  const queue = async (total, index) => {
    const native = await until(
      () => ui()?.queue?.total === total && ui().queue.current_index === index && ui().queue,
      'native real queue ' + total + '@' + index,
      18000
    )
    const source = await until(
      () =>
        ref(
          'window.__discoveryQueue?.total===' +
            total +
            '&&window.__discoveryQueue?.index===' +
            index +
            '&&window.__discoveryQueue'
        ),
      'Electron real queue ' + total + '@' + index,
      18000
    )
    return { native, source }
  }
  try {
    await ref(
      "window.api.core.onMessage(({message})=>{if(message.kind==='state'&&message.snapshot.queue){let {id,total,index}=message.snapshot.queue;window.__discoveryQueue={id,total,index}}});document.querySelector('dialog.metadata-setup[open] button')?.click();true"
    )
    if (ui()?.elements?.['consent-decline']) await hit('consent-decline')
    await nav('streaming-home')
    await until(
      () => ready((s) => s.provider === 'meridian' && s.sections === 3),
      'three native recommendation sections',
      15000
    )
    await until(
      () => ref("document.querySelector('.music-hero h2')?.textContent.includes('海岸日选')"),
      'Electron daily mix',
      15000
    )
    await pair('discovery-home')
    await sourceClick('.music-hero .music-hero-open')
    await hit('disc-home-view-0')
    await until(
      () => ref("document.querySelector('.detail-view')?.innerText.includes('Breakwater 1')"),
      'reference recommendation detail',
      10000
    )
    await until(
      () => ui()?.elements?.['stream-row-play-1']?.length,
      'native recommendation detail',
      10000
    )
    await pair('discovery-section')
    await until(
      () =>
        ref(
          "(()=>{const row=document.querySelectorAll('.stage-row .row-play-btn')[1];if(!row)return false;row.click();return true})()"
        ),
      'reference second recommendation'
    )
    await hit('stream-row-play-1')
    record('discovery-recommendation-play', await queue(225, 1))
    await back()
    await until(
      () => ready((s) => !s.detail) && ui().elements?.['disc-home-view-0']?.length,
      'recommendation back'
    )
    await nav('discover')
    await until(
      () => ready((s) => s.provider === 'meridian' && s.items === 30 && s.total === 64),
      'native public playlist page',
      12000
    )
    await until(
      () => ref("document.querySelectorAll('.disc-card').length===29"),
      'original public playlist page'
    )
    await pair('discovery-wall')
    await sourceClick('.disc-order-btn', '最新')
    await hit('disc-sort-new')
    await sourceClick('.disc-chip', '夜航')
    await hit('disc-tag-夜航')
    await until(
      () => ready((s) => s.newest && s.tag === '夜航' && s.items === 30),
      'native tag and order'
    )
    await until(
      () =>
        ref(
          "document.querySelector('.disc-title')?.textContent==='夜航'&&document.querySelector('.disc-order-btn.active')?.textContent.trim()==='最新'"
        ),
      'source tag and order'
    )
    await sourceClick('.disc-feature')
    await hit('disc-card-夜航-new-0')
    await until(
      () => ui()?.elements?.['stream-play-all']?.length,
      'native discovered playlist detail'
    )
    await until(
      () => ref("document.querySelector('.stage-row .row-play-btn')"),
      'source discovered playlist detail'
    )
    await sourceClick('.stage-row .row-play-btn')
    await hit('stream-row-play-0')
    record('discovery-playlist-play', await queue(211, 0))
    await back()
    await until(
      () => ready((s) => s.newest && s.tag === '夜航' && !s.detail),
      'native restores discovery filters'
    )
    await until(
      () => ref("document.querySelector('.disc-title')?.textContent==='夜航'"),
      'source restores discovery filter'
    )
    await sourceClick('.disc-hq')
    await hit('disc-hq')
    await until(() => ready((s) => s.hq && s.items === 2), 'native HQ first page')
    await sourceClick('.disc-more-btn')
    await hit('disc-more')
    await until(
      () => ready((s) => s.hq && s.items === 3 && !s.hasMore),
      'native HQ cursor append/dedup'
    )
    assert.equal(await ref("document.querySelectorAll('.disc-card').length"), 2)
    record('discovery-filters', {
      native: doc(),
      source: await ref("document.querySelector('.disc').innerText")
    })
    await pair('discovery-hq')
  } catch (e) {
    record('discovery-failure', {
      hits,
      native: ui(),
      source: await ref('document.body.innerText.slice(0,4000)')
    })
    client('--owned-surface', path.join(output, 'discovery-failure-native.png'))
    throw e
  }
}
