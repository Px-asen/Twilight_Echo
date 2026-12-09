'use strict'
const { app, BrowserWindow, ipcMain, session } = require('electron'),
  fs = require('node:fs'),
  path = require('node:path'),
  assert = require('node:assert/strict'),
  s = require('./service.cjs')
const profile = fs.mkdtempSync(path.join(__dirname, 'profile-')),
  dir = __dirname
const batteryWidget=process.env.TWILIGHT_GPUI_SDK_WIDGET_ROOT?require('./sdk-battery-widget.cjs'):null
if(batteryWidget)batteryWidget.register(require('electron').protocol)
app.setPath('userData', profile)
app.commandLine.appendSwitch('lang', 'zh-CN')
app.commandLine.appendSwitch('force-device-scale-factor', '1')
app.commandLine.appendSwitch('disable-renderer-backgrounding')
app.commandLine.appendSwitch('disable-background-timer-throttling')
const presets = [
  ['aurora-reference', 'dark'],
  ['obsidian-glass', 'dark'],
  ['paper-light', 'pureWhite'],
  ['neon-gradient', 'dark'],
  ['studio-split', 'dark'],
  ['zen-minimal', 'pureWhite']
]
const defaultHome = process.env.TWILIGHT_GPUI_DEFAULT_HOME_PROBE,
  emptyHome = defaultHome?.startsWith('empty-')
const heroHost=defaultHome?.startsWith('hero-') ? require('./hero.cjs').create(defaultHome) : null
const signalHost=defaultHome==='signal' ? require('./signal.cjs').create(JSON.parse(fs.readFileSync(process.env.TWILIGHT_GPUI_SIGNAL_WIRE,'utf8'))) : null
const keyboardHost=process.env.TWILIGHT_GPUI_KEYBOARD ? require('./keyboard.cjs').create() : null
const rhineConsole=process.env.TWILIGHT_GPUI_RHINE_SHELL ? require('./rhine-console.cjs') : null
let queueRowsHost
let bookmarkHost
const tracks = signalHost?.referenceTracks ?? (emptyHome ? [] : require('./tracks.json')).map(
  ([id, title, artist, album, sampleRate, bitDepth, duration], i) => ({
    id,
    title,
    artist,
    album,
    source: 'local',
    sampleRate,
    bitDepth,
    duration: process.env.TWILIGHT_GPUI_LONG_RESUME && id==='a2' ? 1260 : duration,
    fileName: id + '.wav',
    filePath: 'C:/Music/' + id + '.wav',
    format: 'wav',
    cover: null,
    lyrics: null,
    size: 0,
    addedAt: 1764057600000 + i
  })
)
let settings,
  db,
  themes,
  win,
  tone = (heroHost || keyboardHost || rhineConsole || process.env.TWILIGHT_GPUI_QUEUE_ROWS || ['shelves', 'library', 'signal'].includes(defaultHome)) ? 'pureWhite' : 'dark',
  unknown = [],
  rendererErrors = []
const file = (n) => path.join(dir, n)
const settingsSnapshot = () => ({
  ...settings,
  settings,
  defaults: { cachePath: profile },
  paths: {
    settingsFile: path.join(profile, 'settings.json'),
    userDataPath: profile,
    activeCachePath: profile
  },
  appVersion: '0.20.0',
  platform: 'win32',
  windowTransparencySupported: false,
  restartRequired: false,
  restartReasons: []
})
const bootTheme = async () => ({
  library: await themes.load(),
  defaultTheme: s.TWILIGHT_DEFAULT_THEME
})
const queue = {
  id: 'shell-reference',
  revision: 1,
  total: tracks.length,
  index: emptyHome ? -1 : defaultHome === 'shelves' ? 11 : 0,
  occurrenceId: emptyHome ? null : defaultHome === 'shelves' ? 'occ-a12' : 'occ-a1',
  canUndo: false,
  undoLabel: null
}
const playback = {
  ...((process.env.TWILIGHT_GPUI_DRAWER_MOTION || process.env.TWILIGHT_GPUI_HOST_PANEL_MOTION) ? {
    codec:'pcm_s16le',decodedSampleFormat:'s16',decodedBitDepth:16,decodedSampleRate:48000,decodedChannels:2,
    sourceSampleRate:48000,sourceBitDepth:16,sourceChannels:2
  } : {}),
  state: emptyHome ? 'stopped' : 'paused',
  position: 0,
  positionSec: 0,
  positionSeconds: 0,
  duration: emptyHome ? 0 : tracks[queue.index].duration,
  durationSeconds: emptyHome ? 0 : tracks[queue.index].duration,
  sampleRate: 48000,
  channels: 2,
  volume: process.env.TWILIGHT_GPUI_DRAWER_MOTION ? 0.7 : 0,
  playbackRate: 1
}
let compactContract
let onlineHost
let shelfHost
const snap = () => ({
  protocolVersion: 1,
  epoch: 'preset-shell',
  sequence: queueRowsHost?.seq ?? keyboardHost?.seq ?? heroHost?.seq ?? 0,
  phase: 'ready',
  migrationRequired: false,
  libraryRevision: db.getMetadata().revision,
  pluginsRevision: 0,
  statisticsRevision: shelfHost?.statistics?.getRevision() ?? 0,
  bookmarksRevision: 0,
  playlistsRevision: queueRowsHost?.playlistRevision() ?? 0,
  versionsRevision: 0,
  ratingsRevision: 0,
  tagsRevision: 0,
  ...(queueRowsHost?.domainSnapshot?.() ?? {}),
  ...(bookmarkHost?.snapshot() ?? {}),
  libraryLoudness: null,
  loading: false,
  isStreamBuffering: false,
  track: tracks[queue.index] && defaultHome!=='hero-inactive' ? s.projectCoreTrack(tracks[queue.index], queue.occurrenceId) : null,
  playback:signalHost ? {...playback,...signalHost.playback} : playback,
  ...(signalHost?{settingsRevision:1,audioRevision:1}:{}),
  queue,
  error: null,
  ...(compactContract?.projection() ?? {}),
  mute: { muted: false, userVolume: 0, lastAudibleVolume: 0.5 }
})
async function core(n, p) {
  if(process.env.TWILIGHT_GPUI_COMMAND_PAGE && n==='extensions.execute') return require('./navigation-data.cjs').execute(p.command,p.args)
  if(process.env.TWILIGHT_GPUI_ACCOUNT_MOTION && (n==='providers.list' || n==='providers.call')) return require('./account-motion.cjs').core(n,p)
  if (bookmarkHost?.handles(n)) return bookmarkHost.command(n,p)
  if (rhineConsole?.queries.has(n)) return rhineConsole.queries.get(n)({s,settings,playback,queue,tracks})
  if(queueRowsHost?.handles(n)) return queueRowsHost.command(n,p)
  if(keyboardHost?.handles(n))return keyboardHost.command(n,p,{queue,tracks,playback,win,snap});
  if(heroHost?.handles(n)) return heroHost.command(n,p,{queue,tracks,playback,win,snap});
  if(signalHost){const value=signalHost.read(n);if(value!==undefined)return value;}
  if (onlineHost?.handles(n)) return onlineHost.read(n,p)
  if (shelfHost?.handles(n)) return await shelfHost.read(n, p)
  if (compactContract?.handles(n)) return compactContract.request(n, p)
  const empty = { items: [], revision: 0, offset: 0, total: 0, hasMore: false }
  switch (n) {
    case 'state.snapshot':
    case 'core.snapshot':
    case 'state.get':
      return snap()
    case 'metadata.entity.policy':
      if(process.env.TWILIGHT_GPUI_HISTORY_DISCLOSURE)return require('./history-disclosure.cjs').policy(s);
      return {
        ...s.metadataPolicyView({
          enabled: false,
          publicServiceApproved: false,
          contact: '',
          wikipediaText: false
        }),
        providers: [],
        sources: []
      }
    case 'library.metadata':
      return db.getMetadata()
    case 'library.tracks': {
      const page = db.queryTracks(p)
      return { ...page, tracks: page.tracks.map((t) => s.projectCoreTrack(t)) }
    }
    case 'library.collections':
      return db.queryCollections(p.kind, p.query)
    case 'library.artwork':
      return {
        revision: db.getMetadata().revision,
        items: (p.ids || []).map((id) => ({ id, cover: null }))
      }
    case 'queue.page':
      return {
        ...queue,
        offset: p.offset || 0,
        libraryRevision: db.getMetadata().revision,
        items: tracks.slice(p.offset || 0, (p.offset || 0) + (p.limit || 50)).map((t, index) => ({
          track: s.projectCoreTrack(t, 'occ-' + t.id),
          position: (p.offset || 0) + index,
          queueEntryId: 'occ-' + t.id,
          occurrenceId: 'occ-' + t.id
        }))
      }
    case 'playlists.state':
      return { revision: 0, playlists: [], libraryRevision: db.getMetadata().revision }
    case 'statistics.overview':
      return {
        revision: 0,
        days: {},
        artists: [],
        recorded: { seconds: 0, plays: 0, trackCount: 0, formats: [] },
        totalListeningTime: 0
      }
    case 'bookmarks.state':
      return { revision: 0, longTrackResumeSeconds: 1200 }
    case 'extensions.list':
      if(process.env.TWILIGHT_GPUI_NAVIGATION_DATA) return require('./navigation-data.cjs').extensions
      return process.env.TWILIGHT_GPUI_HOST_PANEL_MOTION ? [{pluginId:'fixture.motion',ui:[{pluginId:'fixture.motion',id:'panel',kind:'titleBarButton',title:'扩展面板'}],themes:[]}] : []
    case 'extensions.experiences':
      if(batteryWidget)return batteryWidget.experiences
      return process.env.TWILIGHT_GPUI_HOST_PANEL_MOTION ? [{pluginId:'fixture.motion',id:'panel',name:'扩展面板',launch:'panel',entry:'panel.html',bridgeVersion:1,version:'1.0.0'}] : []
    case 'workspace.history':
    case 'workspace.sessions':
      return { ...empty, contentRevision: 0 }
    case 'workspace.state':
      return { revision: 0, contentRevision: 0, sessions: 0, history: 0, error: null }
    case 'metadata.entity.tasks':
      return db.metadataTasks(p)
    case 'versions.page':
      return { ...empty, libraryRevision: db.getMetadata().revision, items: [] }
    case 'lyrics.state':
      return {
        revision: 0,
        contentRevision: 0,
        preferences: {
          globalOffsetMs: 0,
          showOriginal: true,
          showTranslation: true,
          showRomanization: false
        },
        current: emptyHome ? null : { trackId: 'a1', occurrenceId: 'occ-a1' },
        loadState: { trackId: emptyHome ? null : 'a1', status: 'empty' },
        error: null
      }
    case 'lyrics.current':
      return {
        revision: 0,
        contentRevision: 0,
        trackId: emptyHome ? null : 'a1',
        occurrenceId: emptyHome ? null : defaultHome === 'shelves' ? 'occ-a12' : 'occ-a1',
        lyrics: null,
        lines: []
      }
    case 'playback.diagnostics':
      return { status: 'stopped', backend: 'bridge-pcm', actualBackend: 'bridge-pcm' }
    case 'audio.dsp':
      return {
        revision: 0,
        processing: settings.audioProcessing,
        autoPreamp: null,
        headphoneCompensation: settings.headphoneCompensation,
        scenes: {
          revision: 0,
          scenes: [],
          activeSceneId: null,
          pinnedSceneId: null,
          graph: { revision: 0, nodes: [] },
          effectiveGraph: { revision: 0, nodes: [] }
        },
        convolver: { loaded: false }
      }
    case 'audio.dsp.status':
      return {
        revision: 0,
        requestedRevision: 0,
        appliedRevision: 0,
        applyState: 'idle',
        applyError: '',
        activeSceneId: null,
        totalLatencyFrames: 0,
        totalTailFrames: 0,
        nodes: []
      }
    case 'providers.list':
    case 'plugins.list':
      return []
    case 'catalog.query':
    case 'playlists.catalog':
    case 'statistics.tracks':
    case 'bookmarks.page':
      return empty
    case 'tags.list':
      return db.tagsList(p)
    default:
      throw Error('unprovided core ' + n)
  }
}
async function port(n, a) {
  if(process.env.TWILIGHT_GPUI_MINI_EQUALIZER && n==='miniPlayer.getBootstrap')return require('./mini-equalizer.cjs').bootstrap(s)
  if(process.env.TWILIGHT_GPUI_MINI_META_SWAP && n==='miniPlayer.command' && a[0]?.type==='next')return true
  if(process.env.TWILIGHT_GPUI_MINI_FAVORITE && n==='miniPlayer.command' && a[0]?.type==='toggle-favorite')return true
  if(process.env.TWILIGHT_GPUI_WORKSPACE_MOTION){
    if(n==='fonts.listInstalled' || n==='themeWorkshop.list') return []
    if(n==='discord.getStatus')return {enabled:false,connected:false,lastError:null}
    if(n==='settings.getCacheSize')return 0
  }
  if (rhineConsole?.ports.has(n)) return rhineConsole.ports.get(n)()
  if (queueRowsHost?.handlesHost?.(n)) return queueRowsHost.host(n, a)
  if (compactContract?.handles(n)) return compactContract.request(n, a[0])
  if (n === 'diagnostics.record') {
    for (const e of a[0] || [])
      if (e.level === 'error' && rendererErrors.length < 100) rendererErrors.push(e)
    return true
  }
  if (n === 'diagnostics.getStatus') return { debug: null }
  if (n === 'window.getState') return { maximized: false, fullscreen: false, focused: false }
  if (n === 'app.getUpdateState') return { status: 'idle', version: '0.20.0', available: false }
  if (n === 'switchTone') {
    tone = a[0]
    settings.theme = tone
    return settingsSnapshot()
  }
  if (n === 'app.getStartupSnapshot')
    return {
      settings: settingsSnapshot(),
      pendingNavigation: null,
      systemTone: tone,
      themeBootstrap: await bootTheme()
    }
  if(process.env.TWILIGHT_GPUI_WIZARD_FINISH_FEATURE&&n==='desktopLyrics.setEnabled')return Boolean(a[0])
  if (n === 'settings.get') return settingsSnapshot()
  if (n === 'settings.update') {
    Object.assign(settings, a[0])
    return settingsSnapshot()
  }
  if (n === 'themes.getBootstrap') return bootTheme()
  if (n === 'themes.list') return themes.load()
  if (n === 'themes.getSystemTone') return tone
  if (n === 'themes.setActive') {
    const changed = await themes.setActive(a[0], a[1])
    Object.assign(
      settings,
      await s.createInheritedThemeSettingsPatch(changed, settings),
      s.createThemePlayerBarSettingsPatch(changed, settings)
    )
    return changed
  }
  if (n === 'core.connect') return { ok: true, value: { connectionId: 'shell', snapshot: snap() } }
  if (n === 'core.cancel' || n === 'core.disconnect') return { ok: true, value: true }
  if (n === 'core.request') {
    const r = a[1]
    try {
      return { ok: true, value: await core(r.name, r.payload || {}) }
    } catch (e) {
      unknown.push(e.message)
      return { ok: false, error: { code: 'FAILED', message: e.message } }
    }
  }
  if (n === 'app.consumePendingNavigation') return null
  if (n === 'systemMedia.getNativeStatus') return { active: false }
  if (n === 'library.getStorageMode') return 'sqlite'
  if (n === 'app.getLocale') return 'zh-CN'
  if (n === 'app.getVersion') return '0.20.0'
  if (n === 'window.isMaximized') return false
  if (n === 'window.isFocused') return false
  unknown.push(n)
  throw Error('unprovided host ' + n)
}
function measure() {
  const defs = {
    shell: '.app-content-grid,.app-shell,.app-container',
    title: '.title-bar',
    menu: '.menu-btn',
    login: '.login-btn',
    titleControls: '.title-bar-end,.window-controls',
    nav: '.side-menu',
    navHost: '.app-shell-navigation',
    content: '.main-content',
    home: '.local-home-layout,.local-dashboard',
    hero: '.home-hero,.hero,.hero-card,.dashboard-hero',
    player: '.player-bar-shell',
    bar: '.player-bar,.compact-player-bar,.player-bar-compact',
    transport: '.player-controls,.playback-controls,.transport-controls',
    cover: '.player-cover,.album-cover',
    switcher: '.home-library-switch'
  }
  function rect(el) {
    const b = el.getBoundingClientRect(),
      c = getComputedStyle(el)
    let clip = {
      x: Math.max(0, b.x),
      y: Math.max(0, b.y),
      right: Math.min(innerWidth, b.right),
      bottom: Math.min(innerHeight, b.bottom)
    }
    for (let a = el.parentElement; a; a = a.parentElement) {
      const ac = getComputedStyle(a),
        r = a.getBoundingClientRect()
      if (/hidden|clip|auto|scroll/.test(ac.overflowX)) {
        clip.x = Math.max(clip.x, r.left)
        clip.right = Math.min(clip.right, r.right)
      }
      if (/hidden|clip|auto|scroll/.test(ac.overflowY)) {
        clip.y = Math.max(clip.y, r.top)
        clip.bottom = Math.min(clip.bottom, r.bottom)
      }
    }
    let visible =
      !el.closest('[data-te-playbar-hidden="true"]') &&
      el.checkVisibility({ checkOpacity: true, checkVisibilityCSS: true }) &&
      clip.right > clip.x &&
      clip.bottom > clip.y
    return {
      class: el.className?.baseVal ?? el.className,
      bounds: [b.x, b.y, b.width, b.height].map((v) => +v.toFixed(2)),
      visible,
      display: c.display,
      position: c.position,
      color: c.color,
      background: c.backgroundColor,
      backgroundImage: c.backgroundImage,
      borderColor: c.borderColor,
      radius: c.borderRadius,
      padding: c.padding,
      gap: c.gap,
      shadow: c.boxShadow,
      backdrop: c.backdropFilter,
      opacity: c.opacity,
      clipPath: c.clipPath,
      gridTemplateColumns: c.gridTemplateColumns,
      fontFamily: c.fontFamily,
      fontSize: c.fontSize,
      fontWeight: c.fontWeight,
      lineHeight: c.lineHeight,
      transform: c.transform
    }
  }
  const bounds = {}
  for (const [k, sel] of Object.entries(defs)) {
    const el = document.querySelector(sel)
    if (el) bounds[k] = rect(el)
  }
  const blocks = [
    ...document.querySelectorAll(
      '.local-home-layout h1,.local-home-layout h2,.local-home-layout h3,.local-dashboard h1,.local-dashboard h2,.local-dashboard h3'
    )
  ]
    .filter((e) => rect(e).visible)
    .map((e) => ({
      text: e.innerText,
      heading: rect(e),
      block: rect(e.closest('section,article') || e.parentElement)
    }))
  const css = getComputedStyle(document.documentElement),
    vars = {}
  for (const n of [
    '--te-primary-500',
    '--te-neutral-500',
    '--te-neutral-900',
    '--te-surface',
    '--te-card-bg',
    '--te-font-rounded',
    '--te-font-body',
    '--te-side-menu-width'
  ])
    vars[n] = css.getPropertyValue(n).trim()
  const controls = [
    ...document.querySelectorAll('.title-bar button,.side-menu button,.player-bar-shell button')
  ]
    .filter((e) => rect(e).visible)
    .map((e) => ({
      label: e.getAttribute('aria-label') || e.getAttribute('title') || e.innerText,
      ...rect(e)
    }))
  const surfaceSelectors = [
    '.app-shell-title',
    '.title-bar',
    '.app-shell-navigation',
    '.side-menu',
    '.main-content > *',
    '.local-home-layout > *',
    '.local-home-layout section',
    '.local-home-layout article',
    '.local-home-layout header',
    '.app-shell-player',
    '.player-bar-shell',
    '.player-bar-shell > *',
    '.player-bar-shell [class*=compact]',
    '.player-bar-shell .player-bar > *'
  ]
  const surfaces = [
    ...new Set(surfaceSelectors.flatMap((sel) => [...document.querySelectorAll(sel)]))
  ].map((el) => ({
    ...rect(el),
    tag: el.tagName,
    title: el.querySelector('h1,h2,h3')?.innerText,
    attrs: { ...el.dataset }
  }))
  const bar = document.querySelector('.player-bar-shell')
  const barPolicy = {
    mode: bar?.dataset.tePlaybarMode,
    visibility: bar?.dataset.tePlaybarVisibility,
    hidden: bar?.dataset.tePlaybarHidden === 'true',
    bounds: bar ? rect(bar).bounds : null
  }
  return {
    barPolicy,
    surfaces,
    viewport: [innerWidth, innerHeight],
    scale: devicePixelRatio,
    attrs: { ...document.documentElement.dataset },
    bodyClasses: document.body.className,
    menuExpanded: document.querySelector('.menu-btn')?.getAttribute('aria-expanded'),
    titlebar: document.querySelector('.title-bar')?.innerText,
    navText: document.querySelector('.side-menu')?.innerText,
    homeText: document.querySelector('.main-content')?.innerText,
    barText: document.querySelector('.player-bar-shell')?.innerText,
    css: vars,
    bounds,
    blocks,
    controls,
    diagnostics: window.shellDiagnostics?.()
  }
}
app
  .whenReady()
  .then(async () => {
    session.defaultSession.webRequest.onBeforeRequest(
      { urls: ['http://*/*', 'https://*/*'] },
      (_, cb) => cb({ cancel: true })
    )
    settings = {
      ...s.createDefaultSettings('win32'),
      onboardingCompleted: !process.env.TWILIGHT_GPUI_ONBOARDING_MOTION,
      ...(process.env.TWILIGHT_GPUI_NAVIGATION_DATA?{navigationPages:require('./navigation-data.cjs').settings}:{}),
      language: 'zh-CN',
      theme: tone,
      homePageMode: defaultHome === 'empty-local' ? 'local' : 'auto',
      startupHomePage: 'local',
      libraryFolders: emptyHome ? [] : ['C:/Music'],
      watchLibrary: false,
      windowTransparency: false,
      smtcEnabled: false,
      softwareVolume: 0,
      updateAutoCheck: false
    }
    if(process.env.TWILIGHT_GPUI_HISTORY_DISCLOSURE){settings.libraryFolders=[];Object.assign(settings.musicIdentification,{setup:'declined',newImports:false,history:false,ncmLocalFallback:true,sources:['musicbrainz','vocadb','theaudiodb','discogs','platform.ncm']})}
    if(process.env.TWILIGHT_GPUI_TRACK_INFO||process.env.TWILIGHT_GPUI_INBOX_FILES)settings.musicIdentification.setup='declined';
    if(heroHost){Object.assign(settings.playerBar,heroHost.bar);if(defaultHome==='hero-inactive'){queue.total=0;queue.index=-1;queue.occurrenceId=null;playback.state='stopped';playback.duration=playback.durationSeconds=0;}}
    if(keyboardHost)Object.assign(settings.playerBar,{mode:'compact',modeSource:'user',visibility:'visible'});
    if(process.env.TWILIGHT_GPUI_QUEUE_ROWS)Object.assign(settings.playerBar,{mode:'compact',modeSource:'user',visibility:'visible'});
    db = new s.LibraryDatabase(process.env.TWILIGHT_GPUI_MANUAL_MEMBERS ? path.join(profile,'manual.sqlite') : ':memory:')
    db.replaceDocument({
      version: 2,
      revision: 1,
      tracks,
      folders: emptyHome ? [] : ['C:/Music'],
      exclusions: []
    })
    if(process.env.TWILIGHT_GPUI_QUEUE_ROWS)queueRowsHost=await require('./queue-rows.cjs').create({s,tracks,db,queue,playback,snap,profile,window:()=>win})
    if (defaultHome === 'shelves')
      shelfHost = await require('./shelves.cjs').service({ s, tracks, db, profile, queue })
    themes = new s.ThemeLibraryRepository(path.join(profile, 'themes.json'), () =>
      s.createDefaultThemeLibraryDocument()
    )
    if (process.env.TWILIGHT_GPUI_COMPACT_CONTRACT) {
      compactContract = require('./compact-contract.cjs').create({
        s,
        db,
        tracks,
        queue,
        playback,
        snap,
        profile,
        settingsSnapshot,
        settings,
        window: () => win
      })
    }
    if (process.env.TWILIGHT_GPUI_PROVIDER_SEARCH_REFERENCE) onlineHost=require('./provider-search.cjs').open({db,s,snap})
    if (defaultHome === 'empty-online') onlineHost=await require('./dashboard.cjs').open(db)
    if(process.env.TWILIGHT_GPUI_CAST_SEGMENT)bookmarkHost=await require('./gpui-cast-segment-reference.cjs').create({s,tracks,playback,queue,snap,profile})
    if (process.env.TWILIGHT_GPUI_HIFI_BOOKMARKS)
      bookmarkHost=await require('./hifi-bookmarks.cjs').create({s,tracks,playback,queue,snap,profile,settings,settingsSnapshot})
    ipcMain.handle('oracleshell', async (_, n, ...args) => port(n, args))
    const sandboxedFeedback = process.env.TWILIGHT_GPUI_ACCOUNT_MOTION === '1' && process.env.TWILIGHT_GPUI_ACCOUNT_FEEDBACK === '1'
    win = new BrowserWindow({
      width: 1264,
      height: 727,
      show: false,
      frame: false,
      focusable: false,
      skipTaskbar: true,
      webPreferences: {
        offscreen: !process.env.TWILIGHT_GPUI_ACCOUNT_MOTION,
        backgroundThrottling: false,
        nodeIntegration: !sandboxedFeedback,
        contextIsolation: sandboxedFeedback,
        ...(sandboxedFeedback ? {sandbox:true,preload:file('account-feedback-preload.cjs')} : {})
      }
    })
    win.webContents.setAudioMuted(true)
    if(keyboardHost)s.installWindowCloseShortcut(win,()=>settings.shortcutEnabled?.closeWindow!==false)
    win.webContents.setFrameRate(30)
    if (process.env.TWILIGHT_GPUI_PROVIDER_SEARCH_REFERENCE) win.setContentSize(1120,692)
    else win.setContentSize(1264, 727)
    win.webContents.on('console-message', (_e, ...a) => {
      const msg = typeof a[0] === 'object' ? a[0].message : a[1]
      if (msg && !msg.includes('Electron Security')) rendererErrors.push(msg)
    })
    const js = (t) =>
        win.webContents.executeJavaScript(
          '(async()=>JSON.parse(JSON.stringify((await (' + t + '))??null)))()'
        ),
      sleep = (ms) => new Promise((r) => setTimeout(r, ms))
    const debug = async () => {
      fs.writeFileSync(
        file('debug.json'),
        JSON.stringify(
          {
            unknown: [...new Set(unknown)],
            rendererErrors: rendererErrors.slice(-60),
            page: await js(
              '({text:document.body.innerText,html:document.body.innerHTML.slice(0,3000),diag:window.shellDiagnostics?.()})'
            ).catch(String)
          },
          null,
          2
        )
      )
    }
    const wait = async (t, max = 12000) => {
      for (let i = 0; i < max / 100; i++) {
        if (await js('Boolean(' + t + ')')) return
        await sleep(100)
      }
      await debug()
      throw Error(t + ' (see debug.json)')
    }
    if(batteryWidget)batteryWidget.install(require('electron').protocol,process.env.TWILIGHT_GPUI_SDK_WIDGET_ROOT)
    if(process.env.TWILIGHT_GPUI_MINI_EQUALIZER){
      win.setContentSize(440,184);win.webContents.setFrameRate(60)
      await win.loadFile(file('bundle/fixture.html'),{query:{window:'mini-player'}})
      await require('./mini-equalizer.cjs').exercise({win,js,wait,sleep,file,s})
      win.destroy();db.close();app.quit();return
    }
    await win.loadFile(file('bundle/fixture.html'))
    if(process.env.TWILIGHT_GPUI_ONBOARDING_MOTION){
      if(process.env.TWILIGHT_GPUI_WIZARD_SCENES) {
        win.setContentSize(1040,720);win.webContents.setFrameRate(60)
        await require(process.env.TWILIGHT_GPUI_WIZARD_PRIMARY?'./wizard-primary.cjs':'./wizard-scenes.cjs')({win,js,wait,sleep,file,settings,settingsSnapshot,snap})
      } else await require('./onboarding-motion.cjs')({win,js,wait,sleep,file,settings,settingsSnapshot})
      win.destroy();db.close();app.quit();return
    }
    await wait(
      "document.querySelector('.title-bar') && document.querySelector('.main-content') && document.querySelector('.player-bar-shell')"
    )
    await js('document.fonts.ready.then(()=>true)')
    if(batteryWidget){try{await batteryWidget.exercise({win,js,wait,sleep,file})}catch(e){await debug();throw e}win.destroy();db.close();app.quit();return}
    if(process.env.TWILIGHT_GPUI_NAVIGATION_DATA){
      await require('./navigation-data.cjs').exercise({win,js,wait,sleep,file});win.destroy();db.close();app.quit();return
    }
    if(process.env.TWILIGHT_GPUI_HOST_PANEL_MOTION){
      await require('./host-panel-motion.cjs').exercise({win,js,wait,sleep,file})
      win.destroy();db.close();app.quit();return
    }
    if(process.env.TWILIGHT_GPUI_DRAWER_MOTION){
      await require('./drawer-motion.cjs').exercise({win,js,wait,sleep,file})
      win.destroy();db.close();app.quit();return
    }
    if(process.env.TWILIGHT_GPUI_ACCOUNT_MOTION){
      await require('./account-motion.cjs').exercise({win,js,wait,sleep,file});win.destroy();db.close();app.quit();return
    }
    if(process.env.TWILIGHT_GPUI_WORKSPACE_MOTION){
      await require('./workspace-motion.cjs').exercise({win,js,wait,sleep,file})
      win.destroy();db.close();app.quit();return
    }
    if(process.env.TWILIGHT_GPUI_ROUTE_MOTION){
      await require('./route-motion.cjs').exercise({win,js,wait,sleep,file,settings,settingsSnapshot});
      win.destroy();db.close();app.quit();return
    }
    if(process.env.TWILIGHT_GPUI_NAVIGATION_MOTION){
      await require('./navigation-motion.cjs').exercise({win,js,wait,sleep,file,snap})
      win.destroy();db.close();app.quit();return
    }
    if(bookmarkHost){await bookmarkHost.exercise({win,js,wait,sleep,file});win.destroy();db.close();app.quit();return;}
    if(rhineConsole){await rhineConsole.exercise({win,js,wait,sleep,file,unknown,rendererErrors});win.destroy();db.close();app.quit();return;}
    if(queueRowsHost){await queueRowsHost.exercise({win,js,wait,sleep,file});win.destroy();db.close();app.quit();return;}
    if(keyboardHost){await keyboardHost.exercise({win,js,wait,sleep,file,settings,settingsSnapshot});win.destroy();db.close();app.quit();return;}
    if (compactContract) {
      await compactContract.run({ js, win, wait, dir, unknown, rendererErrors })
      win.destroy()
      db.close()
      app.exit(0)
      return
    }

    if (onlineHost) {
      await onlineHost.exercise({js,win,wait,sleep,file})
      win.destroy(); db.close(); app.quit(); return
    }
    if(heroHost){await heroHost.exercise({win,js,wait,sleep,file,queue,db});win.destroy();db.close();app.quit();return;}
    if(signalHost){await require('./signal.cjs').exercise({win,js,wait,sleep,file});win.destroy();db.close();app.quit();return;}
    if (defaultHome === 'shelves') {
      await require('./shelves.cjs').exercise({
        win,
        js,
        wait,
        sleep,
        file,
        measure,
        shelfHost,
        debug
      })
      win.destroy()
      db.close()
      app.quit()
      return
    }
    if (defaultHome) {
      await require('./default-home.cjs').exercise({
        stage: defaultHome,
        db,
        win,
        settings,
        js,
        sleep,
        wait,
        file,
        measure,
        debug,
        unknown,
        rendererErrors
      })
      win.destroy()
      db.close()
      app.quit()
      return
    }
    const shots = []
    for (const [key, tone] of presets) {
      await js(`window.shellSwitch("builtin:${key}","${tone}")`)
      await wait(`document.documentElement.dataset.tePresetLayout==="${key}"`)
      await sleep(700)
      for (const open of [false, true]) {
        const menu = await js(
          "(()=>{const b=document.querySelector('.menu-btn');return b&&{shown:b.checkVisibility({checkOpacity:true,checkVisibilityCSS:true})&&b.offsetWidth>0,open:b.getAttribute('aria-expanded')==='true'}})()"
        )
        if (menu?.shown && menu.open !== open) {
          await js("document.querySelector('.menu-btn').click()")
          await wait(
            `document.querySelector('.menu-btn').getAttribute('aria-expanded')==='${open}'`
          )
        }
        await sleep(600)
        const state = await js('(' + measure.toString() + ')()')
        assert(!win.isVisible() && !win.isFocused())
        const store = state.diagnostics.store
        assert.deepStrictEqual(state.viewport, [1264, 727])
        assert.equal(state.scale, 1)
        assert.equal(store.player, tracks[0].title)
        assert.equal(store.playing, false)
        assert.equal(store.clock, 0)
        assert.equal(store.queue.total, 12)
        assert.equal(store.queue.occurrenceId, 'occ-a1')
        assert.equal(state.attrs.theme, tone)
        assert.equal(store.theme.id, 'builtin:' + key)
        if (!state.homeText?.trim() || !state.bounds.title?.visible || !state.barPolicy.mode) {
          await debug()
          throw Error('Incomplete original shell: ' + key + ' ' + open)
        }
        const name = key + '-' + (open ? 'open' : 'closed')
        state.playerBarSetting = settings.playerBar
        state.requestedMenu = open
        state.nativeVisible = win.isVisible()
        state.nativeFocused = win.isFocused()
        fs.writeFileSync(file(name + '.json'), JSON.stringify(state, null, 2))
        fs.writeFileSync(file(name + '.png'), (await win.webContents.capturePage()).toPNG())
        if (key === 'aurora-reference' && open && process.env.TWILIGHT_GPUI_ARCHIVE_ACTIONS)
          await require('./archive-actions.cjs')({ js, win, dir, wait, tracks })
        shots.push(name)
        console.log(
          name,
          JSON.stringify({
            home: state.homeText?.slice(0, 48),
            track: state.diagnostics?.store?.player,
            nav: state.bounds.nav?.bounds,
            bar: state.bounds.player?.bounds
          })
        )
      }
    }
    await debug()
    assert.deepEqual([...new Set(unknown)], [], 'unhandled fixture requests')
    assert.equal(rendererErrors.length, 0, 'see debug.json for original renderer errors')
    const geometry = shots.map((key) => {
      const f = JSON.parse(fs.readFileSync(file(key + '.json'), 'utf8'))
      return {
        frame: key,
        preset: f.attrs.tePresetLayout,
        tone: f.attrs.theme,
        menuExpanded: f.menuExpanded,
        nav: f.bounds.nav?.bounds,
        navVisible: f.bounds.nav?.visible,
        home: f.bounds.home?.bounds,
        title: f.bounds.title?.bounds,
        bar: f.barPolicy,
        headings: f.blocks.map((b) => ({ text: b.text, bounds: b.heading.bounds })),
        colors: f.css
      }
    })
    fs.writeFileSync(file('geometry.json'), JSON.stringify(geometry, null, 2))
    const frame = (key, m) =>
      `<figure><a href="${key}-${m}.png"><img alt="${key} ${m}" loading="lazy" src="${key}-${m}.png"></a><figcaption>${m === 'closed' ? '收起侧栏' : '展开侧栏'} · <a href="${key}-${m}.json">控件、布局和状态</a></figcaption></figure>`
    fs.writeFileSync(
      file('review.html'),
      `<!doctype html><html lang=zh-CN><meta charset=utf-8><meta name=viewport content="width=device-width,initial-scale=1"><title>六种内置主题 · 原版 Windows 外壳</title><style>body{max-width:1760px;margin:auto;padding:3vw;background:#18191a;color:#ecebf0;font:15px/1.6 system-ui,sans-serif}h1{font-size:clamp(30px,3.6vw,54px);margin:0}h2{margin:34px 0 4px}p{max-width:850px;color:#c3c0cc}a{color:#b7c4ff}section>div{display:grid;grid-template-columns:1fr 1fr;gap:14px}figure{margin:0}img{display:block;width:100%}figcaption{padding:4px 1px;color:#b9bbc0}@media(max-width:800px){section>div{grid-template-columns:1fr}}</style><h1>六种内置主题的原版外壳</h1><p>同一座 12 首无封面 WAV 的本地曲库，「01 · Daybreak」暂停在 0:00。左图和右图由原版标题栏按钮切换，保留每种主题真实的侧栏与播放条策略。</p><p>Windows 隐藏 Electron 窗口 · 1264×727 · 100% DPI · 简体中文 · 2026-11-25 14:30。<a href="geometry.json">核心尺寸与显隐</a> · <a href="result.json">复现配置</a></p>${presets
        .map(([k, t]) => {
          const alg = geometry.find((g) => g.preset === k && g.menuExpanded === 'true')
          return `<section><h2>${k}</h2><p>${t} · 侧栏 ${alg.nav[2]} px · ${alg.bar.mode} 播放条${alg.bar.hidden ? '（首页隐藏，保留状态槽）' : ''}</p><div>${frame(k, 'closed')}${frame(k, 'open')}</div></section>`
        })
        .join(
          ''
        )}<p>页面由未修改的 Electron 版 main.ts、App.vue 和各页面组件绘制。主题写入经过原版 ThemeLibraryRepository、Core 的窗口/播放条继承规则和 useThemeStore；曲库由原版 LibraryDatabase 读取。OS 服务和音频进程不运行，暂停队列由隔离测试桥提供。</p></html>`
    )
    fs.writeFileSync(
      file('result.json'),
      JSON.stringify(
        {
          shots,
          presets,
          fixture: 'catalog-table-tracks.json',
          view: [1264, 727],
          time: '2026-11-25T14:30:00+08:00',
          scope:
            'original full renderer, real theme repository/runtime + SQLite, isolated OS and playback ports'
        },
        null,
        2
      )
    )
    win.destroy()
    db.close()
    app.quit()
  })
  .catch(async (e) => {
    console.error(e.stack || e)
    app.exit(1)
  })
