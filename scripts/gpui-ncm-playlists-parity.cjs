'use strict'
const fs = require('node:fs'),
  path = require('node:path'),
  assert = require('node:assert/strict')
const { execFileSync, execFile } = require('node:child_process')
const asyncFile = require('node:util').promisify(execFile)
const { evaluate } = require('./theme-visual-regression.cjs')
const cloud = require('./gpui-cloud-parity.cjs'),
  sleep = (ms) => new Promise((r) => setTimeout(r, ms))
async function playlistResponses(other, storage) {
  const saved = await storage.get('qaUpstreamPlaylists')
  const playlists = saved?.playlists || [
    { id: 30, name: '喜欢的音乐', userId: 1234, specialType: 5 },
    { id: 31, name: '电台选曲', userId: 1234 },
    { id: 32, name: '海边来信', userId: 100 }
  ]
  let next = saved?.next ?? 40
  const recordings = saved?.recordings ?? { 31: [1, 2, 3], 32: [4, 5, 6] }
  const persist = () => storage.set('qaUpstreamPlaylists', { next, playlists, recordings })
  const song = (id) => ({
    id: Number(id),
    name: '港湾录音 ' + id,
    dt: 120000,
    ar: [{ id: 3, name: 'Echo Quartet' }],
    al: { id: 4, name: '海岸线' }
  })
  const item = (p) => ({
    ...p,
    creator: { userId: p.userId, nickname: p.userId === 1234 ? '云盘审听' : '南风录音社' },
    trackCount: (recordings[p.id] || []).length
  })
  return async function request(path, ...args) {
    const k = (name) =>
      decodeURIComponent((path.match(new RegExp('[?&]' + name + '=([^&]*)')) || [])[1] || '')
    if (path.startsWith('/user/playlist')) return { code: 200, playlist: playlists.map(item) }
    if (path.startsWith('/playlist/create')) {
      const p = { id: next++, name: k('name'), userId: 1234 }
      playlists.push(p)
      recordings[p.id] = []
      await persist()
      return { code: 200, playlist: item(p) }
    }
    if (path.startsWith('/playlist/subscribe') || path.startsWith('/playlist/delete')) {
      const i = playlists.findIndex((p) => p.id === +k('id')),
        saved = path.startsWith('/playlist/subscribe')
      if (i < 0 || (playlists[i].userId === 1234) === saved) return { code: 403 }
      playlists.splice(i, 1)
      await persist()
      return { code: 200 }
    }
    if (path.startsWith('/playlist/detail')) {
      const id = +k('id'),
        p = playlists.find((p) => p.id === id),
        ids = recordings[id] || []
      return {
        code: 200,
        playlist: {
          ...p,
          trackCount: ids.length,
          trackIds: ids.map((id) => ({ id })),
          tracks: ids.map(song)
        }
      }
    }
    if (path.startsWith('/playlist/tracks')) {
      const p = k('pid'),
        values = k('tracks').split(',').map(Number)
      if (!recordings[p]) return { code: 403 }
      recordings[p] =
        k('op') === 'add'
          ? [...new Set([...recordings[p], ...values])]
          : recordings[p].filter((v) => !values.includes(v))
      await persist()
      return { code: 200 }
    }
    if (path.startsWith('/song/detail'))
      return { code: 200, songs: k('ids').split(',').filter(Boolean).map(song) }
    return other(path, ...args)
  }
}
exports.prepare = async function prepare(inputs) {
  const setup = await cloud.prepare(inputs)
  try {
    for (const dir of [setup.referenceCwd, path.dirname(setup.native)]) {
      const filename = path.join(dir, 'resources/plugins/ncm-provider/index.mjs'),
        src = fs.readFileSync(filename, 'utf8'),
        anchor = '  await saveCookie("MUSIC_U=isolated-cloud-fixture")'
      assert(src.includes(anchor))
      fs.writeFileSync(
        filename,
        src.replace(
          anchor,
          () =>
            anchor +
            '\n  ncmApi = {...ncmApi,request: await (' +
            playlistResponses.toString() +
            ')(ncmApi.request,context.settings)}'
        )
      )
    }
    const p = path.join(inputs.nativeProfile, 'data', 'settings.json')
    fs.writeFileSync(
      p,
      JSON.stringify({ ...JSON.parse(fs.readFileSync(p, 'utf8')), closeWindowBehavior: 'quit' })
    )
    return setup
  } catch (e) {
    setup.close()
    throw e
  }
}
exports.check = async function ({
  output,
  cdp,
  capture,
  captureOne,
  until,
  env,
  referenceWindow: sw,
  candidateWindow: nw,
  restartNative,
  readCandidateState: ui
}) {
  const ref = (expr) => evaluate(cdp, expr),
    call = (...args) =>
      execFileSync(capture, args.map(String), { env, windowsHide: true, encoding: 'utf8' }),
    z = nw.dpi / 96
  const record = (k, v) =>
    fs.writeFileSync(path.join(output, 'ncm-list-' + k + '.json'), JSON.stringify(v, null, 2))
  const click = (sel) =>
    until(
      () =>
        ref(
          `(()=>{const x=document.querySelector(${JSON.stringify(sel)});if(!x)return false;x.click();return true})()`
        ),
      sel,
      12000
    )
  const hit = async (id, { down = false, scroll = true } = {}) => {
    const visible = () => {
      let b = ui()?.elements?.[id]?.[0]
      return b &&
        b[2] > 0 &&
        b[3] > 0 &&
        (!scroll || (b[1] + b[3] / 2 >= 40 && b[1] + b[3] / 2 < ui().height - 80))
        ? b
        : null
    }
    let b = visible()
    if (!b && scroll) {
      for (let i = 0; i < 7 && !b; i++) {
        const p = ui()?.elements?.[id]?.[0]
        const dir = p ? p[1] > 200 : down
        call(
          '--scroll',
          nw.hwnd,
          nw.pid,
          Math.round(600 * z),
          Math.round(525 * z),
          dir ? -360 : 360
        )
        await sleep(250)
        b = visible()
      }
    }
    b = b || (await until(visible, id, 8000))
    call(
      '--client-click',
      nw.hwnd,
      nw.pid,
      Math.round((b[0] + b[2] / 2) * z),
      Math.round((b[1] + b[3] / 2) * z)
    )
  }
  const pair = async (name) => {
    await sleep(300)
    if (process.env.TWILIGHT_GPUI_NCM_LIST_INPUT_ONLY !== '1') {
      captureOne(sw, 'electron-' + name)
      captureOne(nw, 'gpui-' + name)
    }
  }
  const visibleCards = () =>
    ref(
      "[...document.querySelectorAll('.playlist-item')].map(e=>({id:e.dataset.reorderId,name:e.querySelector('h4')?.innerText,summary:e.querySelector('.playlist-item-count')?.innerText}))"
    )
  const rm = async (id, owned, accept) => {
    const label = owned ? '删除歌单' : '取消收藏歌单',
      selector = '.playlist-item[data-reorder-id="' + id + '"] .playlist-more-button'
    await cdp.send('Page.bringToFront')
    const point = await ref(
      '(()=>{const t=document.querySelector(' +
        JSON.stringify(selector) +
        ");t.scrollIntoView({block:'center',behavior:'instant'});const r=t.getBoundingClientRect();return {x:r.x+r.width/2,y:r.y+r.height/2}})()"
    )
    call(
      '--hover',
      sw.hwnd,
      sw.pid,
      Math.round((point.x * sw.dpi) / 96),
      Math.round((point.y * sw.dpi) / 96)
    )
    const before = await ref(
      '(()=>{const t=document.querySelector(' +
        JSON.stringify(selector) +
        ");return {owner:t.getAttribute('aria-label'),disabled:t.disabled}})()"
    )
    for (const [type, buttons] of [
      ['mousePressed', 1],
      ['mouseReleased', 0]
    ])
      await cdp.send('Input.dispatchMouseEvent', {
        type,
        buttons,
        button: 'left',
        clickCount: 1,
        ...point
      })
    const elements = () =>
      ref(
        "[...document.querySelectorAll('[role=menuitem]')].map(e=>({text:e.textContent.trim(),html:e.outerHTML.slice(0,450)}))"
      )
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
    const readNative = async () =>
      JSON.parse(
        (
          await asyncFile('powershell.exe', args, {
            env,
            windowsHide: true,
            encoding: 'utf8',
            timeout: 8000
          })
        ).stdout
      )
    let nodes
    try {
      nodes = await until(
        async () => {
          const n = await readNative()
          return n.some((x) => x.label === label) && n
        },
        'source owned playlist menu ' + label,
        9500
      )
    } catch (e) {
      record('menu-diagnostic-' + id, {
        before,
        rendered: await elements(),
        native: await readNative(),
        windows: JSON.parse(call('--list', sw.pid))
      })
      throw e
    }
    record('source-menu-' + id + '-' + accept, {
      before,
      rendered: await elements(),
      native: nodes
    })
    const invoke = asyncFile('powershell.exe', [...args, '-Label', label], {
      env,
      windowsHide: true,
      encoding: 'utf8',
      timeout: 16000
    })
      .then((r) => r.stdout.trim())
      .catch((e) => String(e))
    await until(
      async () => {
        try {
          await cdp.send('Page.handleJavaScriptDialog', { accept })
          return true
        } catch {
          return false
        }
      },
      'source irreversible confirmation',
      8000
    )

    assert.equal(await invoke, 'true', 'source actual native menu invocation')
    await hit('stream-ncm-more-' + id, { down: true })
    await hit('ncm-card-menu-item-0', { scroll: false })
    const prompt = await until(
      () =>
        JSON.parse(call('--list', nw.pid)).find(
          (w) => w.hwnd !== nw.hwnd && w.visible && w.title === 'Warning'
        ),
      'native irreversible confirmation',
      8000
    )
    const children = JSON.parse(call('--children', prompt.hwnd, prompt.pid))
    const button = children.find((b) => b.text === (accept ? '确定' : '取消'))
    assert(button)
    call('--click', button.hwnd, prompt.pid, 10, 10)
    await until(
      () => !JSON.parse(call('--list', nw.pid)).some((w) => w.hwnd === prompt.hwnd),
      'native confirmation closed',
      8000
    )
  }
  try {
    await cdp.send('Page.enable')
    // Vue's parent capture + target listeners require a ticking event timestamp.
    await ref(
      'if(globalThis.__twilightReferenceDate)globalThis.Date=globalThis.__twilightReferenceDate;true'
    )
    await ref(
      "document.querySelector('dialog.metadata-setup[open] button')?.click();document.querySelector('[aria-label=展开导航]')?.click();document.querySelector('.menu-group-toggle[aria-label=流媒体音乐][aria-expanded=false]')?.click();true"
    )
    await click('[data-page-id=library]')
    if (ui()?.elements?.['consent-decline']) await hit('consent-decline', { scroll: false })
    if (!ui()?.menuOpen) await hit('tb-menu', { scroll: false })
    if (!ui()?.expandedGroups?.includes('streaming'))
      await hit('nav-group-streaming', { scroll: false })
    await hit('nav-child-library', { scroll: false })
    if (ui()?.menuOpen) await hit('tb-menu', { scroll: false })
    await until(async () => (await visibleCards()).length === 2, 'source own and saved lists')
    await until(() => ui()?.elements?.['stream-card-31'], 'native own list')
    await click('.create-playlist-btn')
    await hit('stream-ncm-create', { down: true })
    await until(
      () => ui()?.providerLibrary?.ncm?.view === 'create' && !ui().providerLibrary.ncm.busy,
      'native create dialog'
    )
    await ref(
      "(()=>{let e=document.querySelector('.ncm-playlist-name-input input,.ncm-playlist-dialog input');if(!e)throw Error('source name missing');e.value='港湾手记';e.dispatchEvent(new Event('input',{bubbles:true}));return true})()"
    )
    await hit('stream-ncm-name', { scroll: false })
    call('--text', nw.hwnd, nw.pid, '港湾手记')
    await until(
      () => ui()?.providerLibrary?.ncm?.name === '港湾手记',
      'native entered playlist name'
    )
    await pair('ncm-playlist-create')
    await click('.ncm-playlist-dialog button.primary')
    await hit('stream-ncm-submit', { scroll: false })
    const originalResult = await until(async () => {
      if ((await visibleCards()).some((p) => p.name === '港湾手记')) return 'created'
      const error = await ref("document.querySelector('.ncm-playlist-dialog-error')?.textContent")
      if (error && error.includes('创建歌单失败')) return 'rejected'
    }, 'source create result')
    if (originalResult === 'rejected') {
      const logs = path.join(output, 'reference-logs')
      const read = () =>
        fs
          .readdirSync(logs)
          .filter((s) => s.endsWith('.jsonl'))
          .flatMap((f) => fs.readFileSync(path.join(logs, f), 'utf8').split(/\r?\n/))
          .filter(
            (s) =>
              s.includes('Unknown or malformed Core operation') ||
              s.includes('"method":"createPlaylist"')
          )
      const evidence = await until(
        () => {
          let lines = read()
          return (
            lines.some((s) => s.includes('Unknown or malformed Core operation')) &&
            lines.some((s) => s.includes('"method":"createPlaylist"')) &&
            lines
          )
        },
        'reference actual bridge rejection',
        10000
      )
      record('reference-create-rejected', {
        operation: 'providers.call/createPlaylist',
        supplied: '[name, undefined]',
        expected: '[name] or [name, {}]',
        logs: evidence.map((s) => JSON.parse(s)),
        shelf: await visibleCards()
      })
      await click('.ncm-playlist-dialog-actions button:not(.primary)')
    }
    await until(() => ui()?.elements?.['stream-card-40'], 'native created playlist')
    await pair('ncm-playlist-shelf')
    record('created', { source: await visibleCards(), native: ui().providerLibrary })
    await rm(32, false, false)
    assert((await visibleCards()).some((p) => p.id === '32'))
    assert(ui().elements['stream-card-32'])
    await rm(32, false, true)
    await until(
      async () => !(await visibleCards()).some((p) => p.id === '32'),
      'source unsubscribed'
    )
    await until(() => !ui()?.elements?.['stream-card-32'], 'native unsubscribed')
    await rm(31, true, true)
    await until(
      async () => !(await visibleCards()).some((p) => p.id === '31'),
      'source deleted own playlist'
    )
    await until(
      () => ui()?.elements?.['stream-card-40'] && !ui()?.elements?.['stream-card-31'],
      'native deleted only selected own playlist'
    )
    record('final', { originalResult, source: await visibleCards(), native: ui().providerLibrary })
    assert.equal(typeof restartNative, 'function', 'isolated candidate restart required')
    const oldPid = nw.pid
    await restartNative()
    assert.notEqual(nw.pid, oldPid)
    if (ui()?.page !== 'library') {
      if (!ui()?.menuOpen) await hit('tb-menu', { scroll: false })
      if (!ui()?.expandedGroups?.includes('streaming'))
        await hit('nav-group-streaming', { scroll: false })
      await hit('nav-child-library', { scroll: false })
      if (ui()?.menuOpen) await hit('tb-menu', { scroll: false })
    }
    await until(
      () =>
        ui()?.page === 'library' &&
        ui()?.elements?.['stream-card-40'] &&
        !ui()?.elements?.['stream-card-31'] &&
        !ui()?.elements?.['stream-card-32'],
      'native new process read the created remote playlist'
    )
    record('restarted', {
      oldPid,
      pid: nw.pid,
      createdCard: ui().elements['stream-card-40'],
      native: ui().providerLibrary
    })
  } catch (e) {
    record('failure', {
      error: String(e),
      native: ui(),
      source: await ref('document.body.innerText.slice(0,3400)').catch(String)
    })
    throw e
  }
}
