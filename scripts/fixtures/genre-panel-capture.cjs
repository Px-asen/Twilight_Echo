const { app, BrowserWindow, ipcMain } = require('electron'),
  fs = require('node:fs'),
  path = require('node:path'),
  assert = require('node:assert/strict'),
  { DatabaseSync } = require('node:sqlite')
const { LibraryDatabaseGenres, GENRE_SCHEMA_SQL } = require('./source-service.cjs')
const fixture = JSON.parse(fs.readFileSync(path.join(__dirname, 'fixture.json'), 'utf8')),
  profile = fs.mkdtempSync(path.join(__dirname, 'electron-profile-'))
app.setPath('userData', profile)
app.disableHardwareAcceleration()
app.commandLine.appendSwitch('force-device-scale-factor', '1')
app.commandLine.appendSwitch('disable-renderer-backgrounding')
app.commandLine.appendSwitch('disable-background-timer-throttling')
app
  .whenReady()
  .then(async () => {
    const db = new DatabaseSync(path.join(profile, 'genres.sqlite'))
    db.exec(
      'CREATE TABLE catalog_sources(id TEXT);CREATE TABLE catalog_memberships(source_id TEXT);' +
        GENRE_SCHEMA_SQL
    )
    const service = new LibraryDatabaseGenres({
      sql: db,
      transaction(f) {
        db.exec('BEGIN')
        try {
          const r = f()
          db.exec('COMMIT')
          return r
        } catch (e) {
          db.exec('ROLLBACK')
          throw e
        }
      },
      collectionExists: () => true
    })
    for (const [name, nameEn] of fixture.genres)
      service.edit({ action: 'create', revision: service.revision(), name, nameEn, parentId: null })
    for (const [id, key, provider, values] of fixture.evidence)
      service.ingest({
        target: { kind: 'collection', id },
        key,
        provider,
        origin: 'source',
        provenance: 'fixture',
        raw: { format: 'array', values }
      })
    ipcMain.handle('genres', (_, op, args) => {
      switch (op) {
        case 'genres.tree':
          return service.tree(args)
        case 'genres.unmapped':
          return service.unmapped(args)
        case 'genres.edit':
          return service.edit(args)
        case 'genres.map':
          return service.map(args)
        default:
          throw Error(op)
      }
    })
    const win = new BrowserWindow({
      width: 1264,
      height: 727,
      frame: false,
      useContentSize: true,
      show: false,
      focusable: false,
      skipTaskbar: true,
      webPreferences: {
        offscreen: true,
        backgroundThrottling: false,
        nodeIntegration: true,
        contextIsolation: false,
        sandbox: false
      }
    })
    win.webContents.setAudioMuted(true)
    await win.loadFile(path.join(__dirname, 'index.html'))
    const js = (s) => win.webContents.executeJavaScript(s),
      pause = () => new Promise((r) => setTimeout(r, 110))
    await js('document.fonts.ready')
    const click = async (label, scope = 'document') => {
      await js(
        `(()=>{const b=[...${scope}.querySelectorAll('button')].find(b=>b.textContent.trim()===${JSON.stringify(label)});if(!b||b.disabled)throw Error("disabled/missing "+${JSON.stringify(label)});b.click()})()`
      )
      await pause()
    }
    const field = async (selector, val) => {
      await js(
        `(()=>{const i=document.querySelector(${JSON.stringify(selector)});i.value=${JSON.stringify(val)};i.dispatchEvent(new Event('input',{bubbles:true}));})()`
      )
      await pause()
    }
    const search = async (tree, val) => {
      await field(
        tree ? '.genre-browser .search-controls input' : '.unmapped-browser .search-controls input',
        val
      )
      await click(
        tree ? '查找' : '查找原词',
        tree
          ? "document.querySelector('.genre-browser')"
          : "document.querySelector('.unmapped-browser')"
      )
    }
    const raw = async (provider, term) => {
      await js(
        `[...document.querySelectorAll('.raw-values button')].find(b=>b.innerText.includes(${JSON.stringify(provider)})&&b.querySelector('strong').textContent===${JSON.stringify(term)}).click()`
      )
      await pause()
    }
    const node = async (name, action) => {
      await js(
        `(()=>{const li=[...document.querySelectorAll('.genre-nodes li')].find(e=>e.querySelector('strong').textContent===${JSON.stringify(name)});const b=${action ? `[...li.querySelectorAll('button')].find(b=>b.textContent.includes(${JSON.stringify(action)}))` : "li.querySelector('.node-name')"};if(!b||b.disabled)throw Error('node missing');b.click()})()`
      )
      await pause()
    }
    const snap = async (name, sel) => {
      if (sel)
        await js(`document.querySelector(${JSON.stringify(sel)}).scrollIntoView({block:'center'})`)
      else await js('window.scrollTo(0,0)')
      await pause()
      assert(!win.isVisible() && !win.isFocused())
      fs.writeFileSync(
        path.join(__dirname, 'electron-' + name + '.png'),
        (await win.webContents.capturePage()).toPNG()
      )
      fs.writeFileSync(
        path.join(__dirname, 'source-' + name + '.json'),
        JSON.stringify(
          await js(
            "({text:document.querySelector('.genre-workspace').innerText,buttons:[...document.querySelectorAll('.genre-workspace button')].map(b=>({label:b.innerText,disabled:b.disabled}))})"
          ),
          null,
          2
        )
      )
    }
    await snap('closed')
    await click('整理流派与未映射原词')
    await snap('open')
    await click('下一页流派')
    await snap('paged', '.genre-browser .pagination')
    await click('上一页流派')
    await search(true, 'Jazz')
    await search(false, 'Night Jazz')
    await raw('local', 'Night Jazz')
    await node('爵士', '用作映射目标')
    await snap('mapping')
    await click('确认映射')
    assert.equal(service.unmapped({ search: 'Night Jazz' }).items.length, 1)
    await raw('qq', 'Night Jazz')
    await click('忽略此原词')
    await js("document.querySelector('.ignored-filter input').click()")
    await pause()
    await raw('qq', 'Night Jazz')
    await snap('ignored')
    await click('恢复待整理')
    await raw('qq', 'Night Jazz')
    await click('以原词新建流派')
    await field('.genre-editor label:nth-of-type(1) input', '月夜爵士')
    await field('.genre-editor label:nth-of-type(2) input', 'Moonlit Jazz')
    await click('选择上级')
    await snap('picking')
    await node('爵士', '用作上级')
    await click('创建并映射')
    await search(true, 'Moonlit Jazz')
    await node('月夜爵士')
    await snap('edit')
    await field('.genre-editor label:nth-of-type(1) input', '深夜爵士')
    await click('不设上级')
    await click('保存流派')
    await search(true, 'Moonlit Jazz')
    await node('深夜爵士')
    await field('.genre-editor label:nth-of-type(1) input', '保留的草稿')
    const outside = service.edit({
      revision: service.revision(),
      action: 'create',
      name: '新分类',
      nameEn: 'New category'
    })
    await js('window.genreRevision(' + outside.revision + ')')
    await pause()
    await snap('stale')
    assert(await js("document.querySelector('[role=alert]').textContent.includes('重新读取')"))
    await click('重新读取分类')
    await click('取消编辑')
    await search(true, 'Jazz')
    await node('爵士', '下一级')
    await snap('children')
    db.close()
    win.destroy()
    app.quit()
  })
  .catch((e) => {
    console.error(e)
    app.exit(1)
  })
