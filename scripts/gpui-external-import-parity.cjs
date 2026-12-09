// Both programs read only the playlists selected through their actual OS file pickers.
'use strict'
const fs = require('node:fs'),
  path = require('node:path'),
  assert = require('node:assert/strict')
const { execFileSync } = require('node:child_process'),
  { evaluate } = require('./theme-visual-regression.cjs')
const pid = 'com.example.playlist-fixture'
exports.prepare = ({ root, output, referenceProfile, nativeProfile }) => {
  const code = fs.readFileSync(path.join(root, 'native/playlist-import/fixture.mjs'))
  const state = (enabled, source) => ({
    enabled,
    source,
    installedAt: '2026-11-21T00:00:00Z',
    updatedAt: '2026-11-21T00:00:00Z',
    activeVersion: '1.0.0'
  })
  const states = { [pid]: state(true, 'directory') }
  for (const d of fs.readdirSync(path.join(root, 'resources/plugins'))) {
    const f = path.join(root, 'resources/plugins', d, 'plugin.json')
    if (fs.existsSync(f)) states[JSON.parse(fs.readFileSync(f)).id] = state(false, 'bundled')
  }
  for (const [base, native] of [
    [referenceProfile, false],
    [path.join(nativeProfile, 'data'), true]
  ]) {
    const dir = path.join(base, 'plugins', pid, ...(native ? [] : ['1.0.0']))
    fs.mkdirSync(dir, { recursive: true })
    fs.writeFileSync(path.join(dir, 'index.mjs'), code)
    fs.writeFileSync(
      path.join(dir, 'plugin.json'),
      JSON.stringify({
        id: pid,
        version: '1.0.0',
        name: 'Harbor Import',
        description: 'Isolated playlist reader',
        type: ['provider'],
        main: 'index.mjs',
        author: 'Twilight QA',
        license: 'MIT',
        apiVersion: 4,
        engines: { twilightEcho: '>=0.20.0' },
        permissions: ['network', 'library:read']
      })
    )
    const dest = native
      ? path.join(base, 'plugin-data', 'plugin-states.json')
      : path.join(base, 'plugin-state.json')
    fs.mkdirSync(path.dirname(dest), { recursive: true })
    fs.writeFileSync(dest, JSON.stringify(native ? { version: 1, plugins: states } : states))
  }
  const audio = path.join(output, 'fixture-music', 'Night Garden', 'Night Bloom.wav')
  assert.ok(fs.existsSync(audio), 'shared library fixture not prepared')
  fs.writeFileSync(
    path.join(output, 'Harbor selections.m3u8'),
    '\uFEFF#EXTM3U\r\n#EXTINF:91,Echo Quartet - Night Bloom\r\n' +
      audio +
      '\r\n#EXTINF:91,Echo Quartet - Night Bloom\r\n' +
      audio +
      '\r\n#EXTINF:20,Harbor Ensemble - 未收录曲目\r\nunregistered.wav\r\n'
  )
  fs.writeFileSync(
    path.join(output, 'Harbor columns.csv'),
    '曲名,演奏者,秒数\nNight Bloom,Echo Quartet,91\nLost Tape,Harbor Ensemble,42'
  )
}
exports.check = async ({
  output,
  cdp,
  capture,
  candidateWindow: nw,
  referenceWindow: sw,
  readCandidateState: ui,
  env,
  captureOne,
  until
}) => {
  const n = () => ui()?.externalImport || {},
    d = () => ui()?.importedDetail || {},
    ref = (e) => evaluate(cdp, e),
    sleep = (ms) => new Promise((r) => setTimeout(r, ms))
  const native = (cmd, ...args) =>
    execFileSync(capture, [cmd, String(nw.hwnd), String(nw.pid), ...args.map(String)], {
      env,
      windowsHide: true,
      timeout: 10000
    })
  const hit = async (key) => {
    const z = nw.dpi / 96
    const b = await until(
      async () => {
        const s = ui(),
          r = s?.elements?.[key]?.find((v) => v[2] > 0 && v[3] > 0)
        if (!r) return false
        const edge = n().open ? 29 : d().selected ? s.height * 0.1 : 0,
          y = r[1] + r[3] / 2
        if (y < edge || y > s.height - edge) {
          native(
            '--scroll',
            Math.round(s.width * 0.5 * z),
            Math.round(s.height * 0.58 * z),
            y < edge ? 360 : -360
          )
          await sleep(160)
          return false
        }
        return r
      },
      'visible native ' + key,
      10000
    )
    native('--client-click', Math.round((b[0] + b[2] / 2) * z), Math.round((b[1] + b[3] / 2) * z))
  }
  const exists = (sel) => ref('!!document.querySelector(' + JSON.stringify(sel) + ')')
  const click = (sel) =>
    until(
      () =>
        ref(
          `(()=>{const e=document.querySelector(${JSON.stringify(sel)});if(!e)return false;e.click();return true})()`
        ),
      sel,
      10000
    )
  const withText = (sel, label) =>
    until(
      () =>
        ref(
          `(()=>{const b=[...document.querySelectorAll(${JSON.stringify(sel)})].find(e=>e.textContent.trim()===${JSON.stringify(label)});if(!b)return false;b.click();return true})()`
        ),
      label,
      10000
    )
  const set = async (sel, id, value) => {
    await ref(
      `(()=>{const i=document.querySelector(${JSON.stringify(sel)});i.value=${JSON.stringify(value)};i.dispatchEvent(new Event('input',{bubbles:true}))})()`
    )
    await hit(id)
    native('--text', value)
  }
  const pair = async (scene) => {
    await sleep(520)
    captureOne(sw, 'electron-import-' + scene)
    captureOne(nw, 'gpui-import-' + scene)
  }
  const pick = (w, file) =>
    execFileSync(
      'powershell.exe',
      [
        '-NoProfile',
        '-ExecutionPolicy',
        'Bypass',
        '-File',
        path.join(__dirname, 'gpui-artwork-picker.ps1'),
        '-ProcessId',
        String(w.pid),
        '-Selection',
        file
      ],
      { windowsHide: true, timeout: 22000 }
    )
  const open = async () => {
    await click('.library-actions .primary')
    await hit('pl-import-ext-btn')
    await until(() => n().open, 'opened native importer')
  }
  const file = async (filename) => {
    await withText('.external-import-dialog .tabs button', '选择文件')
    await hit('import-tab-file')
    await click('.file-choice')
    pick(sw, path.join(output, filename))
    await hit('import-file')
    pick(nw, path.join(output, filename))
    await until(
      () =>
        ref(
          "document.querySelector('.external-import-dialog .preview-heading')?.textContent.trim().startsWith('3 条') && document.querySelector('.external-import-dialog footer .primary')?.disabled===false"
        ),
      'source counted 3 staged occurrences and enabled save',
      14000
    )
    await until(() => n().complete === true && !n().busy, 'native complete file preview', 14000)
  }
  try {
    await ref(
      "window.api.core.onMessage(({message})=>{if(message.kind==='state'&&message.snapshot.queue){const {total,index}=message.snapshot.queue; window.__importQueue={total,index}}});document.querySelector('dialog.metadata-setup[open] button')?.click();if(document.querySelector('.menu-btn')?.getAttribute('aria-expanded')==='false')document.querySelector('.menu-btn').click();true"
    )
    if (ui()?.elements?.['consent-decline']) await hit('consent-decline')
    await click('[data-page-id=playlists]')
    if (!ui().menuOpen) await hit('tb-menu')
    if (!ui().expandedGroups?.includes('local-library')) await hit('nav-group-local-library')
    await hit('nav-child-playlists')
    await until(() => ui()?.localRoute === 'playlists', 'native shelf')
    if (ui().menuOpen) await hit('tb-menu')
    await ref(
      "if(document.querySelector('.menu-btn')?.getAttribute('aria-expanded')==='true')document.querySelector('.menu-btn').click();true"
    )
    await open()
    await pair('link-form')
    await file('Harbor selections.m3u8')
    assert.equal(n().previewCount, 3)
    await pair('preview')
    await withText('.external-import-dialog footer button', '稍后继续')
    await hit('import-later')
    await until(() => !n().open, 'close keeps preview')
    await open()
    await until(() => n().previewCount === 3 && !n().busy, 'restored staged preview')
    await until(() => exists('.preview ol li'), 'source restored staged preview')
    await withText('.external-import-dialog footer button', '保存到歌单')
    await hit('import-save')
    await until(
      () => d().total === 3 && d().counts?.local === 2,
      'matched saved occurrences',
      14000
    )
    await until(
      () =>
        ref(
          "document.querySelectorAll('.external-detail .title-button:not(:disabled)').length===2"
        ),
      'source playable occurrences',
      14000
    )
    await pair('detail')
    await ref("document.querySelectorAll('.external-detail .title-button')[1].click()")
    await hit('import-play-row-1')
    await until(
      () => ui()?.queue?.total === 2 && ui().queue.current_index === 1,
      'native second duplicate plays'
    )
    // The original detail sends an imported (UUID) occurrence as playlistEntryId, but Electron's
    // actual Core query validator only accepts 1–7 decimal digits. Distinguish this observed
    // original bug from a native playback failure or an unrelated reference timeout.
    const referenceOccurrence = await until(
      () =>
        ref(
          "window.__importQueue?.total===2&&window.__importQueue.index===1?'played':document.querySelector('.external-detail .error')?.textContent.includes('Unknown or malformed Core operation')?'original-rejected-uuid':false"
        ),
      'reference occurrence result'
    )
    await ref(
      "[...document.querySelectorAll('.external-detail .song-row')].at(-1).querySelector('button[aria-label*=手动选源]').click()"
    )
    await hit('import-choose-2')
    await until(() => exists('.match-dialog'), 'source match dialog')
    await until(() => !!d().selected, 'native match dialog')
    await pair('match')
    await withText('.match-dialog footer button', '移除此条目')
    await hit('import-remove-one')
    await until(() => d().total === 2 && !d().selected, 'native local membership change')
    await withText('.external-detail .actions button', '手动更新')
    await hit('import-detail-update')
    await until(() => n().open && !!n().target, 'targeted update')
    await file('Harbor selections.m3u8')
    await until(
      () => exists('.external-import-dialog .overwrite input'),
      'source overwrite control'
    )
    await pair('update')
    const originalId = d().id
    await withText('.external-import-dialog footer button', '另存为副本')
    await hit('import-save')
    const copyId = await until(
      () => d().id && d().id !== originalId && d().total === 3 && !n().open && d().id,
      'new copy opened'
    )
    await click('.external-detail .back')
    await hit('import-detail-back')
    await until(() => exists('.playlist-library'), 'source return to shelf')
    await open()
    await set('#external-playlist-link', 'import-link', 'https://y.qq.com/n/ryqq/playlist/779')
    await withText('.external-import-dialog .primary', '读取歌单')
    await hit('import-read')
    await until(() => n().reading && n().previewCount === 100, 'native partial provider page')
    await until(() => exists('.read-progress button'), 'source reading')
    await click('.read-progress button')
    await hit('import-cancel-read')
    await until(() => !n().reading && n().complete === false, 'cancel prevented native save')
    await until(
      () => ref("document.querySelector('.preview footer .primary')?.disabled===true"),
      'source incomplete cannot save'
    )
    await withText('.external-import-dialog footer button', '丢弃暂存')
    await hit('import-discard')
    await until(() => n().previewCount == null, 'native discard')
    fs.writeFileSync(
      path.join(output, 'external-import-scenarios.json'),
      JSON.stringify(
        {
          osFilePickers: true,
          stagedResume: true,
          occurrences: 3,
          playable: 2,
          playedIndex: 1,
          referenceOccurrence,
          originalId,
          copyId,
          localEditCopied: true,
          onlinePageBeforeCancel: 100
        },
        null,
        2
      )
    )
  } catch (e) {
    const state = ui()
    fs.writeFileSync(
      path.join(output, 'external-import-native-failure.json'),
      JSON.stringify(
        {
          reason: String(e),
          externalImport: n(),
          importedDetail: d(),
          playlists: state?.playlists,
          queue: state?.queue?.current_index,
          elements: Object.fromEntries(
            Object.entries(state?.elements || {}).filter(([k]) => k.startsWith('import-'))
          )
        },
        null,
        2
      )
    )
    throw e
  }
}
