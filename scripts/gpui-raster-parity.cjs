'use strict'

const { spawn, execFileSync } = require('node:child_process')
const {
  existsSync,
  mkdirSync,
  readFileSync,
  writeFileSync,
  openSync,
  closeSync
} = require('node:fs')
const { resolve, join, delimiter } = require('node:path')
const { once } = require('node:events')
const { PNG } = require('pngjs')
const { CdpClient, findPageTarget, evaluate } = require('./theme-visual-regression.cjs')
const { compareFiles, comparePixels } = require('./gpui-pixel-diff.cjs')

const sleep = (ms) => new Promise((resolveSleep) => setTimeout(resolveSleep, ms))

async function waitForFile(file, child, timeout = 20000) {
  const start = Date.now()
  while (Date.now() - start < timeout) {
    if (existsSync(file)) return readFileSync(file, 'utf8')
    if (child.exitCode !== null)
      throw new Error(`Fixture exited (${child.exitCode}) before ${file}`)
    await sleep(100)
  }
  throw new Error(`Fixture timed out before ${file}`)
}

async function run(output = resolve('.cache/parity', `primitives-${Date.now()}`)) {
  const root = resolve(__dirname, '..')
  output = resolve(output)
  if (existsSync(output))
    throw new Error(`Use a new output directory to preserve evidence: ${output}`)
  const native = resolve(root, 'target/debug/examples/raster_probe.exe')
  const capture = resolve(root, 'target/debug/examples/capture_client.exe')
  for (const file of [native, capture])
    if (!existsSync(file)) throw new Error(`Build the example first: ${file}`)
  mkdirSync(output, { recursive: true })
  const children = []
  let cdp
  const env = {
    ...process.env,
    PATH: [resolve(root, 'target/debug'), process.env.PATH].join(delimiter)
  }
  delete env.ELECTRON_RUN_AS_NODE
  const launch = (executable, args, name, overrides) => {
    const log = openSync(join(output, `${name}.log`), 'w')
    const child = spawn(executable, args, {
      cwd: root,
      env: { ...env, ...overrides },
      windowsHide: true,
      stdio: ['ignore', log, log]
    })
    closeSync(log)
    children.push(child)
    return child
  }
  try {
    const nativeReport = join(output, 'gpui-window.json')
    const nativeChild = launch(native, [], 'gpui', { TWILIGHT_RASTER_REPORT: nativeReport })
    const gpui = JSON.parse(await waitForFile(nativeReport, nativeChild))
    const electronReport = join(output, 'electron-window.json')
    const profile = join(output, 'electron-profile')
    const electronChild = launch(
      require('electron'),
      [
        resolve(root, 'scripts/gpui-raster-reference.cjs'),
        '--remote-debugging-port=0',
        '--remote-debugging-address=127.0.0.1'
      ],
      'electron',
      {
        TWILIGHT_RASTER_REPORT: electronReport,
        TWILIGHT_RASTER_PROFILE: profile
      }
    )
    const electron = JSON.parse(await waitForFile(electronReport, electronChild))
    const port = Number(
      (await waitForFile(join(profile, 'DevToolsActivePort'), electronChild)).split('\n')[0]
    )
    const page = await findPageTarget(port)
    cdp = new CdpClient(page.webSocketDebuggerUrl)
    await cdp.connect()
    const browser = await cdp.send('Browser.getVersion')
    const dom = await evaluate(
      cdp,
      `({title: document.title, fontStatus: document.fonts.status,
      width: innerWidth, height: innerHeight, scale: devicePixelRatio})`
    )
    if (dom.title !== 'Electron Raster Probe' || dom.fontStatus !== 'loaded')
      throw new Error('Unexpected or unready CDP target')
    if (gpui.scale !== electron.scale || gpui.scale !== dom.scale)
      throw new Error('DPI scales differ')
    const width = Math.round(640 * gpui.scale)
    const height = Math.round(480 * gpui.scale)
    const captureOne = (target, name, prepare) => {
      const png = join(output, `${name}.png`)
      const args = [target.hwnd, String(target.pid), String(width), String(height), png]
      if (prepare) args.push('--prepare')
      const metadata = JSON.parse(
        execFileSync(capture, args, { env, encoding: 'utf8', windowsHide: true, timeout: 15000 })
      )
      return { png, ...metadata }
    }
    const nativeFrame = captureOne(gpui, 'gpui-original', true)
    const referenceFrame = captureOne(electron, 'electron-original', true)
    const finalViewport = await evaluate(
      cdp,
      '({width:innerWidth,height:innerHeight,scale:devicePixelRatio})'
    )
    if (finalViewport.width !== 640 || finalViewport.height !== 480)
      throw new Error('Final CSS viewport differs from fixture')
    await sleep(250)
    const nativeRepeat = captureOne(gpui, 'gpui-repeat', false)
    const referenceRepeat = captureOne(electron, 'electron-repeat', false)
    const stable = (a, b) =>
      comparePixels(PNG.sync.read(readFileSync(a.png)), PNG.sync.read(readFileSync(b.png))).passed
    const environment = {
      criterion: 'exact-rgba',
      fixture: 'native-primitives-v1',
      browser,
      dom,
      finalViewport,
      gpui,
      electron,
      nativeFrame,
      referenceFrame,
      nativeStable: stable(nativeFrame, nativeRepeat),
      referenceStable: stable(referenceFrame, referenceRepeat),
      os: process.platform,
      note: 'Opaque static fixture; PrintWindow excludes the desktop cursor; no masking, resizing or blur.'
    }
    writeFileSync(join(output, 'environment.json'), JSON.stringify(environment, null, 2))
    if (!environment.nativeStable || !environment.referenceStable)
      throw new Error('Repeated captures differ; not a fixed frame')
    if (nativeFrame.dpi !== referenceFrame.dpi) throw new Error('Window DPI differs')
    const result = compareFiles(referenceFrame.png, nativeFrame.png, join(output, 'comparison'))
    console.log(JSON.stringify({ output, ...result }, null, 2))
    return result.passed ? 0 : 1
  } catch (error) {
    writeFileSync(
      join(output, 'invalid.json'),
      JSON.stringify({ status: 'invalid', error: error.message }, null, 2)
    )
    throw error
  } finally {
    cdp?.close()
    for (const child of children.reverse()) {
      if (child.exitCode === null) {
        child.kill()
        await Promise.race([once(child, 'exit'), sleep(2000)])
      }
    }
  }
}

if (require.main === module)
  run(process.argv[2])
    .then((code) => {
      process.exitCode = code
    })
    .catch((error) => {
      console.error(error.stack || error.message)
      process.exitCode = 2
    })

module.exports = { run }
