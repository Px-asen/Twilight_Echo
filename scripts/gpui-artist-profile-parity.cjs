'use strict'
const fs = require('node:fs'),
  path = require('node:path'),
  assert = require('node:assert/strict'),
  { execFileSync } = require('node:child_process')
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
  const ref = (s) => evaluate(cdp, s),
    sleep = (ms) => new Promise((r) => setTimeout(r, ms)),
    proof = JSON.parse(fs.readFileSync(path.join(output, 'artist-fixture.json'), 'utf8'))
  const write = (name, v) =>
    fs.writeFileSync(path.join(output, name + '.json'), JSON.stringify(v, null, 2))
  const n = () => ui()?.artistProfile
  const ready = (f) => {
    const a = n()
    return a && !a.busy && f(a) && a
  }
  const native = (cmd, ...a) =>
    execFileSync(capture, [cmd, String(nw.hwnd), String(nw.pid), ...a.map(String)], {
      env,
      windowsHide: true,
      timeout: 12000
    })
  const coords = (key) => ui()?.elements?.[key]?.[0]
  const hits = []
  const hit = async (key) => {
    const content = !key.startsWith('tb-') && !key.startsWith('nav-'),
      scale = nw.dpi / 96
    // Frame coordinates while the side navigation is open are shifted by one album card.
    // Preparing/moving a window after sampling those rectangles invalidates the click.
    if (content) {
      await until(() => ui() && !ui().menuOpen, 'navigation fully closed before ' + key)
      native('--prepare-only', Math.round(ui().width * scale), Math.round(ui().height * scale))
    }
    let rect = await until(() => coords(key), 'native ' + key, 12000)
    const h = ui().height
    if (content) {
      for (let iteration = 0; iteration < 18; iteration++) {
        const y = rect[1] + Math.min(rect[3] / 2, 29)
        if (y >= 48 && y < h - 83) break
        const delta =
          Math.sign(h * 0.51 - y) *
          Math.max(120, Math.min(1680, Math.round(Math.abs(y - h * 0.51) / 70) * 120))
        native('--scroll', Math.round(640 * scale), Math.round(h * 0.63 * scale), delta)
        await sleep(190)
        rect = await until(() => coords(key), 'visible ' + key, 3600)
      }
      const deadline = Date.now() + 5000
      let stable = 0
      while (Date.now() < deadline && stable < 2) {
        await sleep(135)
        const next = coords(key)
        if (!next) continue
        stable = next.every((v, i) => Math.abs(v - rect[i]) < 0.5) ? stable + 1 : 0
        rect = next
      }
    }
    const point = [
      Math.round((rect[0] + rect[2] * 0.5) * scale),
      Math.round((rect[1] + Math.min(rect[3] / 2, 29)) * scale)
    ]
    const cursor = JSON.parse(native('--hover', ...point).toString())
    if (!cursor.pointsAtTarget)
      throw Error('Foreground covers ' + key + ' ' + JSON.stringify(cursor))
    hits.push({ key, rect, point, cursor, menuOpen: ui().menuOpen })
    if (key.startsWith('sl-artist-name-')) {
      const cards = Object.fromEntries(
        Object.entries(ui().elements).filter(([id]) => id.startsWith('sl-artist-name-'))
      )
      write('artist-grid-before-click', {
        width: ui().width,
        height: h,
        scale,
        cards,
        click: hits.at(-1)
      })
      native('--owned-surface', path.join(output, 'gpui-artist-grid-before-click.png'))
    }
    native('--click', ...point)
  }
  const srcButton = (area, text) =>
    until(
      () =>
        ref(
          '(()=>{let b=[...document.querySelectorAll(' +
            JSON.stringify(area + ' button') +
            ')].find(b=>b.textContent.trim()===' +
            JSON.stringify(text) +
            '&&!b.disabled);if(!b)return false;b.click();return true})()'
        ),
      'source ' + text,
      12000
    )
  const body = () =>
    ref("document.querySelector('.artist-detail-page')?.innerText??document.body.innerText")
  const pair = async (name) => {
    // Window and delegated content have independent scroll owners on each platform.
    // The source disclosure is clicked through DOM; the native pointer had scrolled down
    // to the editor. Compare the same content origin, not the last interaction position.
    const sourceAnchor = name.endsWith('overview')
      ? '.artist-portrait'
      : '.artist-manage-disclosure'
    const nativeKey = name.endsWith('overview') ? 'artist-portrait' : 'artist-manage'
    await ref(
      `(()=>{const a=document.querySelector(${JSON.stringify(sourceAnchor)});if(!a)return false;let p=a.parentElement;while(p&&!(p.scrollHeight>p.clientHeight&&/(auto|scroll)/.test(getComputedStyle(p).overflowY)))p=p.parentElement; const sc=p||document.scrollingElement;sc.scrollTop=0;return true})()`
    )
    const scale = nw.dpi / 96
    native('--prepare-only', Math.round(ui().width * scale), Math.round(ui().height * scale))
    for (let pass = 0; pass < 5; pass++) {
      native(
        '--scroll',
        Math.round(ui().width * 0.63 * scale),
        Math.round(ui().height * 0.55 * scale),
        2160
      )
      await sleep(280)
      if (coords('artist-portrait')?.[1] >= 34) break
    }
    await until(() => {
      const r = coords('artist-portrait')
      return r && r[1] >= 32 && r[1] + r[3] <= ui().height - 76
    }, 'portrait fully visible at top')
    if (!name.endsWith('overview')) {
      await ref(
        `document.querySelector('.artist-manage-disclosure').scrollIntoView({block:'start',behavior:'instant'});true`
      )
      const x = Math.round(ui().width * 0.63 * scale),
        y = Math.round(ui().height * 0.6 * scale)
      for (let i = 0; i < 12; i++) {
        const r = coords(nativeKey)
        if (!r || r[1] <= 130) break
        native('--scroll', x, y, -120)
        await sleep(175)
      }
    }
    write(name + '-viewport', {
      native: coords(nativeKey),
      source: await ref(
        `document.querySelector(${JSON.stringify(sourceAnchor)}).getBoundingClientRect().toJSON()`
      ),
      portrait: coords('artist-portrait')
    })
    await sleep(500)
    captureOne(sw, 'electron-' + name)
    captureOne(nw, 'gpui-' + name)
  }
  const sourceNav = async () => {
    await ref(
      "document.querySelector('dialog.metadata-setup[open] button')?.click();if(!document.querySelector('[data-page-id=artists]')?.getClientRects().length){document.querySelector('[aria-label=展开导航]')?.click();document.querySelector('.menu-group-toggle[aria-label=音乐库][aria-expanded=false]')?.click()}true"
    )
    await until(
      () =>
        ref(
          "(()=>{let b=document.querySelector('[data-page-id=artists]');if(!b)return false;b.click();return true})()"
        ),
      'source artists'
    )
    await ref(
      "if(document.querySelector('.menu-btn')?.getAttribute('aria-expanded')==='true')document.querySelector('.menu-btn').click();true"
    )
  }
  const open = async () => {
    await until(
      () =>
        ref(
          "(()=>{let b=[...document.querySelectorAll('.artist-card')].find(e=>e.innerText.includes('Echo Quartet'));if(!b)return false;b.click();return true})()"
        ),
      'source artist tile'
    )
    await hit('sl-artist-name-Echo Quartet')
    await until(
      () => ready((a) => a.name === 'Echo Quartet' && a.revision !== null),
      'native identity read',
      16000
    )
    await until(
      () =>
        ref(
          "document.querySelector('#local-artist-title')?.textContent==='Echo Quartet'&&!document.querySelector('.artist-overview[aria-busy=true]')"
        ),
      'original artist detail',
      12000
    )
  }
  const disclosure = async (enabled) => {
    await ref(
      "(()=>{let e=document.querySelector('details.artist-manage-disclosure');if(e.open!==" +
        String(enabled) +
        ")e.querySelector('summary').click();return true})()"
    )
    if (n().manager !== enabled) await hit('artist-manage')
    await until(() => n().manager === enabled, 'manager state')
  }
  const input = async (selector) => {
    const r = await cdp.send('DOM.getDocument')
    const { nodeId } = await cdp.send('DOM.querySelector', { nodeId: r.root.nodeId, selector })
    assert(nodeId)
    await cdp.send('DOM.setFileInputFiles', {
      nodeId,
      files: [path.join(output, 'artist-portrait.png')]
    })
  }
  try {
    await ref(
      "window.api.core.onMessage(({message})=>{if(message.kind==='state'&&message.snapshot.queue){const {total,index}=message.snapshot.queue;window.__artistActualQueue={total,index}}});true"
    )
    await sourceNav()
    if (ui()?.elements?.['consent-decline']) await hit('consent-decline')
    if (!ui().menuOpen) await hit('tb-menu')
    if (!ui().expandedGroups?.includes('local-library')) await hit('nav-group-local-library')
    await hit('nav-child-artists')
    await until(() => ui()?.page === 'artists', 'native artists grid')
    if (ui().menuOpen) await hit('tb-menu')
    await until(() => ui()?.page === 'artists' && !ui().menuOpen, 'closed native artist navigation')
    await open()
    assert.equal(n().shared, true)
    assert.equal(n().introOrigin, null)
    assert(!(await body()).includes(proof.biography))
    assert(!(await body()).includes('另一条同名来源的私人笔记。'))
    await disclosure(true)
    await srcButton('.artist-manager', '编辑当前条目')
    await hit('artist-edit-current')
    await until(
      () =>
        ready(
          (a) =>
            !a.shared &&
            a.subject === proof.id &&
            a.introOrigin === 'manual' &&
            a.portrait === 'manual'
        ),
      'native explicit source and personal image'
    )
    await until(
      () =>
        ref(
          "document.querySelector('.artist-biography-text')?.textContent.includes('Echo Quartet 从海岸')"
        ),
      'original personal biography'
    )
    await disclosure(false)
    await pair('artist-profile-overview')
    write('artist-profile-identity', {
      source: await body(),
      native: n(),
      chosen: proof.id,
      other: proof.other
    })
    await disclosure(true)
    await srcButton('.introduction-editor', '清空介绍')
    await hit('artist-clear-text')
    await srcButton('.introduction-editor', '确认清空')
    await hit('artist-confirm')
    await until(
      () => ready((a) => a.introOrigin === null && !a.editing && a.revision > proof.revision),
      'native clear just this source'
    )
    await until(
      () => ref("!document.querySelector('.artist-biography-text')"),
      'original hides manual introduction'
    )
    await srcButton('.introduction-editor', '恢复自动')
    await hit('artist-reset-text')
    await srcButton('.introduction-editor', '确认恢复自动')
    await hit('artist-confirm')
    await until(
      () => ready((a) => !a.editing && a.revision === proof.revision + 2),
      'native reset text'
    )
    await srcButton('.artist-manager', '隐藏资料图片')
    await hit('artist-clear-image')
    await srcButton('.artist-manager', '确认隐藏')
    await hit('artist-confirm')
    await until(
      () => ready((a) => a.portrait === null && a.revision === proof.revision + 3),
      'native hides portrait'
    )
    await until(
      () =>
        ref(
          "document.querySelector('.artist-portrait-placeholder')?.textContent.includes('已隐藏')"
        ),
      'source hides portrait'
    )
    await srcButton('.artist-manager', '恢复自动图片')
    await hit('artist-reset-image')
    await srcButton('.artist-manager', '确认恢复自动图片')
    await hit('artist-confirm')
    await until(
      () => ready((a) => !a.editing && a.revision === proof.revision + 4),
      'native resets portrait'
    )
    await input('.artist-manager input[type=file]')
    await hit('artist-pick-image')
    execFileSync(
      'powershell.exe',
      [
        '-NoLogo',
        '-NoProfile',
        '-NonInteractive',
        '-ExecutionPolicy',
        'Bypass',
        '-File',
        path.join(__dirname, 'gpui-artwork-picker.ps1'),
        '-ProcessId',
        String(nw.pid),
        '-Selection',
        path.join(output, 'artist-portrait.png')
      ],
      { env, windowsHide: true, timeout: 20000 }
    )
    await until(
      () => ready((a) => a.editing === 'Picture') && coords('artist-confirm'),
      'native bitmap preview'
    )
    await srcButton('.artist-manager', '保存图片')
    await hit('artist-confirm')
    await until(
      () => ready((a) => a.portrait === 'manual' && a.revision === proof.revision + 5),
      'native personal bitmap persisted'
    )
    await until(
      () => ref("document.querySelector('.artist-portrait img')?.naturalWidth>0"),
      'original personal bitmap painted'
    )
    await pair('artist-profile-manager')
    await disclosure(false)
    await until(
      () =>
        ref(
          "(()=>{const e=document.querySelector('#artist-tab-songs');if(!e)return false;e.click();return true})()"
        ),
      'reference song section'
    )
    await hit('artist-tab-2')
    await until(
      () => ui()?.detailSection === 'artistDetail' && n()?.name === 'Echo Quartet',
      'native songs scope'
    )
    await hit('artist-tab-0')
    await ref("document.querySelector('#artist-tab-overview')?.click();true")
    await srcButton('.artist-hero-actions', '播放全部')
    await hit('artist-play-all')
    await until(
      () => ui()?.queue?.total === 2 && ui().queue.current_index === 0,
      'exact two artist recordings, not global six',
      16000
    )
    const originalQueue = await until(
      () =>
        ref(
          'window.__artistActualQueue?.total===2&&window.__artistActualQueue.index===0&&window.__artistActualQueue'
        ),
      'original exact artist queue',
      16000
    )
    const { DatabaseSync } = require('node:sqlite')
    const evidence = {}
    for (const [client, file] of [
      ['source', 'electron-profile/music-library.sqlite'],
      ['native', 'gpui-profile/data/twilight.sqlite']
    ]) {
      const db = new DatabaseSync(path.join(output, file), { readOnly: true })
      try {
        const picture = JSON.parse(
          db
            .prepare('SELECT payload FROM metadata_artwork_overrides WHERE entity_id=?')
            .get(proof.id).payload
        )
        assert.equal(picture.mode, 'value')
        assert.deepEqual(
          Buffer.from(picture.dataUrl.split(',')[1], 'base64'),
          fs.readFileSync(path.join(output, 'artist-portrait.png'))
        )
        assert.equal(
          db.prepare('SELECT payload FROM metadata_overrides WHERE entity_id=?').get(proof.id),
          undefined
        )
        const other = JSON.parse(
          db.prepare('SELECT payload FROM metadata_overrides WHERE entity_id=?').get(proof.other)
            .payload
        )
        assert.equal(other.value, '另一条同名来源的私人笔记。')
        evidence[client] = {
          pictureBytes: fs.statSync(path.join(output, 'artist-portrait.png')).size,
          otherNote: other.value,
          chosenTextOverride: null
        }
      } finally {
        db.close()
      }
    }
    write('artist-profile-receipt', {
      originalQueue,
      evidence,
      subject: proof.id,
      native: n(),
      source: await body(),
      queue: ui().queue
    })
  } catch (error) {
    write('artist-profile-failure', { hits, native: ui(), source: await body() })
    captureOne(nw, 'artist-profile-failure')
    throw error
  }
}
