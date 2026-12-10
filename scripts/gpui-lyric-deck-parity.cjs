// Drive the real HiFi lyric tab after the provider arbitration scenario.
const assert = require('node:assert/strict'),
  fs = require('node:fs'),
  path = require('node:path')
const { execFileSync } = require('node:child_process')
module.exports = async ({
  ref,
  click,
  hit,
  el,
  call,
  sw,
  nw,
  state,
  record,
  until,
  captureOne,
  sleep,
  nativeProfile
}) => {
  const z = nw.dpi / 96,
    deck = () => state()?.lyricDeck
  const fileChecks = process.env.TWILIGHT_GPUI_VERIFY_LYRIC_FILES === '1'
  if (fileChecks) {
    const letter = path.join(
      path.dirname(nativeProfile),
      'fixture-music',
      'Night Signal',
      'Night Letter.lrc'
    )
    fs.writeFileSync(
      letter,
      '<tt xmlns="http://www.w3.org/ns/ttml"><body><div><p begin="00:00:01.000" end="00:00:03.000">Moon on water</p></div></body></tt>',
      { flag: 'wx' }
    )
  }
  const snap = async (name) => {
    if (process.env.TWILIGHT_GPUI_LYRIC_SOURCE_INPUT_ONLY === '1') return
    await sleep(300)
    const source = await ref(
      "(()=>{const selectors={panel:'.deck',viewport:'.deck-content',source:'.deck-spec-grid.duo',toggle:'.deck-translation-toggle',summary:'.lyric-editor-disclosure summary',text:'.lyric-manager textarea',arranger:'.lyric-voice-arranger'};return Object.fromEntries(Object.entries(selectors).map(([k,s])=>{const e=document.querySelector(s);if(!e)return[k,null];const b=e.getBoundingClientRect();return[k,[b.x,b.y,b.width,b.height]]}))})()"
    )
    record(name + '-layout', {
      source,
      native: {
        viewport: el('hifi-contents'),
        toggle: el('lyric-deck-toggle-translation'),
        summary: el('lyric-deck-expand'),
        text: el('lyric-deck-field-0'),
        arranger: el('lyric-deck-voice-group')
      }
    })
    captureOne(sw, 'electron-' + name)
    captureOne(nw, 'gpui-' + name)
  }
  const expose = async (id) => {
    const r = await until(() => el('hifi-contents'), 'HiFi content viewport', 6000)
    for (let i = 0; i < 28; i++) {
      const b = el(id),
        cy = b && b[1] + b[3] / 2
      if (b && cy > r[1] + 10 && cy < r[1] + r[3] - 8) return b
      const delta = b ? Math.max(-950, Math.min(950, (r[1] + r[3] / 2 - cy) * 2.6)) : -480
      call(
        '--scroll',
        nw.hwnd,
        nw.pid,
        Math.round((r[0] + 5) * z),
        Math.round((r[1] + r[3] * 0.6) * z),
        Math.round(delta)
      )
      await sleep(130)
    }
    throw Error('cannot expose ' + id + ' ' + JSON.stringify([el(id), r]))
  }
  const alignScreenshot = async (nativeId, selector) => {
    if (process.env.TWILIGHT_GPUI_LYRIC_SOURCE_INPUT_ONLY === '1') return
    const b = await expose(nativeId),
      r = el('hifi-contents'),
      f = (b[1] - r[1]) / r[3]
    await ref(
      "(()=>{const g=document.querySelector('.deck-content'),b=document.querySelector(" +
        JSON.stringify(selector) +
        ');if(g&&b)g.scrollTop+=b.getBoundingClientRect().top-g.getBoundingClientRect().top-g.clientHeight*' +
        f +
        '})()'
    )
  }
  const tap = async (id) => {
    await expose(id)
    await hit(id)
    await sleep(100)
  }
  const button = async (txt) =>
    ref(
      "(()=>{const b=[...document.querySelectorAll('.lyric-manager button')].find(e=>e.textContent.trim()===" +
        JSON.stringify(txt) +
        ");if(!b||b.disabled)throw Error('missing or disabled '+ " +
        JSON.stringify(txt) +
        ");b.scrollIntoView({block:'nearest'});b.click()})()"
    )
  const root = async () => {
    await click('.hifi-toggle-button')
    await until(() => ref("!!document.querySelector('.deck-rail-btn')"), 'reference HiFi rail')
    await ref(
      "[...document.querySelectorAll('.deck-rail-btn')].find(e=>e.textContent.trim()==='歌词').click()"
    )
    await hit('pb-hifi')
    await hit('hifi-tab-lyrics')
    await until(
      () => el('lyric-deck-expand') && ref("!!document.querySelector('.lyric-manager')"),
      'lyric tab mounted'
    )
  }
  const saved = () => {
    try {
      return JSON.parse(
        fs.readFileSync(path.join(nativeProfile, 'data', 'lyrics-management.json'), 'utf8')
      )
    } catch {
      return {}
    }
  }
  const orig = async () => ref("document.querySelector('.lyric-manager textarea')?.value")
  // HiFi is a player-bar control on the playing page as well as in the library.
  if (await ref("!!document.querySelector('.player-bar .btn-play[aria-label=暂停]')"))
    await click('.player-bar .btn-play[aria-label=暂停]')
  await hit('pb-play-pause')
  await root()
  const styles = await ref(
    "(()=>{const keys=['.hifi-overlay','.deck-display','.deck-card','.deck-card-label','.deck-spec','.deck-spec span','.deck-spec strong','.deck-lyric-source-controls select','.deck-translation-toggle','.deck-action','.deck-action strong','.deck-action em','.deck-note','.lyric-manager-heading h2','.lyric-manager-heading p','.lyric-status','.lyric-editor-disclosure summary'];return Object.fromEntries(keys.map(s=>{const e=document.querySelector(s),c=getComputedStyle(e),b=e.getBoundingClientRect();return [s,{box:[b.x,b.y,b.width,b.height],font:[c.fontSize,c.lineHeight,c.fontFamily,c.fontWeight],color:c.color,bg:c.backgroundColor,padding:c.padding,gap:c.gap,border:c.borderColor,accent:c.getPropertyValue('--d-accent-src')}] }))})()"
  )
  record('deck-layout-style', styles)
  const spec = () =>
    ref(
      "[...document.querySelectorAll('.deck-spec-grid.duo .deck-spec strong')].map(e=>e.textContent.trim())"
    )
  await snap('hifi-lyrics')
  record('deck-initial', { source: await spec(), native: deck() })
  if (process.env.TWILIGHT_GPUI_VERIFY_LYRIC_SWITCH === '1') {
    const read = (f) => {
      try {
        return JSON.parse(fs.readFileSync(f, 'utf8')).desktopLyrics?.enabled
      } catch {
        return undefined
      }
    }
    const ns = path.join(nativeProfile, 'data', 'settings.json'),
      es = path.join(path.dirname(nativeProfile), 'electron-profile', 'settings.json')
    for (const on of [true, false]) {
      await click('.deck-module-row [role=switch]')
      await tap('lyric-deck-desktop')
      await until(
        () =>
          read(ns) === on &&
          read(es) === on &&
          JSON.parse(call('--list', nw.pid)).some(
            (w) => w.title === 'Twilight Echo Desktop Lyrics'
          ) === on,
        'both desktop lyric preferences and native window ' + on,
        9000
      )
      record('desktop-toggle-' + on, { source: read(es), native: read(ns) })
    }
  }
  await click('.deck-translation-toggle')
  await tap('lyric-deck-toggle-translation')
  await until(
    async () =>
      deck()?.visible?.[1] === false &&
      (await ref(
        "document.querySelector('.deck-translation-toggle')?.textContent.trim()==='显示翻译'"
      )),
    'global translation disabled'
  )
  await click('.deck-translation-toggle')
  await tap('lyric-deck-toggle-translation')
  const set = async (v) =>
    ref(
      "(()=>{const e=document.querySelector('[aria-label=原文歌词来源]');e.value=" +
        JSON.stringify(v) +
        ";e.dispatchEvent(new Event('change',{bubbles:true}))})()"
    )
  await set('local')
  await tap('lyric-deck-original-trigger')
  await hit('lyric-deck-original-opt-1')
  await until(
    () =>
      Object.values(saved().tracks ?? {}).some((t) => t.originalSelection === 'local') &&
      !deck()?.busy,
    'isolated layer preference'
  )
  await click('.lyric-editor-disclosure summary')
  await tap('lyric-deck-expand')
  await until(() => deck()?.expanded, 'manager opened')
  await alignScreenshot('lyric-deck-field-0', '.lyric-manager textarea')
  await snap('hifi-lyrics-editor')
  const s = '[00:00.00]<00:00.00>Silver <00:01.00>Rain'
  await ref(
    "(()=>{const e=document.querySelector('.lyric-manager textarea');e.value=" +
      JSON.stringify(s) +
      ";e.dispatchEvent(new Event('input',{bubbles:true}))})()"
  )
  await tap('lyric-deck-field-0')
  call('--text', nw.hwnd, nw.pid, s)
  await until(async () => deck()?.draftFirst === s && (await orig()) === s, 'local manual draft')
  assert(
    !Object.values(saved().tracks ?? {}).some((t) => t.original === s),
    'typing must not persist'
  )
  await click('.lyric-voice-row input')
  await tap('lyric-deck-voice-row-0')
  await button('编为同一唱段')
  await tap('lyric-deck-voice-group')
  const grouped = await until(async () => {
    const t = await orig()
    return t?.includes('group=verse-') && deck()?.draftFirst === t && t
  }, 'identical lossless voice group')
  assert(grouped.endsWith('<00:00.00>Silver <00:01.00>Rain'))
  await alignScreenshot('lyric-deck-voice-group', '.lyric-voice-actions button:nth-child(2)')
  await snap('hifi-lyrics-voice')
  record('voice-group', { raw: grouped, native: deck() })
  await button('撤销编排')
  await tap('lyric-deck-voice-undo')
  await until(
    async () => deck()?.draftFirst === s && (await orig()) === s,
    'undo preserved original word timing'
  )
  await button('保存歌词')
  await tap('lyric-deck-save')
  await until(
    async () =>
      state()?.playingStage?.source === 'manual' &&
      state().playingStage.firstLines?.[0]?.text?.includes('Silver') &&
      (await ref("document.querySelector('.lyric-status')?.textContent.trim()==='已同步'")),
    'manual lyrics used by playback'
  )
  record('manager-save', { source: await orig(), native: deck(), stage: state().playingStage })
  await button('恢复自动')
  await tap('lyric-deck-restore')
  await until(
    async () =>
      !state().playingStage.lineCount &&
      state().playingStage.read === 'Ready' &&
      Object.values(saved().tracks ?? {}).some(
        (t) => t.original == null && t.originalSelection === 'automatic'
      ) &&
      (await orig()) === '',
    'restore automatic removes manual text'
  )
  record('manager-restore', { source: await orig(), native: deck() })
  // A dirty draft stays with its original song when transport advances.
  await ref(
    "(()=>{const e=document.querySelector('.lyric-manager textarea');e.value+=' edit';e.dispatchEvent(new Event('input',{bubbles:true}))})()"
  )
  await tap('lyric-deck-field-0')
  call('--text', nw.hwnd, nw.pid, 'X')
  await until(() => deck()?.dirty, 'editable draft after save')
  await click('.app-shell-player [aria-label=下一首]')
  await hit('pb-next')
  await until(
    async () =>
      deck()?.mismatch &&
      (await ref("document.querySelector('.lyric-status')?.textContent.trim()==='草稿属其他曲目'")),
    'dirty draft not transferred to next song'
  )
  await button('撤销草稿')
  await tap('lyric-deck-discard')
  await until(() => !deck()?.dirty && !deck()?.mismatch, 'discard reseeded new track')
  record('manager-discard', deck())
  if (fileChecks) {
    await until(
      async () => deck()?.draftFirst?.startsWith('<tt ') && (await orig())?.startsWith('<tt '),
      'resolved TTML seeds a clean read-only editor',
      8000
    )
    assert(await ref("document.querySelector('.lyric-manager textarea').disabled"))
    await button('转换 AMLL TTML 为可编辑 LRC')
    await tap('lyric-deck-convert')
    await until(
      async () =>
        deck()?.draftFirst === '[00:01.00]Moon on water' && (await orig()) === deck().draftFirst,
      'matching editable LRC conversion',
      8000
    )
    record('ttml-conversion', { source: await orig(), native: deck().draftFirst })
    await button('撤销草稿')
    await tap('lyric-deck-discard')
    if (await ref("!!document.querySelector('.player-bar .btn-play[aria-label=暂停]')")) {
      await click('.player-bar .btn-play[aria-label=暂停]')
      await hit('pb-play-pause')
    }
    const dir = path.dirname(nativeProfile),
      contents = ['[00:01.00]银色的雨', '[00:03.50]Night rain'].join(String.fromCharCode(13, 10))
    const input = path.join(dir, 'imported.lrc'),
      invalid = path.join(dir, 'unsupported.lrc')
    fs.writeFileSync(
      invalid,
      Buffer.concat([Buffer.from([255, 254]), Buffer.from(contents, 'utf16le')])
    )
    fs.writeFileSync(
      input,
      Buffer.concat([Buffer.from([0xef, 0xbb, 0xbf]), Buffer.from(contents, 'utf8')])
    )
    const pick = (pid, p, fresh = false) =>
      execFileSync(
        'powershell.exe',
        [
          '-NoProfile',
          '-ExecutionPolicy',
          'Bypass',
          '-File',
          path.join(__dirname, 'gpui-artwork-picker.ps1'),
          '-ProcessId',
          String(pid),
          '-Selection',
          p,
          ...(fresh ? ['-NewFile'] : [])
        ],
        { windowsHide: true, timeout: 20000 }
      )
    const importBoth = async (file) => {
      await button('导入 LRC')
      pick(sw.pid, file)
      await tap('lyric-deck-import')
      pick(nw.pid, file)
    }
    await importBoth(invalid)
    await until(
      async () =>
        !deck()?.dirty &&
        deck()?.error?.includes('malformed') &&
        (await ref(
          "document.querySelector('.lyric-manager-error')?.textContent.includes('malformed')"
        )),
      'unsupported encoding leaves both drafts unchanged',
      8000
    )
    await importBoth(input)
    await until(
      async () =>
        deck()?.dirty &&
        deck()?.draftFirst === '[00:01.00]银色的雨' &&
        (await orig())?.includes('Night rain'),
      'BOM-tagged LRC through both native file pickers',
      8000
    )
    const sourceOut = path.join(dir, 'source-export.lrc'),
      nativeOut = path.join(dir, 'native-export.lrc')
    await button('导出 LRC')
    pick(sw.pid, sourceOut, true)
    await tap('lyric-deck-export')
    pick(nw.pid, nativeOut, true)
    await until(
      () => fs.existsSync(sourceOut) && fs.existsSync(nativeOut),
      'both LRC files exported',
      8000
    )
    const normalized = (s) => s.replaceAll('\r\n', '\n').trim()
    const native = fs.readFileSync(nativeOut, 'utf8'),
      source = fs.readFileSync(sourceOut, 'utf8')
    assert.equal(normalized(source), normalized(contents))
    assert.equal(normalized(native), normalized(source))
    assert(
      !Object.values(saved().tracks ?? {}).some((t) => t.original?.includes('银色的雨')),
      'exporting a draft must not save a track override'
    )
    record('file-roundtrip', { source, native, dirty: deck().dirty })
  }
  if (process.env.TWILIGHT_GPUI_VERIFY_LYRIC_SWITCH === '1') {
    const before = deck()?.draftFirst
    await ref(
      "[...document.querySelectorAll('.deck-action strong')].find(e=>e.textContent.trim()==='歌词显示样式').closest('button').click()"
    )
    await tap('lyric-deck-style')
    await until(
      async () =>
        deck()?.hiddenForStyle &&
        (await ref(
          "getComputedStyle(document.querySelector('.hifi-overlay')).visibility==='hidden'&&!!document.querySelector('.lyrics-customizer')"
        )),
      'HiFi steps aside for lyric style',
      8000
    )
    await click('[aria-label=关闭歌词个性化]')
    await hit('lyric-close')
    await until(
      async () =>
        !deck()?.hiddenForStyle &&
        (await ref(
          "getComputedStyle(document.querySelector('.hifi-overlay')).visibility==='visible'&&!document.querySelector('.lyrics-customizer')"
        )),
      'style returns to the same lyric tab',
      8000
    )
    assert.equal(deck().draftFirst, before)
    record('style-return', { expanded: deck().expanded, draftFirst: before })
  }
}
