'use strict'
const fs = require('node:fs'),
  path = require('node:path'),
  { createRequire } = require('node:module'),
  { pathToFileURL } = require('node:url'),
  { execFileSync } = require('node:child_process')
async function main() {
  const [ref, out] = process.argv.slice(2, 4).map((p) => path.resolve(p)),
    req = createRequire(path.join(ref, 'package.json')),
    root = path.join(ref, 'src/renderer/src')
  fs.mkdirSync(out, { recursive: true })
  const sandboxedFeedback = process.argv.includes('--account-motion') && process.env.TWILIGHT_GPUI_ACCOUNT_FEEDBACK === '1'
  const cfg = path.join(out, 'fixture.html'),
    entry = path.join(out, 'shell-entry.mjs')
  fs.copyFileSync(path.join(__dirname, 'fixtures/gpui-preset-shell.mjs'), entry)
  if(process.env.TWILIGHT_GPUI_NOTICE_MOTION || process.env.TWILIGHT_GPUI_HISTORY_DISCLOSURE){
    fs.appendFileSync(entry, `
import {useAppNoticeStore as noticeStore} from '@renderer/stores/useAppNoticeStore';
window.noticeFixture={runs:0,clear(){noticeStore().clearNotices()},push(){const s=noticeStore();s.pushNotice({presentation:'toast',kind:'info',message:'歌曲已加入播放队列',sticky:true});s.pushNotice({kind:'success',message:'歌单导出完成',sticky:true,action:{label:'查看',run(){window.noticeFixture.runs++}}});s.pushNotice({presentation:'toast',kind:'warning',message:'找不到部分本地文件',sticky:true})}};
`)
    fs.copyFileSync(path.join(__dirname,'fixtures/gpui-notice-motion.cjs'),path.join(out,'notice-motion.cjs'))
    if(process.env.TWILIGHT_GPUI_METADATA_SOFT)fs.copyFileSync(path.join(__dirname,'fixtures/gpui-metadata-soft-buttons.cjs'),path.join(out,'metadata-soft-buttons.cjs'))
    if(process.env.TWILIGHT_GPUI_HISTORY_DISCLOSURE)fs.copyFileSync(path.join(__dirname,'fixtures/gpui-history-disclosure.cjs'),path.join(out,'history-disclosure.cjs'))
  }
  if (process.argv.includes('--rhine-console')) {
    fs.appendFileSync(entry, fs.readFileSync(path.join(__dirname,'fixtures/gpui-rhine-shell-entry.mjs'),'utf8'))
    fs.copyFileSync(path.join(__dirname,'fixtures/gpui-rhine-shell-console.cjs'),path.join(out,'rhine-console.cjs'))
  }
  fs.writeFileSync(
    cfg,
    '<!doctype html><html lang="zh-CN"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"></head><body><div id="app"></div><script>window.shellWire=(n,...args)=>require("electron").ipcRenderer.invoke("oracleshell",n,...args)</script><script type="module" src="./shell-entry.mjs"></script></body></html>'.replace('<script>window.shellWire=(n,...args)=>require("electron").ipcRenderer.invoke("oracleshell",n,...args)</script>', sandboxedFeedback ? '' : '$&')
  )
  if (sandboxedFeedback) fs.writeFileSync(path.join(out,'account-feedback-preload.cjs'),"const {contextBridge,ipcRenderer}=require('electron');contextBridge.exposeInMainWorld('shellWire',(name,...args)=>ipcRenderer.invoke('oracleshell',name,...args))")
  if (!process.argv.includes('--reuse')) {
    const { build } = await import(pathToFileURL(req.resolve('vite'))),
      vue = (await import(pathToFileURL(req.resolve('@vitejs/plugin-vue')))).default
    await build({
      root: out,
      publicDir: path.join(ref, 'resources'),
      cacheDir: path.join(out, 'vite-cache'),
      configFile: false,
      base: './',
      logLevel: 'error',
      plugins: [vue()],
      define: {
        __TWILIGHT_AUTOMIX_EVALUATION__: 'false',
        'process.env.NODE_ENV': '"production"',
        'process.env': '{}'
      },
      resolve: {
        alias: [
          {
            find: /^(?:(?:\.\.?\/)+(?:shared\/)?|src\/shared\/)i18n\/translate(?:\.ts)?$/,
            replacement: path.join(ref, 'src/shared/i18n/translateRenderer.ts')
          },
          { find: '@renderer', replacement: root },
          { find: 'vue', replacement: req.resolve('vue/dist/vue.esm-bundler.js') },
          {
            find: 'pinia',
            replacement: path.join(
              path.dirname(req.resolve('pinia/package.json')),
              'dist/pinia.mjs'
            )
          }
        ]
      },
      build: {
        target: 'esnext',
        outDir: path.join(out, 'bundle'),
        emptyOutDir: true,
        rollupOptions: { input: cfg }
      }
    })
  }
  const svc = path.join(out, 'svc.mts'),
    mods = {
      ...(process.env.TWILIGHT_GPUI_COMPACT_CONTRACT
        ? { CorePlayerPresentationService: 'core/playback/presentationService' }
        : {}),
      ...(process.argv.includes('--rhine-console') ? {buildSignalPath:'shared/remoteDsp',normalizeDeviceProfileProcessing:'shared/audioDeviceProfiles'} : {}),
      ...(process.argv.includes('--hifi-bookmarks') ? {CoreBookmarksService:'core/bookmarks/service'} : {}),
      ...(process.argv.includes('--mini-equalizer')?{DEFAULT_MINI_PLAYER_SETTINGS:'shared/miniPlayer',EMPTY_MINI_PLAYER_STATE:'shared/miniPlayer'}:{}),
      LibraryDatabase: 'main/library/libraryDatabase',
      metadataPolicyView: 'core/library/entityMetadataProvider',
      CoreStatisticsService: 'core/listening/service',
      recordListeningSeconds: 'core/listening/model',
      ThemeLibraryRepository: 'main/themes/themeLibraryRepository',
      createDefaultThemeLibraryDocument: 'shared/theme',
      TWILIGHT_DEFAULT_THEME: 'shared/theme',
      createDefaultSettings: 'core/settings/normalization',
      projectCoreTrack: 'core/projections',
      createThemePlayerBarSettingsPatch: 'core/settings/windowInheritance',
      createInheritedThemeSettingsPatch: 'core/settings/windowInheritance'
    }
  if(process.env.TWILIGHT_GPUI_HISTORY_DISCLOSURE)Object.assign(mods,{metadataConfiguration:'main/coreProcess/metadataConfiguration',CoreEntityMetadataService:'core/library/entityMetadataService',MusicBrainzWikiProvider:'core/library/entityMetadataProvider',MusicBrainzDetailsProvider:'core/library/entityMetadataProvider',MusicBrainzIdentificationProvider:'core/library/musicIdentificationProvider',PublicArtworkProvider:'core/library/publicArtworkProvider',PublicMusicSource:'core/library/publicMusicSources',publicMetadataSources:'shared/metadataProviders'});
  if (process.argv.includes('--keyboard')) mods.installWindowCloseShortcut = 'main/app/windowShortcuts'
  if (process.argv.includes('--queue-rows')) Object.assign(mods, { CorePlaylistService: 'core/playlists/service', createLogicalTrackModel: 'shared/logicalTrackModel', libraryQueueTrack: 'core/playback/libraryTrack' })
  if (process.argv.includes('--manual-members')) Object.assign(mods, { CorePlaylistService: 'core/playlists/service', createLogicalTrackModel: 'shared/logicalTrackModel', CorePlaylistSubmission: 'core/playlists/submission', createPreferencesPlaylistRepository: 'core/playlists/preferencesRepository' })
  if (process.env.TWILIGHT_GPUI_MANUAL_SINGLE) Object.assign(mods, { CoreMetadataService:'core/library/metadataService', CorePlaylistSourceEdits:'core/playlists/sourceEdits',WorkshopRepository:'main/themes/workshopRepository' })
  if(process.argv.includes('--cast-segment'))Object.assign(mods,{CoreCastService:'core/cast/service',createCastBackend:'core/cast/backend',SourceResources:'core/playback/sourceResources',createCastPcmSegments:'adapters-node/castPcmSegments',nodeCorePorts:'adapters-node/index'});
  if(process.env.TWILIGHT_GPUI_INBOX_FILES)Object.assign(mods,{LocalLibraryScanServiceClient:"main/library/libraryScanServiceClient",CoreLibraryMaintenance:"core/library/maintenanceService",CoreDuplicatesService:"core/library/duplicatesService",runLibraryTagWorker:"core/library/tagWorker",nodeCorePorts:"adapters-node/index",CoreStateDatabase:"main/library/coreStateDatabase",CoreInboxService:"core/library/inboxService",emptyCoreStateCounts:"shared/coreState"});
  if(process.env.TWILIGHT_GPUI_VERSION_ENTRIES)Object.assign(mods,{CoreRecordingVersions:'core/playlists/recordingVersions',CoreRecordingCatalog:'core/playlists/recordingCatalog',CoreStateDatabase:'main/library/coreStateDatabase',CoreInboxService:'core/library/inboxService',emptyCoreStateCounts:'shared/coreState'});
  fs.writeFileSync(
    svc,
    Object.entries(mods)
      .map(([n, f]) => `export {${n}} from ${JSON.stringify(path.join(ref, 'src', f + '.ts'))}`)
      .join(';')
  )
  req('esbuild').buildSync({
    entryPoints: [svc],
    bundle: true,
    platform: 'node',
    target: 'es2022',
    format: 'cjs',
    external: ['electron', 'node:*'],
    define: {
      'import.meta.url': JSON.stringify(pathToFileURL(path.join(out, 'service.cjs')).href)
    },
    outfile: path.join(out, 'service.cjs')
  })
  if (process.env.TWILIGHT_GPUI_COMPACT_CONTRACT)
    fs.copyFileSync(
      path.join(__dirname, 'fixtures/gpui-compact-contract.cjs'),
      path.join(out, 'compact-contract.cjs')
    )
  fs.copyFileSync(
    path.join(__dirname, 'fixtures/catalog-table-tracks.json'),
    path.join(out, 'tracks.json')
  )
  fs.copyFileSync(
    path.join(__dirname, 'fixtures/gpui-preset-shell-electron.cjs'),
    path.join(out, 'capture.cjs')
  )
  if (process.env.TWILIGHT_GPUI_ARCHIVE_ACTIONS)
    fs.copyFileSync(
      path.join(__dirname, 'fixtures/gpui-archive-source-actions.cjs'),
      path.join(out, 'archive-actions.cjs')
    )
  if (process.argv.includes('--online-dashboard')) {
    fs.copyFileSync(
      path.join(__dirname, 'fixtures/gpui-online-dashboard-reference.cjs'),
      path.join(out, 'dashboard.cjs')
    )
    fs.copyFileSync(
      path.join(__dirname, 'fixtures/discovery-provider/index.mjs'),
      path.join(out, 'dashboard-provider.mjs')
    )
  }
  if (process.argv.includes('--shelves'))
    fs.copyFileSync(
      path.join(__dirname, 'fixtures/gpui-home-shelves-electron.cjs'),
      path.join(out, 'shelves.cjs')
    )
  if(process.argv.includes('--home-signal'))fs.copyFileSync(path.join(__dirname,'fixtures/gpui-home-signal-electron.cjs'),path.join(out,'signal.cjs'));
  if(process.argv.includes('--home-hero'))fs.copyFileSync(path.join(__dirname,'fixtures/gpui-home-hero-electron.cjs'),path.join(out,'hero.cjs'));
  if(process.argv.includes('--keyboard'))fs.copyFileSync(path.join(__dirname,'fixtures/gpui-keyboard-electron.cjs'),path.join(out,'keyboard.cjs'));
  if(process.argv.includes('--queue-rows'))fs.copyFileSync(path.join(__dirname,'fixtures/gpui-queue-reference.cjs'),path.join(out,'queue-rows.cjs'));
  if(process.argv.includes('--manual-members'))fs.copyFileSync(path.join(__dirname,'fixtures/gpui-manual-members-reference.cjs'),path.join(out,'queue-rows.cjs'));
  if(process.env.TWILIGHT_GPUI_MANUAL_SINGLE)fs.copyFileSync(path.join(__dirname,'fixtures/gpui-manual-single-reference.cjs'),path.join(out,'manual-single.cjs'));
  if(process.env.TWILIGHT_GPUI_TRACK_INFO){fs.copyFileSync(path.join(__dirname,'fixtures/gpui-track-info-reference.cjs'),path.join(out,'track-info.cjs'));fs.copyFileSync(path.join(__dirname,'fixtures/track-info-data.json'),path.join(out,'track-info-data.json'));}
  if(process.env.TWILIGHT_GPUI_PLAYLIST_SHELF){fs.copyFileSync(path.join(__dirname,'fixtures/gpui-playlist-library-reference.cjs'),path.join(out,'shelf-library.cjs'));fs.copyFileSync(path.join(__dirname,'fixtures/gpui-playlist-library-cards.json'),path.join(out,'shelf-cards.json'));}
  if(process.env.TWILIGHT_GPUI_INBOX_FILES)fs.copyFileSync(path.join(__dirname,"fixtures/gpui-inbox-files-reference.cjs"),path.join(out,"inbox-files.cjs"));
  if(process.env.TWILIGHT_GPUI_VERSION_ENTRIES)fs.copyFileSync(path.join(__dirname,'fixtures/gpui-version-entries-reference.cjs'),path.join(out,'version-entries.cjs'));
  if(process.argv.includes('--manual-members') && process.env.TWILIGHT_GPUI_DIALOG_MOTION)fs.copyFileSync(path.join(__dirname,'fixtures/gpui-dialog-motion.cjs'),path.join(out,'dialog-motion.cjs'));
  if(process.argv.includes('--manual-members') && process.env.TWILIGHT_GPUI_MANUAL_CONTROLS)fs.copyFileSync(path.join(__dirname,'fixtures/gpui-manual-controls-reference.cjs'),path.join(out,'manual-controls.cjs'));
  const env = { ...process.env }
  if (process.argv.includes('--sdk-battery-widget')) {
    env.TWILIGHT_GPUI_SDK_WIDGET_ROOT=path.join(ref,'sdk/examples/sidebar-widget/ui')
    fs.copyFileSync(path.join(__dirname,'fixtures/gpui-sdk-battery-widget.cjs'),path.join(out,'sdk-battery-widget.cjs'))
  }
  if (process.argv.includes('--navigation-data')) {
    env.TWILIGHT_GPUI_NAVIGATION_DATA='1'
    if (env.TWILIGHT_GPUI_COMMAND_PAGE) fs.copyFileSync(path.join(__dirname,'fixtures/gpui-plugin-command-page.cjs'),path.join(out,'plugin-command-page.cjs'))
    fs.copyFileSync(path.join(__dirname,'fixtures/gpui-navigation-data.cjs'),path.join(out,'navigation-data.cjs'))
  }
  if (process.argv.includes('--host-panel-motion')) {
    env.TWILIGHT_GPUI_HOST_PANEL_MOTION = '1'
    fs.copyFileSync(path.join(__dirname,'fixtures/gpui-host-panel-motion.cjs'),path.join(out,'host-panel-motion.cjs'))
  }
  if (process.argv.includes('--drawer-motion')) {
    env.TWILIGHT_GPUI_DRAWER_MOTION = '1'
    fs.copyFileSync(path.join(__dirname, 'fixtures/gpui-drawer-motion.cjs'), path.join(out, 'drawer-motion.cjs'))
  }
  if (process.argv.includes('--mini-equalizer')) {
    env.TWILIGHT_GPUI_MINI_EQUALIZER='1'
    if(process.env.TWILIGHT_GPUI_MINI_META_SWAP)fs.copyFileSync(path.join(__dirname,'fixtures/gpui-mini-meta.cjs'),path.join(out,'mini-meta.cjs'))
    if(process.env.TWILIGHT_GPUI_MINI_MARQUEE)fs.copyFileSync(path.join(__dirname,'fixtures/gpui-mini-marquee.cjs'),path.join(out,'mini-marquee.cjs'))
    fs.copyFileSync(path.join(__dirname,'fixtures/gpui-mini-equalizer.cjs'),path.join(out,'mini-equalizer.cjs'))
  }
  if (process.argv.includes('--account-motion')) {
    env.TWILIGHT_GPUI_ACCOUNT_MOTION='1'
    if(process.env.TWILIGHT_GPUI_ACCOUNT_FEEDBACK==='1')fs.copyFileSync(path.join(__dirname,'fixtures/gpui-account-feedback.cjs'),path.join(out,'account-feedback.cjs'))
    for (const [src,dst] of [['gpui-account-motion.cjs','account-motion.cjs'],[process.env.TWILIGHT_GPUI_ACCOUNT_FEEDBACK==='1'?'gpui-account-feedback-provider.mjs':'gpui-account-motion-provider.mjs','account-provider.mjs']]) fs.copyFileSync(path.join(__dirname,'fixtures',src),path.join(out,dst))
  }
  if (process.argv.includes('--wizard-scenes')) {
    env.TWILIGHT_GPUI_ONBOARDING_MOTION='1'
    env.TWILIGHT_GPUI_WIZARD_SCENES='1'
    if(process.env.TWILIGHT_GPUI_WIZARD_PRIMARY)fs.copyFileSync(path.join(__dirname,'fixtures/gpui-wizard-primary.cjs'),path.join(out,'wizard-primary.cjs'))
    fs.copyFileSync(path.join(__dirname,'fixtures/gpui-wizard-scenes.cjs'),path.join(out,'wizard-scenes.cjs'))
  }
  if (process.argv.includes('--onboarding-motion')) {
    env.TWILIGHT_GPUI_ONBOARDING_MOTION='1'
    fs.copyFileSync(path.join(__dirname,'fixtures/gpui-onboarding-motion.cjs'),path.join(out,'onboarding-motion.cjs'))
  }
  if (process.argv.includes('--workspace-motion')) {
    env.TWILIGHT_GPUI_WORKSPACE_MOTION='1'
    fs.copyFileSync(path.join(__dirname,'fixtures/gpui-name-entry-motion.cjs'),path.join(out,'name-entry-motion.cjs'))
    fs.copyFileSync(path.join(__dirname,'fixtures/gpui-workspace-motion.cjs'),path.join(out,'workspace-motion.cjs'))
  }
  if (process.argv.includes('--route-motion')) {
    env.TWILIGHT_GPUI_ROUTE_MOTION = '1'
    fs.copyFileSync(path.join(__dirname, 'fixtures/gpui-route-motion.cjs'), path.join(out, 'route-motion.cjs'))
  }
  if (process.argv.includes('--navigation-motion')) {
    env.TWILIGHT_GPUI_NAVIGATION_MOTION = '1'
    fs.copyFileSync(path.join(__dirname, 'fixtures/gpui-navigation-motion.cjs'), path.join(out, 'navigation-motion.cjs'))
  }
  if(process.argv.includes('--provider-search')) {
    env.TWILIGHT_GPUI_PROVIDER_SEARCH_REFERENCE = '1'
    const receipts = process.argv[process.argv.indexOf('--provider-search') + 1]
    if (!receipts || receipts.startsWith('--')) throw Error('Pass the four-source evidence directory and --revision=<run> after --provider-search')
    const revision = process.argv.find(arg=>arg.startsWith('--revision='))?.slice('--revision='.length)
    if (!/^r[0-9]+$/.test(revision||'')) throw Error('A specific native evidence --revision is required')
    const inputs = ['bili','qq','kugou','ytm'].map(id=>{
      const data=JSON.parse(fs.readFileSync(path.join(receipts,id+'-audio-'+revision,'reference-input.json'),'utf8'))
      if(data.registration.id!==id || data.track.source!==id)throw Error('Incorrect reference input: '+id)
      // The renderer is offline: use the same unavailable-cover fallback as the native window.
      data.track.cover=null
      delete data.track.coverSource
      return data
    })
    fs.writeFileSync(path.join(out,'provider-inputs.json'),JSON.stringify(inputs))

    fs.copyFileSync(path.join(__dirname,'fixtures/gpui-provider-search-reference.cjs'),path.join(out,'provider-search.cjs'))
  }
  if(process.env.TWILIGHT_GPUI_INBOX_FILES)env.TWILIGHT_GPUI_INBOX_SCAN_ENTRY=path.join(ref,'out/main/libraryScanService.js')
  if (process.argv.includes('--cast-segment')) {
    env.TWILIGHT_GPUI_CAST_SEGMENT='1';
    env.TWILIGHT_GPUI_CAST_NODE=process.execPath;
    env.TWILIGHT_GPUI_CAST_ADDON=path.join(ref,'resources/audio-engine/twilight_audio_node.node');
    for(const name of ['gpui-cast-segment-reference.cjs','gpui-cast-loopback.cjs'])fs.copyFileSync(path.join(__dirname,'fixtures',name),path.join(out,name));
  }
  if (process.argv.includes('--hifi-bookmarks')) {
    env.TWILIGHT_GPUI_HIFI_BOOKMARKS='1'
    fs.copyFileSync(path.join(__dirname,'fixtures/gpui-hifi-bookmarks-reference.cjs'),path.join(out,'hifi-bookmarks.cjs'))
  }
  if (process.argv.includes('--rhine-console')) {
    if (!env.TWILIGHT_GPUI_RHINE_REFERENCE_PACKAGE) throw Error('Set TWILIGHT_GPUI_RHINE_REFERENCE_PACKAGE to the installed Rhine package directory')
    env.TWILIGHT_GPUI_RHINE_SHELL = '1'
  }
  if(process.argv.includes('--keyboard'))env.TWILIGHT_GPUI_KEYBOARD='1'
  if(process.argv.includes('--queue-rows'))env.TWILIGHT_GPUI_QUEUE_ROWS='1'
  if(process.argv.includes('--manual-members')){env.TWILIGHT_GPUI_QUEUE_ROWS='1';env.TWILIGHT_GPUI_MANUAL_MEMBERS='1'}
  delete env.ELECTRON_RUN_AS_NODE
  if (process.argv.includes('--default-home'))
    fs.copyFileSync(
      path.join(__dirname, 'fixtures/gpui-default-home-electron.cjs'),
      path.join(out, 'default-home.cjs')
    )
  for (const stage of (process.argv.includes('--route-motion') || process.argv.includes('--workspace-motion') || process.argv.includes('--onboarding-motion') || process.argv.includes('--account-motion') || process.argv.includes('--wizard-scenes') || process.argv.includes('--mini-equalizer')) ? ['empty-auto'] : process.argv.includes('--provider-search') ? ['empty-provider-search'] : process.argv.includes('--home-hero') ? ['hero-visible','hero-auto-standard','hero-hidden','hero-auto','hero-inactive'] : process.argv.includes('--home-signal') ? ['signal'] : process.argv.includes('--online-dashboard')
    ? ['empty-online']
    : process.argv.includes('--shelves')
      ? ['shelves']
      : process.argv.includes('--default-home')
        ? ['empty-local', 'empty-auto', 'library']
        : ['']) {
    execFileSync(req('electron'), [...(sandboxedFeedback ? [] : ['--no-sandbox']), path.join(out, 'capture.cjs')], {
      cwd: out,
      env: { ...env, TWILIGHT_GPUI_DEFAULT_HOME_PROBE: stage },
      windowsHide: true,
      stdio: 'inherit',
      timeout: 150000
    })
  }
}
main().catch((e) => {
  console.error(e)
  process.exitCode = 1
})
