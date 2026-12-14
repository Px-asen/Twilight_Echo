'use strict'
const { spawn, execFileSync } = require('node:child_process')
const fs = require('node:fs'),
  path = require('node:path'),
  assert = require('node:assert/strict')
const root = path.resolve(__dirname, '..'),
  output = path.resolve(process.argv[2] || path.join(root, '.cache/general-settings', String(Date.now())))
assert(!fs.existsSync(output))
fs.mkdirSync(path.join(output, 'profile/data'), { recursive: true })
const profile = path.join(output, 'profile'),
  music = path.join(output, 'music')
fs.mkdirSync(music)
function wav(file, seconds) {
  const data = Buffer.alloc(44 + seconds * 44100 * 4)
  data.write('RIFF')
  data.writeUInt32LE(data.length - 8, 4)
  data.write('WAVEfmt ', 8)
  data.writeUInt32LE(16, 16)
  data.writeUInt16LE(1, 20)
  data.writeUInt16LE(2, 22)
  data.writeUInt32LE(44100, 24)
  data.writeUInt32LE(176400, 28)
  data.writeUInt16LE(4, 32)
  data.writeUInt16LE(16, 34)
  data.write('data', 36)
  data.writeUInt32LE(data.length - 44, 40)
  fs.writeFileSync(file, data)
}
for (let i = 0; i < 3; i++) wav(path.join(music, `background-${i}.wav`), 40)
const settings = path.join(profile, 'data/settings.json')
fs.writeFileSync(
  settings,
  JSON.stringify({
    language: 'zh-CN',
    theme: 'dark',
    homePageMode: 'local',
    startupHomePage: 'local',
    musicIdentification: { newImports: false, history: false, setup: 'declined' },
    libraryFolders: [music],
    watchLibrary: false,
    windowTransparency: false,
    smtcEnabled: process.env.TWILIGHT_GPUI_SMOKE_SMTC === '1',
    closeWindowBehavior: 'quit',
    launchAtLogin: false,
    onboardingCompleted: true,
    playbackResumeMode: 'trackAndPosition'
  })
)
const helper = path.join(root, 'target/debug/examples/capture_client.exe'),
  exe =
    process.env.TWILIGHT_GPUI_EXECUTABLE || path.join(root, 'target/debug/twilight-echo-gpui.exe')
const env = {
  ...process.env,
  TWILIGHT_GPUI_PROFILE: profile,
  TWILIGHT_GPUI_AUDIT_STATE: path.join(profile, 'audit.json')
}
const call = (args) =>
  execFileSync(helper, args.map(String), { encoding: 'utf8', windowsHide: true, timeout: 15000 })
const lastRead = new Map()
const read = (file) => {
  try {
    const parsed = JSON.parse(fs.readFileSync(path.join(profile, file), 'utf8'))
    lastRead.set(file, parsed)
    return parsed
  } catch {
    return lastRead.get(file) ?? null
  }
}
const ui = () => read('audit.json'),
  session = () => read('audit.session.json'),
  sleep = (ms) => new Promise((r) => setTimeout(r, ms))
let child, win
async function until(fn, label, ms = 30000) {
  const end = Date.now() + ms
  while (Date.now() < end) {
    const v = fn()
    if (v) return v
    if (child?.exitCode !== null && child?.exitCode !== undefined)
      throw Error('Application exited: ' + child.exitCode)
    await sleep(70)
  }
  throw Error('Timed out ' + label + ' ' + JSON.stringify({ session: session(), ui: ui() }))
}
const windows = () => JSON.parse(call(['--list', child.pid]))
const scaleOf = (w) => (w?.dpi > 0 ? w.dpi / 96 : 1.5)
const scale = () => scaleOf(win)
async function attach(name, prepare = false) {
  win = await until(
    () => windows().find((w) => w.visible && w.width > 500 && w.title === 'Twilight Echo'),
    name
  )
  if (prepare) call([win.hwnd, win.pid, Math.round(1200 * scale()), Math.round(800 * scale()), path.join(output, name + '.png'), '--prepare'])
  await until(() => ui()?.pid === child.pid, 'audit')
}
async function launch(name, prepare = false) {
  const log = fs.openSync(path.join(output, name + '.log'), 'w')
  child = spawn(exe, [], { cwd: root, env, windowsHide: false, stdio: ['ignore', log, log] })
  fs.closeSync(log)
  await attach(name, prepare)
  await until(() => session()?.pid === child.pid && session()?.ready, 'runtime ready')
}
function capture(name) {
  call([win.hwnd, win.pid, Math.round(1200 * scale()), Math.round(800 * scale()), path.join(output, name + '.png')])
}
function point(id) {
  const a = ui()?.elements?.[id]?.find((r) => r[2] > 0 && r[3] > 0)
  return a && { x: a[0] + a[2] / 2, y: a[1] + a[3] / 2 }
}
function clickAt(x, y) {
  call(['--click', win.hwnd, win.pid, Math.round(x * scale()), Math.round(y * scale())])
}
async function click(id) {
    if (id.startsWith('nav-child-')) {
      const page = ui()?.navigationPages?.find(page => page.id === id.slice('nav-child-'.length))
      if (page?.group_id && !ui()?.expandedGroups?.includes(page.group_id)) await click('nav-group-' + page.group_id)
    }

  let p = await until(() => point(id), 'element ' + id)
  for (let n = 0; (p.y > 775 || (!id.startsWith('tb-') && p.y < 44)) && n < 12; n++) {
    call(['--scroll', win.hwnd, win.pid, Math.round(p.x * scale()), Math.round(567 * scale()), p.y > 775 ? -240 : 240])
    await sleep(150)
    p = await until(() => point(id), id)
  }
  assert(p.y >= 0 && p.y < 800, id + ' outside window ' + JSON.stringify(p))
  clickAt(p.x, p.y)
  await sleep(180)
}
async function context(id) {
  const p=await until(()=>point(id),'context row '+id)
  call(['--right-click',win.hwnd,child.pid,Math.round(p.x*scale()),Math.round(p.y*scale())])
  await until(()=>ui()?.trackContext,'context menu')
}
async function main() {
  const persisted = () => JSON.parse(fs.readFileSync(settings, 'utf8'))
  const close = async () => { call(['--close',win.hwnd,child.pid]); await until(()=>child.exitCode!==null,'quit'); assert.equal(child.exitCode,0) }
  try {
    await launch('first',true)
    clickAt(595,439);await until(()=>ui()?.settingsSection==='library','library settings')
    await click('settings-scan-toggle');await click('settings-scan-library');await until(()=>ui()?.libraryCount===3&&ui()?.scan?.state==='completed','scan')
    await click('settings-nav-general');await click('settings-activation-double')
    await until(()=>persisted().trackActivationMode==='doubleClick'&&ui()?.trackActivation==='doubleClick','double setting saved')
    await click('settings-language-trigger');await click('settings-language-opt-2');await until(()=>persisted().language==='en-US'&&ui()?.languageUi?.title==='Language','English setting applies')
    capture('language-english')
    const languageBlocker=path.join(profile,'data/settings.json.tmp');fs.mkdirSync(languageBlocker)
    await click('settings-language-trigger');await click('settings-language-opt-1');await until(()=>ui()?.error?.includes('Could not save settings:'),'language failure feedback');assert.equal(persisted().language,'en-US');assert.equal(ui().languageUi.title,'Language');fs.rmdirSync(languageBlocker)
    await click('settings-language-trigger');await click('settings-language-opt-1');await until(()=>persisted().language==='zh-CN'&&ui()?.languageUi?.title==='语言','Chinese retry')
    capture('general-double')
    await click('tb-settings');await click('tb-menu');await click('nav-child-allSongs');await until(()=>ui()?.page==='allSongs','song list')
    await click('sl-row-0');await sleep(700);assert.equal(session().queueId,null,'single click must only select in double mode');assert.deepEqual(ui().selection,[[0,1]])
    const p=point('sl-row-0');clickAt(p.x,p.y);clickAt(p.x,p.y);await until(()=>session()?.transport==='Playing','double click plays');const firstQueue=session().queueId
    capture('double-play')
    const selection=ui().selection, position=session().native.position
    await context('sl-row-1');assert.deepEqual(ui().selection,selection,'right click preserves prior selection');assert.equal(ui().trackContext.count,1);assert.equal(ui().trackContext.usesSelection,false);capture('context-track')
    call(['--key',win.hwnd,child.pid,'down']);call(['--key',win.hwnd,child.pid,'down']);call(['--key',win.hwnd,child.pid,'enter']);await until(()=>!ui()?.trackContext,'keyboard next closes menu');assert.equal(session().queueId,firstQueue);assert(session().native.position>=position-0.1,'play-next must retain current stream')
    await context('sl-row-1');call(['--key',win.hwnd,child.pid,'up']);call(['--key',win.hwnd,child.pid,'right']);await sleep(180);capture('context-playlists');call(['--key',win.hwnd,child.pid,'down']);call(['--key',win.hwnd,child.pid,'enter']);await until(()=>ui()?.dialog==='创建歌单','submenu create dialog')
    await click('dlg-text-input');call(['--text',win.hwnd,child.pid,'右键测试歌单']);await click('dlg-confirm');await until(()=>!ui()?.dialog&&ui()?.playlists?.some(p=>p.title==='右键测试歌单'&&p.track_count===1),'playlist durable create');capture('context-playlist-created')
    // Ordinary text input now receives native WM_CHAR, including CJK and cursor edits.
    await click('sl-search');call(['--text',win.hwnd,child.pid,'background-1']);await until(()=>ui()?.libraryCount===1&&ui()?.searchQuery==='background-1','query uses native text input')
    capture('search-filtered');const before=session().position
    call(['--key',win.hwnd,child.pid,'space']);await until(()=>ui()?.searchQuery==='background-1 ','native space input');assert.equal(session().transport,'Playing','space in input must not pause')
    call(['--key',win.hwnd,child.pid,'backspace']);call(['--key',win.hwnd,child.pid,'home']);call(['--text',win.hwnd,child.pid,'中']);await until(()=>ui()?.searchQuery==='中background-1','Unicode inserted at caret')
    call(['--key',win.hwnd,child.pid,'delete']);call(['--key',win.hwnd,child.pid,'escape']);await until(()=>ui()?.searchQuery===''&&ui()?.libraryCount===3,'Escape clears search')
    assert(session().position>=before)
    await click('tb-settings');await click('settings-nav-general');await click('settings-activation-single');await until(()=>persisted().trackActivationMode==='singleClick','single setting saved')
    await click('settings-home-streaming');await until(()=>ui()?.homePageMode==='streaming'&&persisted().homePageMode==='streaming','streaming home saved')
    await click('tb-settings');await click('nav-item-local-home');capture('streaming-home')
    await click('tb-settings');await click('settings-nav-general');await click('settings-home-local');await until(()=>ui()?.homePageMode==='local','local mode active')
    await click('settings-workspace-search');call(['--text',win.hwnd,child.pid,'播放']);await until(()=>ui()?.settingsSearch==='播放','broad settings query')
    for(let i=1;i<=14;i++) { call(['--key',win.hwnd,child.pid,'down']);await until(()=>ui()?.settingsSearchSelected===i,'arrow selection '+i) }
    await until(()=>{const p=point('settings-search-result-14');return p&&p.y>60&&p.y<750},'selected result scrolled into popup');capture('settings-search-keyboard')
    call(['--key',win.hwnd,child.pid,'up']);await until(()=>ui()?.settingsSearchSelected===13,'up arrow changes selection')
    call(['--key',win.hwnd,child.pid,'escape']);await until(()=>ui()?.settingsSearch==='','clear broad query')
    await click('settings-workspace-search');call(['--text',win.hwnd,child.pid,'流派']);await until(()=>ui()?.settingsSearch==='流派','native Chinese settings search');capture('settings-search')
    call(['--key',win.hwnd,child.pid,'enter']);await until(()=>ui()?.settingsSearch===''&&ui()?.settingsSection==='library'&&ui()?.diagnosticsOpen,'Enter navigates to disclosed genre setting');await until(()=>{const p=point('settings-genre-separators');return p&&p.y>50&&p.y<760},'search target scrolled into view');capture('settings-search-target')
    call(['--key',win.hwnd,child.pid,'end']);call(['--text',win.hwnd,child.pid,'|']);call(['--key',win.hwnd,child.pid,'enter']);await until(()=>ui()?.genreSeparators===',，;；、/|','search transferred focus to native genre editor')
    await click('tb-settings');await click('nav-child-allSongs');await click('sl-row-1');await until(()=>session()?.queueId!==firstQueue&&session()?.native?.source?.includes('background-1.wav'),'single-click playback applies')
    const after=session();capture('single-play')
    // Rejected durable write must retain the previously accepted mode in both UI and store.
    await click('tb-settings');await click('settings-nav-general')
    const blocker=path.join(profile,'data/settings.json.tmp');fs.mkdirSync(blocker);await click('settings-activation-double');await until(()=>ui()?.error?.includes('保存设置失败'),'write failure feedback');assert.equal(ui().trackActivation,'singleClick');assert.equal(persisted().trackActivationMode,'singleClick');fs.rmdirSync(blocker)
    await click('settings-activation-double');await until(()=>persisted().trackActivationMode==='doubleClick','write retry');await close()
    await launch('restart');await until(()=>ui()?.trackActivation==='doubleClick'&&ui()?.homePageMode==='local','settings restart');assert.equal(session().transport,'Paused');assert.equal(ui().language,'zh-CN');await until(()=>ui()?.playlists?.some(p=>p.title==='右键测试歌单'&&p.track_count===1),'created playlist survives restart');capture('restart')
    await close();fs.writeFileSync(path.join(output,'result.json'),JSON.stringify({passed:true,exe,after,settings:persisted()},null,2));console.log(JSON.stringify({passed:true,output}))
  } catch(error) {
    fs.writeFileSync(path.join(output,'failure.json'),JSON.stringify({error:String(error),session:session(),ui:ui()},null,2))
    if(child&&child.exitCode===null)child.kill();throw error
  }
}
main().catch(error=>{console.error(error);process.exitCode=1})
