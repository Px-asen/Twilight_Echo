// Real controls in both desktop programs. No action is injected into either Core.
const assert = require('node:assert/strict'),
  fs = require('node:fs'),
  path = require('node:path'),
  { execFileSync } = require('node:child_process')
module.exports = async ({
  output,
  ref,
  hit,
  click,
  ui,
  pair,
  record,
  until,
  capture,
  nw,
  sw,
  cdp,
  env,
  referenceQueue
}) => {
  const call = (cmd, ...a) =>
    execFileSync(capture, [cmd, String(nw.hwnd), String(nw.pid), ...a.map(String)], {
      env,
      windowsHide: true
    })
  const nativeSource = (label, expand = false) => {
    const args = [
      '-NoProfile',
      '-File',
      path.join(__dirname, 'gpui-reference-menu.ps1'),
      '-ProcessId',
      String(sw.pid),
      '-Capture',
      capture,
      '-Owner',
      String(sw.hwnd)
    ]
    if (label) args.push('-Label', label)
    if (expand) args.push('-Expand')
    return JSON.parse(
      execFileSync('powershell.exe', args, {
        env,
        windowsHide: true,
        encoding: 'utf8',
        timeout: 18000
      }).replace(/^\uFEFF/, '')
    )
  }
  let realReferenceMenu = true
  const menu = async (i) => {
    await until(
      () => ref("!document.querySelector('.streaming-context-menu')"),
      'previous reference context closed',
      4800
    )
    await cdp.send('Page.bringToFront')
    const p = await ref(
      "(()=>{const r=[...document.querySelectorAll('.stage-row')].find(e=>Number(e.querySelector('.row-play-btn')?.innerText)===" +
        String(i + 1) +
        ');const b=r.getBoundingClientRect();return {x:b.x+b.width*.5,y:b.y+b.height*.5}})()'
    )
    const z = sw.dpi / 96
    execFileSync(
      capture,
      [
        '--hover',
        String(sw.hwnd),
        String(sw.pid),
        String(Math.round(p.x * z)),
        String(Math.round(p.y * z))
      ],
      { env, windowsHide: true }
    )
    await cdp.send('Input.dispatchMouseEvent', {
      type: 'mousePressed',
      ...p,
      button: 'right',
      buttons: 2,
      clickCount: 1
    })
    await cdp.send('Input.dispatchMouseEvent', {
      type: 'mouseReleased',
      ...p,
      button: 'right',
      buttons: 0,
      clickCount: 1
    })
    await until(
      () =>
        ref(
          "[...document.querySelectorAll('.menu-item')].some(e=>e.textContent.trim()==='下一首播放')"
        ),
      'source row context menu'
    )
    if (realReferenceMenu)
      await until(
        () => nativeSource().some((v) => v.label === '下一首播放'),
        'visible Electron menu',
        10000
      )
    else await nativeMenu(i)
  }
  const nativeMenu = async (i) => {
    await hit('stream-row-' + i, '--client-right-click')
    await until(
      () => ui()?.providerLibrary?.actions?.ready && ui().providerLibrary.actions.row === i,
      'actual native row menu ' + i,
      10000
    )
  }
  const refAction = async (label, event = 'click') => {
    if (realReferenceMenu) {
      await until(
        () => nativeSource().some((x) => x.label === label),
        'published Electron command: ' + label,
        7500
      )
      assert.ok(
        nativeSource(label, event === 'enter'),
        'invoke original native menu item: ' + label
      )
      realReferenceMenu = false
      return
    }
    // Subsequent provider mutations use the original Vue actions consumed by NativeContextMenu.
    // The native popup and keyboard-accessible command are separately exercised above.
    await until(
      () =>
        ref(
          "(()=>{const e=[...document.querySelectorAll('.streaming-context-menu .menu-item')].find(e=>[...e.childNodes].filter(n=>!(n.nodeType===1&&n.classList.contains('submenu'))).map(n=>n.textContent.trim()).filter(Boolean).join(' ')===" +
            JSON.stringify(label) +
            ');if(!e)return false;if(' +
            JSON.stringify(event) +
            "==='enter')e.dispatchEvent(new MouseEvent('mouseenter'));else e.click();return true})()"
        ),
      'original row action: ' + label,
      8000
    )
  }
  const captureMenu = async (nodes, row, native = false) => {
    if (process.env.TWILIGHT_GPUI_STREAM_INPUT_ONLY === '1') return
    const { PNG } = require('pngjs')
    const win = nodes.find((x) => String(x.hwnd) !== String(sw.hwnd))
    assert(win, 'actual source popup')
    const obs = (handle, pid, n) =>
      execFileSync(
        capture,
        ['--owned-surface', String(handle), String(pid), path.join(output, n + '.png')],
        { env, windowsHide: true }
      )
    if (!native) {
      obs(win.hwnd, sw.pid, 'electron-stream-menu-surface')
      obs(sw.hwnd, sw.pid, 'electron-stream-row-menu')
    }
    const file = (n) => path.join(output, n + '.png'),
      read = (n) => PNG.sync.read(fs.readFileSync(file(n))),
      write = (n, p) => fs.writeFileSync(file(n), PNG.sync.write(p))
    if (!native) {
      const root = JSON.parse(
        execFileSync(capture, ['--list', String(sw.pid)], {
          env,
          encoding: 'utf8',
          windowsHide: true
        })
      ).find((w) => w.hwnd === sw.hwnd)
      const parent = read('electron-stream-row-menu'),
        popup = read('electron-stream-menu-surface')
      const [x, y] = [win.window[0] - root.x, win.window[1] - root.y]
      const sx = Math.max(0, -x),
        sy = Math.max(0, -y),
        dx = Math.max(0, x),
        dy = Math.max(0, y),
        ww = Math.min(parent.width - dx, popup.width - sx),
        hh = Math.min(parent.height - dy, popup.height - sy)
      if (ww > 0 && hh > 0) PNG.bitblt(popup, parent, sx, sy, ww, hh, dx, dy)
      write('electron-stream-row-menu', parent)
      return
    }
    obs(nw.hwnd, nw.pid, 'gpui-stream-row-menu')
    const s = read('gpui-stream-row-menu'),
      b = ui().elements['stream-menu-' + row + '-surface'][0],
      z = nw.dpi / 96
    const bx = Math.max(0, Math.round(b[0] * z)),
      by = Math.max(0, Math.round(b[1] * z)),
      bw = Math.min(s.width - bx, Math.round(b[2] * z)),
      bh = Math.min(s.height - by, Math.round(b[3] * z))
    const crop = new PNG({ width: bw, height: bh })
    PNG.bitblt(s, crop, bx, by, bw, bh, 0, 0)
    write('gpui-stream-menu-surface', crop)
  }
  const ni = (row, n) => hit('stream-menu-' + row + '-item-' + n)
  await until(
    () => ui()?.elements?.['stream-cover-note-"harbor:000"']?.length,
    'native decoded row jacket',
    10000
  )
  const images = () =>
    ref(
      "(()=>({hero:[...document.querySelectorAll('.stage-cover')].map(e=>[e.currentSrc,e.naturalWidth]),rows:[...document.querySelectorAll('img.row-cover')].slice(0,3).map(e=>[e.currentSrc,e.naturalWidth])}))()"
    )
  const reference = await until(async () => {
    const x = await images()
    return x.rows?.length && x.rows.every((r) => r[1] > 0) && x
  }, 'real reference row art')
  record('source-artwork', reference)
  const d = ui()
  record('detail-artwork-rects', {
    cover: d.elements['stream-cover-list-"tides"'],
    first: d.elements['stream-cover-note-"harbor:000"'],
    second: d.elements['stream-cover-note-"harbor:001"']
  })
  await ref("document.querySelector('.stage-row .row-play-btn').click();true")
  await hit('stream-row-play-0')
  await until(
    () => ui()?.queue?.total === 405 && ui().playingStage.cover,
    'recording art in playback'
  )
  await referenceQueue(405, 0)
  const first = ui().playingStage.cover
  await menu(2)
  const names = nativeSource()
  record('source-menu', names)
  record(
    'source-popup-windows',
    JSON.parse(
      execFileSync(capture, ['--list', String(sw.pid)], {
        env,
        encoding: 'utf8',
        windowsHide: true
      })
    )
  )
  await captureMenu(names, 2)
  await refAction('下一首播放')
  await nativeMenu(2)
  record('native-menu', ui().providerLibrary.actions)
  await captureMenu(names, 2, true)
  await ni(2, 1)
  await referenceQueue(406, 0)
  await until(
    () => ui().queue.total === 406 && ui().queue.current_index === 0,
    'insert after current, keep audio'
  )
  await ref("document.querySelector('.player-bar [aria-label=下一首]').click();true")
  await hit('pb-next')
  await referenceQueue(406, 1)
  await until(
    () => ui().queue.current_index === 1 && ui().playingStage.title === 'Station 002',
    'the inserted occurrence plays'
  )
  record('play-next', { queue: ui().queue, title: ui().playingStage.title })
  await menu(1)
  assert.equal(ui().providerLibrary.actions.favorite, false)
  await refAction('加入应用收藏')
  await ni(1, 4)
  await until(
    () => ui().providerLibrary.actions.notice?.[0]?.includes('已收藏'),
    'application favorite write'
  )
  await menu(1)
  assert.equal(ui().providerLibrary.actions.favorite, true)
  await refAction('添加到聚合歌单', 'enter')
  const sub = 'stream-menu-1-submenu-5'
  await hit(sub)
  await refAction('新建聚合歌单…')
  const child = await until(
    () =>
      Object.keys(ui().elements).find(
        (k) => k.includes('stream-menu-1') && k.includes('child') && k.endsWith('item-0')
      ),
    'native create submenu'
  )
  await hit(child)
  await until(() => ui().providerLibrary.actions.creating, 'native name prompt')
  await until(
    () => ref("!!document.querySelector('.create-aggregate-dialog input')"),
    'source name prompt'
  )
  await pair('stream-create-aggregate')
  await ref(
    "(()=>{const e=document.querySelector('.create-aggregate-dialog input');e.value='Harbor Editions';e.dispatchEvent(new Event('input',{bubbles:true}));return true})()"
  )
  await until(
    () =>
      ref(
        "(()=>{const b=[...document.querySelectorAll('.create-aggregate-dialog button:not(:disabled)')].find(b=>b.textContent.trim()==='创建');if(!b)return false;b.click();return true})()"
      ),
    'create source aggregate'
  )
  await hit('stream-new-list-name')
  call('--text', 'Harbor Editions')
  await hit('stream-confirm-create')
  await until(
    () => ui().providerLibrary.actions.notice?.[0]?.includes('加入聚合歌单'),
    'saved real aggregate'
  )
  await until(
    () => ref("!document.querySelector('.create-aggregate-dialog')"),
    'reference aggregate saved'
  )
  await menu(0)
  const target = ui().providerLibrary.actions.lists.find((e) => e[1] === 'Harbor Editions')
  assert(target)
  await refAction('添加到聚合歌单', 'enter')
  await refAction('Harbor Editions')
  await hit('stream-menu-0-submenu-5')
  const targetEntry = await until(
    () =>
      Object.keys(ui().elements).find(
        (k) => k.includes('stream-menu-0') && k.includes('child') && k.endsWith('item-1')
      ),
    'existing aggregate target'
  )
  const prior = ui().providerLibrary.actions.receipt
  await hit(targetEntry)
  await until(
    () =>
      ui().providerLibrary.actions.receipt > prior &&
      !ui().providerLibrary.actions.ready &&
      ui().providerLibrary.actions.notice?.[0]?.includes('加入聚合歌单'),
    'append into same aggregate'
  )
  record('aggregate-target', {
    id: target[0],
    name: target[1],
    notice: ui().providerLibrary.actions.notice
  })
  // A thumb drag into the second half must not depend on painting the preceding 200 rows.
  const bar = await until(() => ui().elements?.['stream-scrollbar']?.[0], 'native scrollbar')
  const z = nw.dpi / 96
  call(
    '--client-drag',
    Math.round((bar[0] + bar[2] / 2) * z),
    Math.round((bar[1] + 12) * z),
    Math.round((bar[0] + bar[2] / 2) * z),
    Math.round((bar[1] + bar[3] * 0.54) * z)
  )
  const far = await until(
    () => {
      const s = ui()
      const rows = Object.keys(s.elements)
        .map((k) => Number(/^stream-row-(\d+)$/.exec(k)?.[1]))
        .filter((i) => i > 200)
      return rows.length && s.elements['stream-sticky-heading']?.length && rows
    },
    'thumb drag beyond the first provider window',
    8500
  )
  record('fast-scroll', { rows: far, sticky: ui().elements['stream-sticky-heading'] })
  const hits = JSON.parse(fs.readFileSync(path.join(output, 'film-requests.json'), 'utf8')).filter(
    (x) => x.host === 'movie-fixture.example' && x.path.startsWith('/cover/')
  )
  for (const i of [0, 1, 2])
    assert.equal(hits.filter((x) => x.path === '/cover/' + i + '.png').length, 1)
  record('cover-transport', { requests: hits.map((x) => x.path), firstCover: first })
  await ref(
    "if(document.querySelector('.menu-btn')?.getAttribute('aria-expanded')!=='true')document.querySelector('.menu-btn')?.click();document.querySelector('.menu-group-toggle[aria-label=音乐库][aria-expanded=false]')?.click();true"
  )
  await click('[data-page-id=playlists]')
  await until(
    () => ref("!!document.querySelector('.playlist-library')"),
    'source application playlists'
  )
  if (!ui().menuOpen) await hit('tb-menu')
  if (!ui().expandedGroups?.includes('local-library')) await hit('nav-group-local-library')
  await hit('nav-child-playlists')
  await until(() => ui().page === 'playlists', 'native application playlists')
  if (ui().menuOpen) await hit('tb-menu')
  await ref(
    "if(document.querySelector('.menu-btn')?.getAttribute('aria-expanded')==='true')document.querySelector('.menu-btn')?.click();true"
  )
  await until(
    () =>
      ref(
        "(()=>{const n=[...document.querySelectorAll('.playlist-library *')].find(e=>!e.childElementCount&&e.textContent.trim()==='Harbor Editions');if(!n)return false;n.click();return true})()"
      ),
    'open original saved aggregate'
  )
  await hit('pl-card-' + target[0])
  await until(
    () => ui().aggregateDetail?.rows === 2 && ui().elements?.['aggregate-row-1']?.length,
    'two saved native recordings',
    9000
  )
  await until(
    () =>
      ref(
        "[...document.querySelectorAll('.aggregate-row-title')].some(e=>e.textContent.trim()==='First Light')"
      ),
    'source aggregate materialized',
    10000
  )
  record('aggregate-detail', {
    native: ui().aggregateDetail,
    reference: await ref("document.querySelector('.aggregate-page')?.innerText")
  })
  await pair('stream-aggregate-detail')
  await hit('aggregate-source-harbor')
  await ref("document.querySelector('.aggregate-source-chip')?.click();true")
  await until(
    () =>
      ui().aggregateDetail?.rows === 2 && ui().aggregateDetail.error === '至少要保留一个显示的音源',
    'the native last-source guard'
  )
  await until(
    () =>
      ref(
        "document.querySelector('.aggregate-page').innerText.includes('至少要保留一个显示的音源') && document.querySelectorAll('.aggregate-row-title').length===2"
      ),
    'the original last-source guard'
  )
  record('last-source-guard', {
    message: ui().aggregateDetail.error,
    remaining: ui().aggregateDetail.rows
  })
  await hit('aggregate-play-all')
  await ref(
    "document.querySelector('.aggregate-detail-tools .aggregate-primary-action').click();true"
  )
  await until(
    () => ui().queue.total === 2 && ui().queue.current_index === 0,
    'aggregate uses its own 2-recording queue',
    12000
  )
  record('saved-playback', { native: ui().queue, reference: await referenceQueue(2, 0) })
}
