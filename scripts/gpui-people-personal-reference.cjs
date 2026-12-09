'use strict'
// Mounted by gpui-people-reference.cjs on the original search route. Only IPC transport and fixture data are replaced.
const path = require('node:path')
const fs = require('node:fs')
const assert = require('node:assert/strict')

exports.prepare = ({ ref, out, esbuild }) => {
  for (const [file, name] of [
    ['libraryDatabasePreferences', 'preferences'],
    ['libraryDatabaseTags', 'tags']
  ]) {
    esbuild.buildSync({
      entryPoints: [path.join(ref, 'src/main/library/' + file + '.ts')],
      bundle: true,
      platform: 'node',
      format: 'cjs',
      outfile: path.join(out, 'source-' + name + '.cjs')
    })
  }
}

exports.connect = ({ out, sql }) => {
  const { LibraryDatabasePreferences, PREFERENCE_SCHEMA_SQL } = require(
    path.join(out, 'source-preferences.cjs')
  )
  const { LibraryDatabaseTags, TAG_SCHEMA_SQL } = require(path.join(out, 'source-tags.cjs'))
  // The source exploration test schema has only a two-column preference revision stub.
  const file = sql.prepare('PRAGMA database_list').get().file
  if (file) {
    const relative = path.relative(path.resolve(out), path.resolve(file)).split(path.sep)
    assert(
      relative.length === 2 &&
        /^sqlite-[a-z0-9]{6}$/i.test(relative[0]) &&
        relative[1] === 'graph.db',
      'refusing to change anything except a new isolated sqlite-*/graph.db fixture'
    )
  }
  if (
    !sql
      .prepare('PRAGMA table_info(metadata_identity_links)')
      .all()
      .some((c) => c.name === 'revision')
  )
    sql.exec('ALTER TABLE metadata_identity_links ADD COLUMN revision INTEGER NOT NULL DEFAULT 0;')
  sql.exec('DROP TABLE personal_preferences_state;')
  sql.exec(PREFERENCE_SCHEMA_SQL)
  sql.exec(TAG_SCHEMA_SQL)
  if (!sql.prepare("SELECT 1 FROM sqlite_master WHERE name='catalog_bindings'").get())
    sql.exec(
      'CREATE VIEW catalog_bindings AS SELECT s.*,0 AS preferred_recording FROM catalog_sources s;'
    )
  const transaction = (fn) => {
    sql.exec('BEGIN IMMEDIATE')
    try {
      const result = fn()
      sql.exec('COMMIT')
      return result
    } catch (e) {
      sql.exec('ROLLBACK')
      throw e
    }
  }
  const pref = new LibraryDatabasePreferences({ sql, transaction })
  const tags = new LibraryDatabaseTags({
    sql,
    transaction,
    contentRevision: () => 1,
    resolve: () => null
  })
  return (op, q) => {
    try {
      if (op === 'preferences.detail') return pref.detail(q.entityId)
      if (op === 'preferences.set') return pref.set(q, Date.now())
      const method = {
        'tags.entity': 'entity',
        'tags.list': 'list',
        'tags.members': 'members',
        'tags.recordings': 'recordings',
        'tags.create': 'create',
        'tags.rename': 'rename',
        'tags.delete': 'delete',
        'tags.member.set': 'memberSet'
      }[op]
      if (method) return tags[method](q, Date.now())
    } catch (e) {
      return { __sourceError: e.message, code: e.code }
    }
  }
}

exports.exercise = async ({ out, sql, js, wait, snap }) => {
  const dom = (script) => js('(()=>{' + script + '})()')
  const ready = (sel) =>
    wait(() => dom(`return !!document.querySelector(${JSON.stringify(sel + ':not(:disabled)')})`))
  const press = async (sel) => {
    await ready(sel)
    await dom(`document.querySelector(${JSON.stringify(sel)}).click()`)
  }
  const visible = (sel, text) =>
    wait(() =>
      dom(
        `return document.querySelector(${JSON.stringify(sel)})?.innerText?.includes(${JSON.stringify(text)})`
      )
    )
  const use = async (kind) => {
    const find = `[...document.querySelectorAll('.exploration-search>ul>li>button')].find(b=>b.innerText.includes('· ${kind}'))`
    await wait(() => dom('return !!' + find))
    await dom(find + '.click()')
    await visible('.personal-preferences h4', kind)
  }
  const shot = async (name, focus) => {
    await dom(`document.querySelector(${JSON.stringify(focus)}).scrollIntoView({block:'center'})`)
    await snap(name)
  }
  const favorite = '.personal-preferences .favorite-btn',
    ban = '.personal-preferences .ban-btn',
    header = '.music-tags .tags-header .soft-btn',
    add = '.tag-list [aria-label^="将当前条目加入"]'
  await use('作品')
  await press(favorite)
  await visible('.saved-preference', '喜欢')
  // The real storage revision advances after the Vue view's last read.
  sql
    .prepare("UPDATE personal_preferences_state SET revision=revision+1 WHERE profile_id='default'")
    .run()
  await press(ban)
  await visible('.pref-draft-box', '不推荐')
  await shot('preference-conflict', '.pref-draft-box')
  assert.equal(
    sql.prepare("SELECT state FROM personal_preference_values WHERE kind='work'").get().state,
    'favorite'
  )
  await press('.pref-header .ghost-btn')
  await press('.pref-draft-box .primary-btn')
  await visible('.saved-preference', '不推荐')
  await shot('work-preference', '.personal-preferences')
  await press(header)
  const input = '.music-tags input'
  await ready(input)
  await dom(
    `const t=document.querySelector('${input}');t.value='night';t.dispatchEvent(new Event('input',{bubbles:true}))`
  )
  await press('.music-tags form button[type="submit"]')
  await press('.tag-list [aria-label^="重命名"]')
  const rename = '.music-tags input:not([placeholder])'
  await ready(rename)
  await dom(
    `const t=document.querySelector(${JSON.stringify(rename)});t.value='dusk';t.dispatchEvent(new Event('input',{bubbles:true}))`
  )
  await dom(
    "const b=[...document.querySelectorAll('.music-tags button')].find(b=>b.innerText.trim()==='保存名称');b.click()"
  )
  await visible('.tag-list', 'dusk')
  await press(add)
  await visible('.tags-inline-body', 'dusk')
  await press('.tag-list .tag-name')
  await visible('.tag-detail', '库内歌曲')
  await shot('work-tag', '.tag-list')
  await press(header)
  await use('人物')
  await press(header)
  await press(add)
  await visible('.tags-inline-body', 'dusk')
  await press(header)
  await press(favorite)
  await visible('.saved-preference', '喜欢')
  await shot('artist-preference', '.personal-preferences')
  await use('作品')
  await visible('.saved-preference', '不推荐')
  await shot('work-return', '.personal-preferences')
  await press(ban)
  await visible('.saved-preference', '无偏好')
  const rows = sql
    .prepare(
      'SELECT e.id,e.kind FROM personal_tag_members m JOIN catalog_entities e ON e.id=m.entity_id ORDER BY e.id'
    )
    .all()
  assert.equal(rows.length, 2)
  await press(header)
  await press('.tag-list [aria-label^="删除"]')
  const confirm = await dom(
    "return [...document.querySelectorAll('.music-tags button')].some(b=>b.innerText.trim()==='确认删除标签')"
  )
  assert(confirm)
  await shot('delete-confirmation', '.music-tags .delete-confirmation')
  await dom(
    "const b=[...document.querySelectorAll('.delete-confirmation button')].find(b=>b.innerText.trim()==='保留标签');b.click()"
  )
  assert.equal(sql.prepare('SELECT count(*) AS n FROM personal_tags').get().n, 1)
  await press('.tag-list [aria-label^="删除"]')
  await dom(
    "document.querySelectorAll('.music-tags button').forEach(b=>{if(b.innerText.trim()==='确认删除标签')b.click()})"
  )
  await wait(() => !sql.prepare("SELECT id FROM personal_tags WHERE name='dusk'").get())
  fs.writeFileSync(
    path.join(out, 'source-actions.json'),
    JSON.stringify(
      {
        members: rows,
        preferences: sql
          .prepare('SELECT kind,state FROM personal_preference_values ORDER BY kind')
          .all(),
        tagsAfterConfirmedDelete: 0
      },
      null,
      2
    )
  )
}
