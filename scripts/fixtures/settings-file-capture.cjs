const { app, BrowserWindow, ipcMain, session } = require('electron'),
  fs = require('node:fs'),
  path = require('node:path'),
  assert = require('node:assert/strict')
const {
  CoreSettingsRepository,
  ThemeLibraryRepository,
  CoreSettingsService,
  CoreSettingsBackupService,
  createDefaultThemeLibraryDocument
} = require('./source-service.cjs')
const temp = fs.mkdtempSync(path.join(__dirname, 'original-settings-'))
app.setPath('userData', temp)
app.disableHardwareAcceleration()
app.commandLine.appendSwitch('disable-renderer-backgrounding')
app.commandLine.appendSwitch('disable-background-timer-throttling')
app.commandLine.appendSwitch('force-device-scale-factor', '1')
async function run() {
  const cache = path.join(temp, 'cache')
  const repo = new CoreSettingsRepository({
    changed: () => {},
    filePath: path.join(temp, 'settings.json'),
    environment: { platform: 'win32', defaultCachePath: cache, resolvePath: path.resolve }
  })
  const themes = new ThemeLibraryRepository(
    path.join(temp, 'theme-library.json'),
    createDefaultThemeLibraryDocument
  )
  repo.update({
    developerMode: true,
    softwareVolume: 0.28,
    onlineLyricsFallback: true,
    lightAccentColor: 'rose',
    language: 'zh-CN'
  })
  const core = new CoreSettingsService({
    repository: repo,
    authorizePaths: async (p) => p,
    configureLibrary: async () => {},
    serialize: (fn) => fn(),
    schedule: () => () => {},
    failed: (e) => {
      throw e
    },
    audio: {
      setAutoMixMode: async () => true,
      invalidateAutoMixSource: () => undefined,
      stop: async () => {}
    },
    importEffects: { prepare: async (p) => p, apply: async () => ({}), rollback: async () => {} }
  })
  const service = new CoreSettingsBackupService({
    settings: core,
    normalize: (p) => repo.normalize(p),
    themes,
    validateThemeAssets: async () => false,
    pluginTheme: async () => null,
    themesChanged: () => {}
  })
  const log = []
  ipcMain.handle('settings-fixture', async (_, op, q) => {
    log.push(op)
    if (op === 'export') return service.export()
    if (op === 'import') {
      const data = await service.import(
        { revision: core.state().revision, json: q },
        new AbortController().signal
      )
      return {
        ...data.settings,
        settings: data.settings,
        defaults: { cachePath: cache },
        paths: {
          settingsFile: path.join(temp, 'settings.json'),
          userDataPath: temp,
          activeCachePath: cache
        },
        windowTransparencySupported: false,
        restartReasons: []
      }
    }
    return null
  })
  const win = new BrowserWindow({
    show: false,
    focusable: false,
    skipTaskbar: true,
    frame: false,
    width: 1264,
    height: 727,
    useContentSize: true,
    webPreferences: {
      offscreen: true,
      nodeIntegration: true,
      sandbox: false,
      contextIsolation: false,
      backgroundThrottling: false
    }
  })
  win.webContents.setAudioMuted(true)
  session.defaultSession.on('will-download', (_, item) => {
    item.setSavePath(path.join(temp, item.getFilename()))
  })
  // Chromium must not structured-clone DOM nodes, FontFaceSet or JS functions.
  // Renderer setup/actions are void. Only explicit readbacks return JSON-compatible data.
  const js = (s) => win.webContents.executeJavaScript(s),
    pause = () => new Promise((r) => setTimeout(r, 100))
  await win.loadFile(path.join(__dirname, 'index.html'))
  await js('document.fonts.ready.then(() => true)')
  await js(
    "prepareSettingsEvidence('dark','system','solid');document.documentElement.removeAttribute('style')"
  )
  await js(
    `const old=window.api;window.api=new Proxy(old,{get:(o,k)=>k!=='settings'?o[k]:new Proxy(o[k],{get:(s,n)=>n==='exportBackup'?()=>require('electron').ipcRenderer.invoke('settings-fixture','export'):n==='importBackup'?(q)=>require('electron').ipcRenderer.invoke('settings-fixture','import',q):s[n]})});window.answers=[];window.prompts=[];window.confirm=msg=>{window.prompts.push(msg);return window.answers.shift()??false};window.picks=[];const file=document.querySelector('.visually-hidden-file-input');file.click=()=>{const f=window.picks.shift(); if(f==null)return;const dt=new DataTransfer();dt.items.add(new File([f],'fixture.json',{type:'application/json'}));file.files=dt.files;file.dispatchEvent(new Event('change',{bubbles:true}));}; void 0;`
  )
  const click = async (s, label) => {
    await js(
      `[...document.querySelector(${JSON.stringify(s)}).querySelectorAll('button')].find(b=>b.textContent.trim()===${JSON.stringify(label)}).click()`
    )
    await pause()
    await pause()
  }
  const snap = async (n, sel) => {
    await js(`document.querySelector(${JSON.stringify(sel)}).scrollIntoView({block:'center'})`)
    await pause()
    assert(!win.isVisible() && !win.isFocused())
    fs.writeFileSync(
      path.join(__dirname, 'electron-' + n + '.png'),
      (await win.webContents.capturePage()).toPNG()
    )
  }
  const backup = '#setting-settings-backup',
    reset = '#setting-reset-settings'
  await snap('backup', backup)
  await click(backup, '导出')
  await snap('export', backup)
  assert(log.includes('export'))
  const flat = JSON.stringify({ language: 'en', theme: 'dark', developerMode: true })
  await js(`window.answers.push(false);window.picks.push(${JSON.stringify(flat)})`)
  await click(backup, '导入')
  assert(!log.includes('import'))
  await snap('cancel', backup)
  await js(`window.answers.push(true);window.picks.push(${JSON.stringify(flat)})`)
  await click(backup, '导入')
  assert.equal(repo.read().language, 'en-US')
  await snap('import', backup)
  await js("window.answers.push(true);window.picks.push('{bad')")
  await click(backup, '导入')
  assert.equal(repo.read().language, 'en-US')
  await snap('invalid', backup)
  await snap('groups', reset)
  for (const label of ['外观与播放条', '播放与音效', '播放页歌词', '桌面歌词']) {
    await js('window.answers.push(false)')
    await click(reset, label)
  }
  const wire = await service.export()
  fs.writeFileSync(path.join(__dirname, 'source-export.json'), wire)
  await core.flush()
  await service.shutdown()
  fs.writeFileSync(
    path.join(__dirname, 'source-result.json'),
    JSON.stringify(
      {
        profile: temp,
        log,
        prompts: await js('window.prompts'),
        language: repo.read().language,
        volume: repo.read().softwareVolume
      },
      null,
      2
    )
  )
  win.destroy()
  app.quit()
}
app
  .whenReady()
  .then(run)
  .catch((e) => {
    console.error(e)
    app.exit(1)
  })
