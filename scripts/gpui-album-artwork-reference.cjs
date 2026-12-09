// Exercise the original file input, bitmap decoder, staged editor and SQLite payload.
'use strict'
const { PNG } = require('pngjs'),
  { writeFileSync, readFileSync } = require('node:fs'),
  { join } = require('node:path'),
  assert = require('node:assert/strict')
module.exports = async ({
  cdp,
  rclick,
  rr,
  reference,
  captureOne,
  referenceWindow,
  refDb,
  output
}) => {
  const root = '.album-metadata-dialog[open]',
    editor = root + ' .personal-metadata-editor',
    field = editor + ' input[type=file]'
  const expr = (selector, body) =>
    '(()=>{const e=document.querySelector(' +
    JSON.stringify(selector) +
    ');return e&&(' +
    body +
    ')})()'
  const pick = (sel, label) =>
    reference(
      expr(
        sel,
        'Array.from(e.querySelectorAll("button")).find(b=>b.innerText.trim()===' +
          JSON.stringify(label) +
          '&&!b.disabled)?.click()'
      )
    )
  const has = (sel, label) =>
    expr(
      sel,
      'Array.from(e.querySelectorAll("button")).some(b=>b.innerText.trim()===' +
        JSON.stringify(label) +
        '&&!b.disabled)'
    )
  const input = async (f) => {
    const { root: node } = await cdp.send('DOM.getDocument')
    const { nodeId } = await cdp.send('DOM.querySelector', { nodeId: node.nodeId, selector: field })
    assert.ok(nodeId, 'visible metadata file input')
    await cdp.send('DOM.setFileInputFiles', { nodeId, files: [f] })
  }
  const [a, b] = JSON.parse(readFileSync(join(output, 'rating-targets.json'), 'utf8'))
  const row = (id) => {
    const r = refDb
      .prepare('SELECT payload FROM metadata_artwork_overrides WHERE entity_id=?')
      .get(id)
    return r ? JSON.parse(r.payload) : null
  }
  const png = new PNG({ width: 96, height: 64 })
  for (let y = 0; y < 64; y++)
    for (let x = 0; x < 96; x++) {
      let i = 4 * (y * 96 + x)
      const disc = Math.hypot(x - 59, y - 27) < 19
      png.data.set(
        disc
          ? [246, 189, 119, 255]
          : [37 + Math.floor(x / 6), 56 + Math.floor(y / 4), 78 + Math.floor(x / 3), 255],
        i
      )
    }
  const bytes = PNG.sync.write(png),
    image = join(output, 'manual-artwork-fixture.png'),
    bad = join(output, 'not-an-image.png')
  writeFileSync(image, bytes)
  writeFileSync(bad, Buffer.from('not an image'))
  const originalCover = refDb
    .prepare("SELECT json_extract(payload,'$.cover') c FROM tracks WHERE id=?")
    .get('visual-search:0').c
  const report = []
  const rec = async (name) => {
    await new Promise((r) => setTimeout(r, 220))
    captureOne(referenceWindow, 'electron-artwork-' + name)
    let v = row(a.id)
    report.push({ name, mode: v?.mode ?? null, text: await reference(expr(root, 'e.innerText')) })
  }
  await rclick('.album-sources-trigger')
  await pick(root, '身份与整理')
  await rr(expr(field, '!e.disabled'), 'curation file control')
  await input(bad)
  await rr(expr(editor, '!!e.querySelector("[role=alert]")'), 'decoder rejected invalid image')
  assert.equal(row(a.id), null)
  await input(image)
  await rr(
    expr(editor, 'e.querySelector("img.artwork-preview")?.naturalWidth===96'),
    'full decoded preview'
  )
  await rec('draft')
  assert.equal(row(a.id), null)
  await pick(editor, '保存图片')
  await rr(expr(editor, 'e.innerText.includes("替换资料图片")'), 'saved manual image')
  const v = row(a.id)
  assert.equal(v.mode, 'value')
  assert.deepEqual(Buffer.from(v.dataUrl.split(',')[1], 'base64'), bytes)
  await pick(root, '专辑资料')
  await rr(
    expr(root, 'e.querySelector("[role=tab][aria-selected=true]")?.innerText.trim()==="专辑资料"'),
    'return to actual album overview'
  )
  // SongList deliberately disables artwork display on the local album metadata slot.
  // Saving this picture is distinct from replacing the album cover.
  assert.equal(await reference(expr(root, '!!e.querySelector("img[alt*=手工资料图片]")')), false)
  await rec('overview-after-save')
  await pick(root, '身份与整理')
  await pick(editor, '隐藏资料图片')
  await rr(has(editor, '确认隐藏'), 'hide confirmation')
  await pick(editor, '取消')
  assert.equal(row(a.id).mode, 'value')
  await pick(editor, '隐藏资料图片')
  await pick(editor, '确认隐藏')
  await rr(expr(editor, 'e.innerText.includes("已隐藏资料图片")'), 'hide receipt')
  assert.equal(row(a.id).mode, 'clear')
  await rec('hidden')
  await pick(editor, '恢复自动图片')
  await rr(has(editor, '确认恢复自动图片'), 'reset confirmation')
  await pick(editor, '确认恢复自动图片')
  await rr(
    expr(
      editor,
      'Array.from(e.querySelectorAll("[role=status]")).some(v=>v.innerText.trim()==="已恢复自动图片")'
    ),
    'completed restore receipt'
  )
  assert.equal(row(a.id), null)
  assert.equal(row(b.id), null)
  assert.equal(
    refDb
      .prepare("SELECT json_extract(payload,'$.cover') c FROM tracks WHERE id=?")
      .get('visual-search:0').c,
    originalCover
  )
  await rec('automatic')
  // A project has its own artwork slot; use actual JPEG and WebP files, not aliases of the PNG.
  await rclick(root + ' .metadata-layers button:nth-child(2)')
  await rr(
    expr(
      root,
      'e.querySelector(".metadata-layers button:nth-child(2)")?.getAttribute("aria-pressed")==="true"'
    ),
    'project artwork layer'
  )
  let project
  for (const [type, extension, color] of [
    ['image/jpeg', 'jpg', '#915128'],
    ['image/webp', 'webp', '#237976']
  ]) {
    const url = await reference(
      "(()=>{const c=document.createElement('canvas');c.width=43;c.height=71;const g=c.getContext('2d');g.fillStyle=" +
        JSON.stringify(color) +
        ";g.fillRect(0,0,43,71);g.fillStyle='#d5c99f';g.fillRect(7,11,29,6);return c.toDataURL(" +
        JSON.stringify(type) +
        ',0.9)})()'
    )
    assert.ok(url.startsWith('data:' + type + ';base64,'))
    const path = join(output, 'project-artwork.' + extension)
    writeFileSync(path, Buffer.from(url.split(',')[1], 'base64'))
    await rr(expr(field, '!e.disabled'), 'project picker ready')
    await input(path)
    await rr(
      expr(editor, 'e.querySelector("img.artwork-preview")?.naturalHeight===71'),
      'project replacement decoded'
    )
    await pick(editor, '保存图片')
    await rr(
      expr(
        editor,
        'e.innerText.includes("资料图片已保存")&&!e.querySelector("img.artwork-preview")'
      ),
      'project picture saved'
    )
    const rows = refDb
      .prepare(
        "SELECT entity_id FROM metadata_artwork_overrides WHERE json_extract(payload,'$.dataUrl')=?"
      )
      .all(url)
    assert.equal(rows.length, 1)
    assert.notEqual(rows[0].entity_id, a.id)
    assert.notEqual(rows[0].entity_id, b.id)
    if (project) assert.equal(project, rows[0].entity_id)
    project = rows[0].entity_id
    assert.equal(row(a.id), null)
  }
  writeFileSync(
    join(output, 'artwork-source-oracle.json'),
    JSON.stringify(
      {
        subject: a.id,
        other: b.id,
        project,
        width: 96,
        height: 64,
        byteLength: bytes.length,
        renderedInAlbumOverview: false,
        stages: report
      },
      null,
      2
    )
  )
}
