'use strict'
const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')
const { execFileSync } = require('node:child_process')
const { buildReference } = require('./gpui-lyrics-settings-reference.cjs')
const { compareFiles } = require('./gpui-pixel-diff.cjs')
const root = path.resolve(__dirname, '..')
const names = ['unavailable', 'ready', 'confirming', 'cancelled', 'failed', 'recovered']

// The original component calls the original Core recovery service. Only the platform
// boundary is injected: no OS prompt, service change, device open or sound.
function recoveryModule(reference) {
  const service = JSON.stringify(path.join(reference, 'src/core/audio/recoveryService.ts'))
  return `
    import { shallowRef } from 'vue'
    import { CoreAudioRecoveryService } from ${service}
    const state=shallowRef({phase:'ready',epoch:'fixture'});let available=false, settle
    let failure=false
    const recovery=new CoreAudioRecoveryService({
      engine:{canRestartAudioEngine:()=>available,restartAudioEngine:async maintenance=>maintenance?.()},
      playback:{recoverAudio:async action=>action()},configuration:{serialize:async fn=>fn(),changed(){}},
      windows:true,confirmWindowsRestart:()=>new Promise(r=>{settle=r}),
      restartWindowsServices:async()=>{if(failure)throw new Error('Windows 音频服务未能完成重启。请检查管理员权限及系统声音输出；仍异常时重启电脑。')},
      changed(){state.value={...state.value,audioRecovery:recovery.state()}}
    })
    window.recoveryFixture={attach(){available=true;state.value={...state.value,audioRecovery:recovery.state()}},
      answer(approved,fail){failure=fail;settle(approved)},snapshot:()=>recovery.state()}
    export function useCoreConnection(){return {state,status:{value:null},attach:async()=>{},
      command:async (name,p)=>name==='audio.recovery.start'?recovery.start(p.kind):null,
      query:async name=>name==='audio.recovery'?recovery.state():null}}
  `
}

async function referenceScenes(reference, out) {
  assert(!fs.existsSync(out), 'Use a new reference output directory')
  const req = await buildReference(reference, out, {
    playback: true,
    recoveryCore: recoveryModule(reference)
  })
  const runner = path.join(out, 'capture.cjs')
  fs.writeFileSync(
    runner,
    `
const {app,BrowserWindow}=require('electron'),fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict')
app.setPath('userData',path.join(__dirname,'profile'));app.disableHardwareAcceleration()
app.commandLine.appendSwitch('force-device-scale-factor','1');app.commandLine.appendSwitch('disable-background-timer-throttling')
app.whenReady().then(async()=>{
 const win=new BrowserWindow({show:false,focusable:false,skipTaskbar:true,frame:false,width:1264,height:727,useContentSize:true,webPreferences:{offscreen:true,contextIsolation:false,backgroundThrottling:false}})
 win.webContents.setAudioMuted(true)
 const js=s=>win.webContents.executeJavaScript(s), wait=()=>new Promise(r=>setTimeout(r,275)), states={}
 await win.loadFile(path.join(__dirname,'index.html'));await js('document.fonts.ready');await js("prepareSettingsEvidence('dark','playback','solid')");await js('document.documentElement.removeAttribute("style");document.body.style.background="#121212"');await wait()
 const snap=async name=>{
   await js('document.querySelector("#audio-troubleshooting").scrollIntoView({block:"start"})');await wait()
   assert(!win.isVisible()&&!win.isFocused())
   states[name]=await js('({...recoveryFixture.snapshot(), buttons:[...document.querySelectorAll("#audio-troubleshooting button")].map(b=>({label:b.textContent.trim(),disabled:b.disabled,ink:getComputedStyle(b).color,bg:getComputedStyle(b).backgroundColor,border:getComputedStyle(b).borderColor,weight:getComputedStyle(b).fontWeight,size:getComputedStyle(b).fontSize,rect:b.getBoundingClientRect().toJSON()})),sectionY:document.querySelector("#audio-troubleshooting").getBoundingClientRect().y})')
   fs.writeFileSync(path.join(__dirname,'electron-'+name+'.png'),(await win.webContents.capturePage()).toPNG())
 }
 await snap('unavailable');assert.deepEqual(states.unavailable.buttons.map(b=>b.disabled),[true,true,false])
 await js('recoveryFixture.attach()');await snap('ready');await js('document.querySelector("#setting-windows-audio-restart button").click()');await snap('confirming')
 await js('recoveryFixture.answer(false,false)');await snap('cancelled')
 await js('document.querySelector("#setting-windows-audio-restart button").click()');await wait();await js('recoveryFixture.answer(true,true)');await snap('failed')
 await js('document.querySelector("#setting-audio-restart button").click()');await snap('recovered')
 assert.deepEqual(Object.values(states).map(s=>s.phase),['idle','idle','confirming','cancelled','failed','succeeded'])
 fs.writeFileSync(path.join(__dirname,'states.json'),JSON.stringify(states,null,2));win.destroy();app.quit()
}).catch(e=>{console.error(e);app.exit(1)})`
  )
  const env = { ...process.env }
  delete env.ELECTRON_RUN_AS_NODE
  execFileSync(req('electron'), ['--no-sandbox', runner], {
    cwd: out,
    env,
    windowsHide: true,
    stdio: 'inherit',
    timeout: 60000
  })
}
function nativeScenes(out) {
  assert(!fs.existsSync(out), 'Use a new native output directory')
  execFileSync(
    path.join(root, 'target/debug/examples/playback_settings_states.exe'),
    [out, '--recovery'],
    {
      cwd: root,
      windowsHide: true,
      timeout: 90000,
      stdio: 'inherit',
      env: {
        ...process.env,
        PATH: path.join(root, 'target/debug') + path.delimiter + process.env.PATH
      }
    }
  )
}
function compare(out) {
  const read = (p) => JSON.parse(fs.readFileSync(path.join(out, p), 'utf8'))
  const original = read('reference/states.json')
  assert(read('native/result.json').passed)
  const scenes = names.map((name) => {
    const source = original[name],
      candidate = read('native/native-' + name + '.json')
    const m = candidate.model.recovery
    assert(candidate.hidden)
    assert.equal(m.available, source.engineAvailable)
    assert.equal(m.phase, source.phase)
    assert.equal(m.windows, source.windowsServicesAvailable)
    assert.equal(m.kind || null, source.kind)
    return {
      name,
      phase: m.phase,
      pixels: compareFiles(
        path.join(out, 'reference/electron-' + name + '.png'),
        path.join(out, 'native/gpui-' + name + '.png'),
        path.join(out, 'differences', name)
      )
    }
  })
  fs.writeFileSync(
    path.join(out, 'report.json'),
    JSON.stringify(
      {
        hidden: true,
        actualWindowsServicesRestarted: false,
        physicalDeviceUsed: false,
        visualParityPassed: scenes.every((s) => s.pixels.passed),
        scenes
      },
      null,
      2
    )
  )
  fs.writeFileSync(
    path.join(out, 'review.html'),
    `<!doctype html><html lang="zh-CN"><meta charset="utf-8"><title>音频恢复对照</title><style>body{background:#161616;color:#eee;font:16px system-ui;margin:24px}.pair{display:grid;grid-template-columns:1fr 1fr;gap:12px}img{width:100%}</style><h1>设置 → 播放与音效 → 音频故障排除</h1><p>左：原版 Electron 设置组件和 Core 恢复服务，平台操作使用测试适配器。右：Windows GPUI 设置窗口与独立音频进程，输出为内存 Bridge。确认结果及系统服务失败由测试注入，两侧均未实际重启系统服务。</p>${scenes.map((s) => `<h2>${s.name}</h2><div class="pair"><img src="reference/electron-${s.name}.png"><img src="native/gpui-${s.name}.png"></div>`).join('')}</html>`
  )
}
async function main() {
  const [reference, output, stage = 'all'] = process.argv.slice(2)
  const out = path.resolve(output)
  if (stage === 'all' || stage === 'reference')
    await referenceScenes(path.resolve(reference), path.join(out, 'reference'))
  if (stage === 'all' || stage === 'native') nativeScenes(path.join(out, 'native'))
  if (stage !== 'reference') compare(out)
}
main().catch((e) => {
  console.error(e)
  process.exitCode = 1
})
