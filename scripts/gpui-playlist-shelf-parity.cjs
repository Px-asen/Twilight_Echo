// Existing mixed playlist shelf, driven by normal UI on both fresh QA profiles.
'use strict'
const { execFileSync } = require('node:child_process')
const { join } = require('node:path')
const { writeFileSync } = require('node:fs')
const { evaluate } = require('./theme-visual-regression.cjs')
const assert = require('node:assert/strict')
exports.check = async ({
  cdp,
  capture,
  candidateWindow: nw,
  referenceWindow: sw,
  readCandidateState: ui,
  captureOne,
  until,
  output,
  env
}) => {
  const ref = (e) => evaluate(cdp, e)
  const sleep = (ms) => new Promise((ok) => setTimeout(ok, ms))
  const win = (cmd, ...args) =>
    execFileSync(capture, [cmd, String(nw.hwnd), String(nw.pid), ...args.map(String)], {
      env,
      windowsHide: true,
      timeout: 12000
    })
  const hit = async (id) => {
    const r = await until(
      () => ui()?.elements?.[id]?.find((r) => r[2] > 0 && r[3] > 0),
      'clickable ' + id,
      8000
    )
    const z = nw.dpi / 96
    win('--client-click', Math.round((r[0] + r[2] / 2) * z), Math.round((r[1] + r[3] / 2) * z))
  }
  const click = (sel) =>
    until(
      () =>
        ref(
          `(()=>{const e=document.querySelector(${JSON.stringify(sel)});if(!e)return false;e.click();return true})()`
        ),
      sel,
      8000
    )
  const exists = (sel) => ref('!!document.querySelector(' + JSON.stringify(sel) + ')')
  const rname = (title, kind) =>
    'Array.from(document.querySelectorAll(".playlist-card")).find(e=>e.querySelector(".card-copy strong")?.textContent===' +
    JSON.stringify(title) +
    ' && e.querySelector(".card-kind")?.textContent.trim()===' +
    JSON.stringify(kind) +
    ')'
  const entry = (name, aggregate) =>
    ui()?.playlists?.find((p) => p.title === name && p.is_aggregate === aggregate)
  const pair = async (name) => {
    await sleep(450)
    captureOne(sw, 'electron-shelf-' + name)
    captureOne(nw, 'gpui-shelf-' + name)
  }
  await ref(
    "document.querySelector('dialog.metadata-setup[open] button')?.click();if(document.querySelector('.menu-btn')?.getAttribute('aria-expanded')==='false')document.querySelector('.menu-btn').click();true"
  )
  if (ui()?.elements?.['consent-decline']) await hit('consent-decline')
  await click('[data-page-id="playlists"]')
  if (!ui().menuOpen) await hit('tb-menu')
  if (!ui().expandedGroups?.includes('local-library')) await hit('nav-group-local-library')
  await hit('nav-child-playlists')
  await until(() => ui()?.page === 'playlists', 'native shelf')
  await until(() => exists('.playlist-library'), 'source shelf')
  if (ui().menuOpen) await hit('tb-menu')
  await ref(
    "if(document.querySelector('.menu-btn')?.getAttribute('aria-expanded')==='true')document.querySelector('.menu-btn').click();true"
  )
  const create = async (name, agg, inspect = false) => {
    const label = agg ? '新建聚合歌单' : '新建歌单'
    const panel = agg ? '.create-aggregate-dialog' : '.create-dialog'
    await ref(
      `Array.from(document.querySelectorAll('.library-actions button')).find(e=>e.textContent.trim()===${JSON.stringify(label)}).click()`
    )
    await hit(agg ? 'pl-new-agg-btn' : 'pl-new-btn')
    await until(() => exists(panel + ' input'), 'source ' + label)
    await until(() => ui()?.dialog === label, 'native ' + label)
    if (inspect) {
      await pair('new-aggregate')
      await click('.create-aggregate-btn-primary')
      await hit('dlg-confirm')
      await until(() => exists('.create-aggregate-error'), 'source empty name error')
      await until(
        () => ui()?.playlistDialogError?.includes('请输入聚合歌单名称'),
        'native empty name error'
      )
    }
    await ref(
      `(()=>{const i=document.querySelector(${JSON.stringify(panel + ' input')});i.value=${JSON.stringify(name)};i.dispatchEvent(new Event('input',{bubbles:true}));i.dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',bubbles:true}));return true})()`
    )
    if(inspect)await hit('shelf-aggregate-name') // Blank submit focused the validation button; a user returns to the field. 
    win('--text', name)
    win('--key', 'enter')
    await until(() => !ui()?.dialog && entry(name, agg), 'saved ' + label, 10000)
    await until(
      () =>
        ref(
          '!!(' +
            rname(name, agg ? '聚合' : '应用') +
            ') && !document.querySelector(' +
            JSON.stringify(panel) +
            ')'
        ),
      'source saved ' + label
    )
  }
  await create('棚架一号', false)
  await create('棚架一号', true, true)
  await create('棚架二号', true)
  await create('棚架一号', true)
  assert.equal(ui().playlists.filter((p) => p.title === '棚架一号').length, 2)
  const id = entry('棚架一号', true).id,
    card = rname('棚架一号', '聚合')
  const setSourceSearch = (value) =>
    ref(
      `(()=>{const i=document.querySelector('.library-toolbar input');i.value=${JSON.stringify(value)};i.dispatchEvent(new Event('input',{bubbles:true}))})()`
    )
  await setSourceSearch('聚合')
  await hit('playlist-library-search')
  win('--text', '聚合')
  await until(() => ui()?.playlistSearch === '聚合', 'native type filter')
  await until(
    () =>
      ref(
        "[...document.querySelectorAll('.card-kind')].every(e=>e.textContent.trim()==='聚合') && document.querySelectorAll('.card-kind').length===2"
      ),
    'source type filter'
  )
  await setSourceSearch('')
  win('--key', 'end')
  win('--key', 'backspace')
  win('--key', 'backspace')
  await until(() => ui()?.playlistSearch === '', 'cleared native type filter')
  await ref(card + '.querySelector("[aria-label=置顶]").click()')
  await hit('pl-pin-' + id)
  await until(() => ui().playlists[0]?.id === id && ui().playlists[0]?.pinned, 'native pin reorder')
  await until(() => ref(card + '.querySelector("[aria-label=取消置顶]")!==null'), 'source pin')
  await pair('pinned')
  await ref(card + '.querySelector(".card-open").click()')
  await hit('pl-card-' + id)
  await until(() => ui()?.aggregateDetail?.name === '棚架一号', 'open aggregate detail')
  await until(() => exists('.aggregate-detail-tools'), 'open source detail')
  await click('.back-btn')
  await hit('tb-back')
  await until(() => exists('.playlist-library'), 'returned to mixed shelf')
  await until(
    () => ui()?.detailSection !== 'playlistDetail' && ui()?.elements?.['pl-new-agg-btn']?.length,
    'returned to native shelf'
  )
  const before = ui().playlists.length
  await hit('pl-delete-' + id)
  await until(() => ui()?.dialog === '删除歌单', 'delete confirmation')
  await hit('dlg-cancel')
  assert.ok(entry('棚架一号', true))
  assert.equal(before, ui().playlists.length)
  // Accept/dismiss the real Chromium confirm prompt via CDP, without replacing window.confirm.
  await cdp.send('Page.enable')
  const confirm = async (accept) => {
    await ref('setTimeout(()=>' + card + '.querySelector("[aria-label=删除歌单]").click(),0); true')
    await until(
      async () => {
        try {
          await cdp.send('Page.handleJavaScriptDialog', { accept })
          return true
        } catch {
          return false
        }
      },
      'source deletion prompt',
      6000
    )
  }
  await confirm(false)
  assert.ok(await ref('!!(' + card + ')'))
  await confirm(true)
  await hit('pl-delete-' + id)
  await until(() => ui()?.dialog === '删除歌单', 'second delete confirmation')
  await hit('dlg-confirm')
  await until(
    () => !entry('棚架一号', true) && entry('棚架一号', false),
    'aggregate delete retained same-name manual playlist'
  )
  await until(
    () => ref('!(' + card + ') && !!(' + rname('棚架一号', '应用') + ')'),
    'source deletion'
  )
  writeFileSync(
    join(output, 'shelf-scenarios.json'),
    JSON.stringify(
      {
        typeFilter: true,
        emptyNameRejected: true,
        separateNameSpaces: true,
        idempotentCreate: true,
        pin: true,
        detailBack: true,
        confirmedDelete: true
      },
      null,
      2
    )
  )
}
