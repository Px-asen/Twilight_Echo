'use strict'
// Map every seeded native tour slot to an actual source surface. A related domain run is not a golden for that slot.
const fs = require('node:fs'),
  path = require('node:path'),
  assert = require('node:assert/strict')
const root = path.resolve(__dirname, '..'),
  evidence = path.resolve(process.env.TWILIGHT_EVIDENCE_ROOT || root),
  source = path.resolve(process.argv[2] || '../Project/Twilight_Echo')
const comp = 'components/',
  shell = comp + 'LocalDashboard.vue',
  song = comp + 'SongList.vue',
  dsp = comp + 'DspRackPage.vue',
  eq = comp + 'EqualizerPage.vue'
const p = '.cache/parity/',
  appearance = p + 'm4-appearance-1795360136743/m4-appearance-report.json',
  nativeSearch = p + 'settings-search-20261125/review.html',
  settings = p + 'settings-updates-current/review.html',
  eqProof = p + 'eq-workbench-accepted/review.html'
const records = [
  [0, shell, '空曲库：首次导入或接入音源', p + 'default-home/review.html'],
  [1, shell, '深色首页：读取真实曲库或流媒体模块', p + 'm1d/final/report.json'],
  [2, shell, '浅色首页：相同曲库、相同首页设置', p + 'default-home/review.html'],
  [3, comp + 'SideMenu.vue', '展开侧栏、选择页面并恢复焦点', p + 'default-home/review.html'],
  [4, song, '歌曲表：排序、选择同名但不同来源的曲目并播放', 'docs/GPUI_LIBRARY_TABLE.md'],
  [
    5,
    comp + 'song-list/AlbumCard.vue',
    '从专辑卡进入具体发行并返回原位置',
    p + 'release-browse-shipped/release-browse-result.json'
  ],
  [
    6,
    comp + 'song-list/ArtistDetailPage.vue',
    '从列表进入同名艺人中的正确身份',
    p + 'artist-window-settled/pair-artist-profile-overview.png'
  ],
  [
    7,
    comp + 'PlayingMusic.vue',
    '歌词随真实播放位置变化，跳句后仍跟随',
    'docs/GPUI_MIGRATION.md#follow-a-song-on-the-playing-page'
  ],
  [
    8,
    comp + 'player-bar/HiFiSidebar.vue',
    '查看实际信号链；在重复入队或同一映像不同子轨间使用书签',
    [['信号链', p + 'hifi-signal-final-polish/signal-readouts.json'], ['来源与书签', 'docs/GPUI_BOOKMARK_IDENTITY.md']]
  ],
  [
    9,
    comp + 'player-bar/LibraryQueueDrawer.vue',
    '查看、保存和操作正在使用的队列',
    [['队列操作', 'docs/GPUI_QUEUE_ENTRIES_20261126.md'], ['保持与恢复', p + 'batch-queue-shelf/pair-shelf-pinned.png']]
  ],
  [10, dsp, '开关、提交 DSP 图并确认引擎应答', p + 'settings-dsp-shipping-verified/review.html'],
  [11, eq, '切换预设并核对频段、左右声道和前级', eqProof],
  [12, comp + 'AppearancePage.vue', '外观工作台预览、应用并恢复', appearance],
  [13, comp + 'ThemeStudioPage.vue', '主题列表、预览及应用到正在运行的播放器', [['主题编辑',appearance],['工作室操作','docs/GPUI_APPEARANCE_STUDIO.md']]],
  [
    14,
    comp + 'theme-workshop/CustomThemeAdvancedPanel.vue',
    '选取与拖动图层、缩放、撤销，保存后重新打开',
    'docs/GPUI_APPEARANCE_STUDIO.md'
  ],
  [15, comp + 'SettingsPage.vue', '从分类或搜索到达实际控件，重启后保留', nativeSearch],
  [
    16,
    comp + 'PluginPage.vue',
    '实际安装的扩展：首次同意、失败和恢复',
    'docs/GPUI_OFFICIAL_PLUGINS.md'
  ],
  [
    17,
    comp + 'StreamingHome.vue',
    '首页到歌单再到队列',
    p + 'provider-release-discovery/discovery-playlist-play.json'
  ],
  [
    18,
    comp + 'NetworkSourcesPage.vue',
    '网络源配置、不可用响应与确认后的操作',
    'docs/GPUI_MIGRATION.md#album-operations-dsp-and-network'
  ],
  [
    19,
    comp + 'RadioPodcastPage.vue',
    '订阅、单集及返回列表',
    'dist/gpui-four-domain-review-20261125/index.html#podcasts'
  ],
  [
    20,
    comp + 'zones/ZonesPage.vue',
    '从声区墙到创建声区及编组对话框',
    '.cache/m5b-parity/final-3/review.html'
  ],
  [
    21,
    comp + 'ListeningAnalyticsPage.vue',
    '切换统计区间，比较真实收听时长和排行',
    'docs/GPUI_LISTENING_JOURNAL.md'
  ],
  ...[
    ['aurora-reference', '极光'],
    ['obsidian-glass', '黑曜玻璃'],
    ['paper-light', '浅纸'],
    ['neon-gradient', '霓虹渐变'],
    ['studio-split', '工作室'],
    ['zen-minimal', '禅意']
  ].map(([id, name], i) => [
    22 + i,
    'assets/theme-layouts/' + id + '.css',
    name + '布局：在同一首页应用预设并核对导航和播放条',
    'docs/GPUI_BUILTIN_THEMES.md'
  ]),
  [
    28,
    comp + 'CommandPalette.vue',
    '搜索命令、移动选中并按回车',
    p + 'palette-release-20261120-115/palette-report.json'
  ],
  [29, comp + 'ImportDialog.vue', '选择来源后真正入库；取消不写入', 'docs/GPUI_LOCAL_IMPORT.md'],
  [
    30,
    'mini-player/MiniPlayerApp.vue',
    '独立迷你窗口、四种形态、按钮反馈',
    p + 'mini-toolbar-shipped/mini-tools-paired.json'
  ],
  [
    31,
    'desktop-lyrics/DesktopLyricsApp.vue',
    '独立歌词窗设置、拖动与记忆位置',
    p + 'desktop-lyrics-hidden-verified/review.html'
  ],
  [
    32,
    'dynamic-island/DynamicIslandApp.vue',
    '从 HiFi 切换灵动岛附窗，重开保持外观',
    '.cache/official-plugins-20261125/review.html'
  ],
  [
    33,
    comp + 'navigation/PlaylistLibraryPage.vue',
    '筛选四种歌单、置顶、删除与取消；进入成员页处理缺失文件',
    'docs/GPUI_PLAYLIST_LIBRARY.md'
  ],
  [34, song, '按文件夹进入曲目，比较目录层级和播放列表', 'docs/GPUI_LIBRARY_FOLDERS.md'],
  [
    35,
    comp + 'music-genres/GenreWorkspacePanel.vue',
    '流派树与未映射原词；成员浏览是另一条流程',
    p + 'genre-workspace-v17/review.html'
  ],
  [
    36,
    comp + 'navigation/RecentPlaybackPage.vue',
    '从实际收听历史定位及重播原录音',
    'dist/gpui-four-domain-review-20261125/index.html#history'
  ],
  [
    37,
    comp + 'StreamingSearch.vue',
    '不同来源的搜索、结果、选流和上游失败',
    'docs/GPUI_OFFICIAL_PLUGINS.md'
  ],
  [
    38,
    comp + 'StreamingDiscovery.vue',
    '发现页筛选、进入歌单并播放',
    p + 'provider-release-discovery/discovery-filters.json'
  ],
  [
    39,
    comp + 'StreamingLibrary.vue',
    '登录音源的已存歌单、指定队列项播放',
    'docs/GPUI_MIGRATION.md#play-a-provider-playlist-from-the-library'
  ],
  [
    40,
    comp + 'NcmCloudPanel.vue',
    '个人云盘、上传状态和可用曲目',
    'docs/GPUI_MIGRATION.md#from-online-recommendations-to-a-saved-playlist'
  ],
  [41, comp + 'PlayerBar.vue', '音量弹层、静音与引擎音量', p + 'volume-dial/review.html'],
  [
    42,
    comp + 'AppNoticeHost.vue',
    '任务中心、失败/取消、历史记录和重试',
    p + 'archive-review-final/archive-result.json'
  ],
  [
    43,
    comp + 'LoginPage.vue',
    '音源登录、明确首次授权并退出',
    'docs/GPUI_MIGRATION.md#from-online-recommendations-to-a-saved-playlist'
  ],
  [44, dsp, 'DSP 概览与实际机架，应用或回滚图', p + 'settings-dsp-shipping-verified/review.html'],
  [45, eq, '参数均衡器、前级和耳机校正', eqProof],
  [46, dsp, '输出设置与能力报告；物理设备协商另测', settings],
  [47, dsp, '机架预设、加载插件和实际保存', p + 'settings-dsp-shipping-verified/review.html'],
  [
    48,
    comp + 'settings-page/GeneralSettingsSection.vue',
    '通用设置的持久化和键盘操作',
    'docs/GPUI_GENERAL_KEYS.md'
  ],
  [
    49,
    comp + 'settings-page/AppearanceSettingsSection.vue',
    '外观设置中的实际主题和背景入口',
    appearance
  ],
  [
    50,
    comp + 'settings-page/PlaybackSettingsSection.vue',
    '回退、设备、路由和搜索后的操作',
    settings
  ],
  [
    51,
    comp + 'settings-page/LyricsStyleSettings.vue',
    '歌词设置的即时预览、保存与撤销',
    p + 'lyrics-settings-final/review.html'
  ]
]
const tour = fs.readFileSync(path.join(root, 'crates/twilight-app/src/screenshot_tour.rs'), 'utf8')
const ids = new Map(
  [...tour.matchAll(/filename: "(\d+)_([^"]+)\.png"/g)].map((m) => [
    Number(m[1]),
    m[1] + '_' + m[2] + '.png'
  ])
)
assert.equal(ids.size, 52)
assert.equal(new Set(records.map((r) => r[0])).size, 52)
const table = records
  .map(([id, f, behavior, proof]) => {
    assert(ids.has(id))
    assert(fs.existsSync(path.join(source, 'src/renderer/src', f)), f)
    const links = Array.isArray(proof) ? proof : proof ? [['查看', proof]] : []
    for (const [,file] of links) assert(fs.existsSync(path.join(evidence,file.split('#')[0])), file)
    return (
      '| ' +
      ids.get(id).replace('.png', '') +
      ' | `' +
      f +
      '` | ' +
      behavior +
      ' | ' +
      (links.map(([label,file]) => `[${label}](../${file})`).join(' · ') || '—') +
      ' |'
    )
  })
  .join('\n')
fs.writeFileSync(
  path.join(evidence, 'docs/GPUI_VISUAL_ROUTES.md'),
  '# 52 个原生巡检场景分别对照原版哪里\n\n场景名来自原生的 `screenshot_tour.rs`；原版路径相对于参考仓库的 `src/renderer/src/`。最右列给出同一操作或领域现有的专项证据，不代表那张巡检截图通过了逐像素对比。横线表示本表未附对应运行记录。功能验收应沿第三列操作，并比较产生的队列、文件、数据库或引擎状态。\n\n| 巡检场景 | 原版入口 | 核对动作 | 专项证据 |\n|---|---|---|---|\n' +
    table +
    '\n'
)
