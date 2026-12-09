import { execFile, spawn, spawnSync } from 'node:child_process'
import { createWriteStream, existsSync, mkdirSync, readFileSync, unlinkSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { promisify } from 'node:util'
import { writeJsonNoBom } from './fixtures.mjs'
import {
  captureHwndToPng,
  captureOwnedSurfaceToPng,
  captureWindowCopyFromScreen,
  focusWindowForeground,
  isForegroundMode,
  killProcessTree,
  listWindows,
  pickMainWindow,
  resolveGpuiBinaries,
  runCaptureClient,
  sendForegroundHotkey
} from './gpui-driver.mjs'
import { inspectPng } from './visual-parity.mjs'

export const ELECTRON_REF_ROOT = resolve(
  process.env.TWILIGHT_ELECTRON_REF_ROOT || 'd:\\Project\\Twilight_Echo'
)
export const ELECTRON_EXECUTABLE = join(
  ELECTRON_REF_ROOT,
  'node_modules',
  'electron',
  'dist',
  'electron.exe'
)

const execFileAsync = promisify(execFile)
const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
let cachedElevatedWindowsSession = null

function createAbortError(signal) {
  const reason = signal?.reason
  if (reason instanceof Error) return reason
  const err = new Error(reason ? String(reason) : 'Operation aborted')
  err.name = 'AbortError'
  return err
}

function abortableSleep(ms, signal) {
  if (!signal) return sleep(ms)
  if (signal.aborted) return Promise.reject(createAbortError(signal))
  return new Promise((resolveSleep, rejectSleep) => {
    const onAbort = () => {
      clearTimeout(timer)
      rejectSleep(createAbortError(signal))
    }
    const timer = setTimeout(() => {
      signal.removeEventListener('abort', onAbort)
      resolveSleep()
    }, ms)
    signal.addEventListener('abort', onAbort, { once: true })
  })
}

export function isElevatedWindowsSession() {
  if (process.platform !== 'win32') return false
  if (cachedElevatedWindowsSession !== null) return cachedElevatedWindowsSession
  try {
    cachedElevatedWindowsSession =
      spawnSync('net', ['session'], { stdio: 'ignore', windowsHide: true }).status === 0
  } catch {
    cachedElevatedWindowsSession = false
  }
  return cachedElevatedWindowsSession
}

export async function killElectronByUserDataDir(userDataDir, rootPid = null, opts = {}) {
  if (process.platform !== 'win32') return []
  const trimmedDir = typeof userDataDir === 'string' ? userDataDir.trim() : ''
  let normalizedDir =
    trimmedDir && !/^[a-z]:[\\/]*$/i.test(trimmedDir)
      ? resolve(trimmedDir).replace(/[\\/]+$/, '')
      : ''
  if (/^[a-z]:$/i.test(normalizedDir)) {
    normalizedDir = ''
  }
  const parsedPid = Number(rootPid)
  const validPid = Number.isFinite(parsedPid) && parsedPid > 0 ? Math.trunc(parsedPid) : 0
  if (!normalizedDir && validPid <= 0) return []

  const psScript = [
    "$ErrorActionPreference = 'SilentlyContinue'",
    "$targetDir = ($env:TWILIGHT_SWEEP_USER_DATA_DIR -replace '/', '\\').Trim().TrimEnd('\\').ToLowerInvariant()",
    "if ($targetDir -match '^[a-z]:$') { $targetDir = '' }",
    '$rootPid = 0',
    '[void][int]::TryParse($env:TWILIGHT_SWEEP_ROOT_PID, [ref]$rootPid)',
    "$forceSecond = $env:TWILIGHT_SWEEP_SECOND_PASS -eq '1'",
    '$knownPids = [System.Collections.Generic.HashSet[int]]::new()',
    'if ($rootPid -gt 0) { [void]$knownPids.Add($rootPid) }',
    "$dirPattern = if ($targetDir.Length -gt 0) { $esc = [regex]::Escape($targetDir); '(?:^|\\s)(?:[^\\s\"'']+=)?' + $esc + '(?:$|[\\s\\\\])|(?:^|\\s|=)\"(?:[^\\s\"=]+=)?' + $esc + '(?:$|[\"\\\\])|(?:^|\\s|=)''(?:[^\\s''=]+=)?' + $esc + '(?:$|[''\\\\])' } else { '' }",
    '$killed = [System.Collections.Generic.List[int]]::new()',
    'for ($pass = 0; $pass -lt 4; $pass++) {',
    '  if ($pass -gt 0) { Start-Sleep -Milliseconds 100 }',
    '  $procs = Get-CimInstance Win32_Process -Filter "Name=\'electron.exe\'"',
    '  $matched = @()',
    '  foreach ($p in $procs) {',
    '    $pidVal = [int]$p.ProcessId',
    '    $ppidVal = [int]$p.ParentProcessId',
    "    $cmd = if ($p.CommandLine) { ($p.CommandLine -replace '/', '\\').ToLowerInvariant() } else { '' }",
    '    $byPid = $knownPids.Contains($pidVal) -or $knownPids.Contains($ppidVal)',
    '    $byDir = ($dirPattern.Length -gt 0) -and ($cmd -match $dirPattern)',
    '    if ($byPid -or $byDir) {',
    '      $matched += $pidVal',
    '      [void]$knownPids.Add($pidVal)',
    '    }',
    '  }',
    '  foreach ($id in $matched) {',
    '    Stop-Process -Id $id -Force -ErrorAction SilentlyContinue',
    '    if (-not $killed.Contains($id)) { $killed.Add($id) }',
    '  }',
    '  if ($matched.Count -eq 0 -and (($pass -gt 0) -or (-not $forceSecond))) {',
    '    break',
    '  }',
    '}',
    "Write-Output ($killed -join ',')"
  ].join('; ')

  try {
    const { stdout } = await execFileAsync(
      'powershell.exe',
      ['-NoProfile', '-NonInteractive', '-Command', psScript],
      {
        windowsHide: true,
        timeout: 15000,
        env: {
          ...process.env,
          TWILIGHT_SWEEP_USER_DATA_DIR: normalizedDir,
          TWILIGHT_SWEEP_ROOT_PID: String(validPid),
          TWILIGHT_SWEEP_SECOND_PASS: opts.secondPass ? '1' : '0'
        }
      }
    )
    return String(stdout || '')
      .trim()
      .split(',')
      .map((s) => Number(s.trim()))
      .filter((n) => Number.isFinite(n) && n > 0)
  } catch {
    return []
  }
}

export class CdpClient {
  constructor(webSocketUrl) {
    this.webSocketUrl = webSocketUrl
    this.ws = null
    this.nextId = 1
    this.pending = new Map()
    this.eventListeners = new Map()
    this.closeListeners = new Set()
  }

  _rejectAllPending(err) {
    for (const entry of this.pending.values()) {
      clearTimeout(entry.timer)
      entry.reject(err)
    }
    this.pending.clear()
    for (const fn of [...this.closeListeners]) {
      try {
        fn(err)
      } catch {}
    }
    this.closeListeners.clear()
  }

  on(method, handler) {
    let set = this.eventListeners.get(method)
    if (!set) {
      set = new Set()
      this.eventListeners.set(method, set)
    }
    set.add(handler)
    return () => this.off(method, handler)
  }

  off(method, handler) {
    const set = this.eventListeners.get(method)
    if (!set) return
    set.delete(handler)
    if (set.size === 0) {
      this.eventListeners.delete(method)
    }
  }

  connect(timeoutMs = 15000) {
    return new Promise((resolveConn, rejectConn) => {
      const ws = new WebSocket(this.webSocketUrl)
      this.ws = ws
      let settled = false
      const timer = setTimeout(() => {
        if (!settled) {
          settled = true
          try {
            ws.close()
          } catch {}
          rejectConn(new Error(`Timed out connecting to CDP ${this.webSocketUrl}`))
        }
      }, timeoutMs)

      ws.addEventListener('open', () => {
        if (!settled) {
          settled = true
          clearTimeout(timer)
          resolveConn()
        }
      })

      ws.addEventListener('error', (event) => {
        const err = new Error(
          `CDP WebSocket error (${this.webSocketUrl}): ${event?.message || 'socket error'}`
        )
        if (!settled) {
          settled = true
          clearTimeout(timer)
          rejectConn(err)
        }
        this._rejectAllPending(err)
      })

      ws.addEventListener('close', () => {
        const err = new Error(`CDP WebSocket closed (${this.webSocketUrl})`)
        this._rejectAllPending(err)
      })

      ws.addEventListener('message', (event) => {
        let msg
        try {
          msg = JSON.parse(String(event.data))
        } catch {
          return
        }
        if (msg.id == null) {
          if (msg.method) {
            const listeners = this.eventListeners.get(msg.method)
            if (listeners) {
              for (const fn of [...listeners]) {
                try {
                  fn(msg.params || {})
                } catch {}
              }
            }
          }
          return
        }
        const entry = this.pending.get(msg.id)
        if (!entry) return
        this.pending.delete(msg.id)
        clearTimeout(entry.timer)
        if (msg.error) {
          entry.reject(new Error(`CDP ${entry.method} failed: ${msg.error.message || JSON.stringify(msg.error)}`))
        } else {
          entry.resolve(msg.result)
        }
      })
    })
  }

  send(method, params = {}, timeoutMs = 15000) {
    if (!this.ws || this.ws.readyState !== 1) {
      return Promise.reject(new Error(`CDP socket not open for ${method}`))
    }
    const id = this.nextId++
    return new Promise((res, rej) => {
      const timer = setTimeout(() => {
        this.pending.delete(id)
        rej(new Error(`Timed out waiting for CDP ${method}`))
      }, timeoutMs)
      this.pending.set(id, { method, resolve: res, reject: rej, timer })
      this.ws.send(JSON.stringify({ id, method, params }))
    })
  }

  close() {
    const err = new Error(`CDP client closed (${this.webSocketUrl})`)
    this._rejectAllPending(err)
    this.eventListeners.clear()
    try {
      this.ws?.close()
    } catch {}
  }
}

async function evaluateCdp(client, expression, timeoutMs = 15000, opts = {}) {
  const result = await client.send(
    'Runtime.evaluate',
    {
      expression,
      awaitPromise: opts.awaitPromise !== false,
      returnByValue: true
    },
    timeoutMs
  )
  if (result?.exceptionDetails) {
    const desc =
      result.exceptionDetails.exception?.description ||
      result.exceptionDetails.text ||
      JSON.stringify(result.exceptionDetails)
    throw new Error(`CDP evaluation exception: ${desc}`)
  }
  return result?.result?.value
}

function buildEvalExpression(expressionOrFn, args = []) {
  if (typeof expressionOrFn === 'function') {
    const serializedArgs = args.map((arg) => JSON.stringify(arg)).join(', ')
    return {
      expression: `(${expressionOrFn.toString()})(${serializedArgs})`,
      timeoutMs: 15000
    }
  }
  return {
    expression: String(expressionOrFn),
    timeoutMs: typeof args[0] === 'number' ? args[0] : 15000
  }
}

export function parseNativeWindowHandle(rawHandle) {
  let buf = null
  if (Buffer.isBuffer(rawHandle)) {
    buf = rawHandle
  } else if (ArrayBuffer.isView(rawHandle)) {
    buf = Buffer.from(rawHandle.buffer, rawHandle.byteOffset, rawHandle.byteLength)
  } else if (Array.isArray(rawHandle)) {
    buf = Buffer.from(rawHandle)
  }
  if (!buf || buf.length < 4) {
    throw new Error('Invalid native window handle buffer (expected at least 4 bytes)')
  }
  const hwnd = buf.length >= 8 ? Number(buf.readBigUInt64LE(0)) : buf.readUInt32LE(0)
  if (!Number.isSafeInteger(hwnd) || hwnd <= 0) {
    throw new Error(`Invalid native window handle value: ${hwnd}`)
  }
  return hwnd
}

export function normalizeWindowHwnd(hwnd) {
  let parsed = NaN
  if (typeof hwnd === 'bigint') {
    parsed = Number(hwnd)
  } else if (typeof hwnd === 'number') {
    parsed = hwnd
  } else if (typeof hwnd === 'string') {
    const trimmed = hwnd.trim()
    if (/^\d+$/.test(trimmed) || /^0x[0-9a-f]+$/i.test(trimmed)) {
      parsed = Number(trimmed)
    }
  }
  if (!Number.isSafeInteger(parsed) || parsed <= 0) {
    throw new Error(`Invalid Win32 HWND: ${String(hwnd)}`)
  }
  return parsed
}

export function findCdpTargetByUrl(targets, urlQuerySubstring) {
  if (typeof urlQuerySubstring !== 'string' || urlQuerySubstring.trim().length === 0) {
    throw new Error('urlQuerySubstring must be a non-empty string')
  }
  if (!Array.isArray(targets)) return null
  return (
    targets.find(
      (target) =>
        target &&
        target.type === 'page' &&
        typeof target.url === 'string' &&
        !target.url.trim().toLowerCase().startsWith('devtools://') &&
        target.url.includes(urlQuerySubstring) &&
        typeof target.webSocketDebuggerUrl === 'string' &&
        target.webSocketDebuggerUrl.length > 0
    ) || null
  )
}

export function findWindowHandleMatch(handles, matcher, opts = {}) {
  const requireVisible = opts.requireVisible !== false
  const requireBounds = opts.requireBounds !== false
  let predicate = null

  if (typeof matcher === 'string') {
    if (matcher.trim().length === 0) {
      throw new Error('Window handle matcher string must be non-empty')
    }
    predicate = (w) =>
      String(w.url || '').includes(matcher) || String(w.title || '').includes(matcher)
  } else if (matcher instanceof RegExp) {
    predicate = (w) => matcher.test(String(w.url || '')) || matcher.test(String(w.title || ''))
  } else if (typeof matcher === 'function') {
    predicate = matcher
  } else if (matcher && typeof matcher === 'object') {
    const hasFilter =
      typeof matcher.urlIncludes === 'string' ||
      typeof matcher.title === 'string' ||
      matcher.titlePattern instanceof RegExp ||
      matcher.hwnd != null ||
      matcher.id != null
    if (!hasFilter) {
      throw new Error('Window handle matcher object must specify at least one filter property')
    }
    const expectedHwnd = matcher.hwnd != null ? normalizeWindowHwnd(matcher.hwnd) : null
    predicate = (w) => {
      if (
        typeof matcher.urlIncludes === 'string' &&
        !String(w.url || '').includes(matcher.urlIncludes)
      ) {
        return false
      }
      if (typeof matcher.title === 'string' && w.title !== matcher.title) {
        return false
      }
      if (
        matcher.titlePattern instanceof RegExp &&
        !matcher.titlePattern.test(String(w.title || ''))
      ) {
        return false
      }
      if (expectedHwnd != null && Number(w.hwnd) !== expectedHwnd) {
        return false
      }
      if (matcher.id != null && w.id !== matcher.id) {
        return false
      }
      return true
    }
  } else {
    throw new Error('Invalid window handle matcher')
  }

  if (!Array.isArray(handles)) return null

  for (const w of handles) {
    if (!w || typeof w !== 'object') continue
    if (!predicate(w)) continue
    if (requireVisible && w.visible !== true) continue
    const hwndNum = Number(w.hwnd)
    if (!Number.isSafeInteger(hwndNum) || hwndNum <= 0) continue
    if (requireBounds) {
      const bw = Number(w.bounds?.width ?? w.width)
      const bh = Number(w.bounds?.height ?? w.height)
      if (!Number.isFinite(bw) || bw <= 0 || !Number.isFinite(bh) || bh <= 0) {
        continue
      }
    }
    return w
  }
  return null
}

export function resolveCompanionCapturePlan(winEntry, options = {}) {
  const requireVisible = options.requireVisible !== false
  if (requireVisible) {
    if (!winEntry) {
      throw new Error(
        `Window HWND ${options.hwnd ?? ''} not found in Win32 window list`
      )
    }
    if (!winEntry.visible) {
      throw new Error(`Window HWND ${winEntry.hwnd} is not visible`)
    }
    if (!(Number(winEntry.width) > 0) || !(Number(winEntry.height) > 0)) {
      throw new Error(
        `Window HWND ${winEntry.hwnd} has invalid client bounds (${winEntry.width}x${winEntry.height})`
      )
    }
  }

  let expectedDpi = null
  if (options.expectedDpi != null) {
    expectedDpi = Number(options.expectedDpi)
    if (!Number.isFinite(expectedDpi) || expectedDpi <= 0) {
      throw new Error(`Invalid expectedDpi: ${options.expectedDpi}`)
    }
    if (winEntry?.dpi != null && Number(winEntry.dpi) !== expectedDpi) {
      throw new Error(
        `Window DPI mismatch for HWND ${winEntry.hwnd}: expected ${expectedDpi}, got ${winEntry.dpi}`
      )
    }
  }

  const dpi =
    winEntry?.dpi && Number(winEntry.dpi) > 0
      ? Number(winEntry.dpi)
      : options.dpi && Number(options.dpi) > 0
        ? Number(options.dpi)
        : expectedDpi && expectedDpi > 0
          ? expectedDpi
          : 96
  const scale = dpi / 96

  let expectedWidth =
    options.expectedWidth != null ? Math.round(Number(options.expectedWidth)) : null
  let expectedHeight =
    options.expectedHeight != null ? Math.round(Number(options.expectedHeight)) : null

  if (expectedWidth == null && options.width != null) {
    expectedWidth =
      options.logical === true
        ? Math.round(Number(options.width) * scale)
        : Math.round(Number(options.width))
  }
  if (expectedHeight == null && options.height != null) {
    expectedHeight =
      options.logical === true
        ? Math.round(Number(options.height) * scale)
        : Math.round(Number(options.height))
  }

  if (expectedWidth != null && (!Number.isFinite(expectedWidth) || expectedWidth <= 0)) {
    throw new Error(`Invalid expected capture width: ${expectedWidth}`)
  }
  if (expectedHeight != null && (!Number.isFinite(expectedHeight) || expectedHeight <= 0)) {
    throw new Error(`Invalid expected capture height: ${expectedHeight}`)
  }

  const expectedLogicalBounds = options.expectedLogicalBounds || null
  const actualLogicalBounds = options.logicalBounds || winEntry?.logicalBounds || null
  if (expectedLogicalBounds && actualLogicalBounds) {
    const tol = Math.max(0, Number(options.boundsTolerance ?? 4))
    if (expectedLogicalBounds.width != null) {
      const expW = Number(expectedLogicalBounds.width)
      const actW = Number(actualLogicalBounds.width)
      if (!Number.isFinite(actW) || Math.abs(actW - expW) > tol) {
        throw new Error(
          `Companion logical width mismatch: expected ${expW} (+/-${tol}), got ${actW}`
        )
      }
    }
    if (expectedLogicalBounds.height != null) {
      const expH = Number(expectedLogicalBounds.height)
      const actH = Number(actualLogicalBounds.height)
      if (!Number.isFinite(actH) || Math.abs(actH - expH) > tol) {
        throw new Error(
          `Companion logical height mismatch: expected ${expH} (+/-${tol}), got ${actH}`
        )
      }
    }
  }

  const useForeground = Boolean(options.foreground)
  const captureMethod =
    options.captureMethod || options.mode || (useForeground ? 'copyFromScreen' : 'printWindow')
  const resolvedHwnd =
    winEntry?.hwnd != null
      ? normalizeWindowHwnd(winEntry.hwnd)
      : options.hwnd != null
        ? normalizeWindowHwnd(options.hwnd)
        : null

  return {
    hwnd: resolvedHwnd,
    expectedWidth,
    expectedHeight,
    expectedDpi,
    allowMissingDpi: Boolean(options.allowMissingDpi),
    dpi,
    scale,
    region: options.region || (options.clientOnly === false ? 'window' : 'client'),
    clientOnly: options.clientOnly !== false,
    focus: options.focus !== undefined ? Boolean(options.focus) : useForeground,
    settleMs: Math.max(0, Number(options.settleMs ?? 150) || 0),
    captureMethod
  }
}

export function validateCapturedWindowResult(result, plan) {
  if (!result || typeof result !== 'object') {
    throw new Error('Capture returned empty result')
  }
  if (!plan || typeof plan !== 'object') {
    return result
  }
  if (plan.expectedDpi != null) {
    if (result.dpi == null) {
      if (plan.allowMissingDpi !== true) {
        throw new Error(
          `Captured window DPI missing: expected ${plan.expectedDpi}, got ${result.dpi}`
        )
      }
    } else {
      const actualDpi = Number(result.dpi)
      const expectedDpi = Number(plan.expectedDpi)
      if (!Number.isFinite(actualDpi) || Math.abs(actualDpi - expectedDpi) > 1) {
        throw new Error(
          `Captured window DPI mismatch: expected ${plan.expectedDpi}, got ${result.dpi}`
        )
      }
    }
  }
  if (plan.expectedWidth != null && result.width !== plan.expectedWidth) {
    throw new Error(
      `Captured window width mismatch: expected ${plan.expectedWidth}, got ${result.width}`
    )
  }
  if (plan.expectedHeight != null && result.height !== plan.expectedHeight) {
    throw new Error(
      `Captured window height mismatch: expected ${plan.expectedHeight}, got ${result.height}`
    )
  }
  return result
}

export function createCdpTargetWrapper(
  client,
  { target = null, child = null, onClose = null } = {}
) {
  const evalExpr = (expressionOrFn, ...args) => {
    const { expression, timeoutMs } = buildEvalExpression(expressionOrFn, args)
    return evaluateCdp(client, expression, timeoutMs)
  }

  const waitFor = async (expression, timeoutMs = 20000) => {
    const deadline = Date.now() + timeoutMs
    while (Date.now() < deadline) {
      if (child && child.exitCode !== null) {
        throw new Error(`Electron PID ${child.pid} exited while waiting for ${expression}`)
      }
      try {
        const val = await evalExpr(`Boolean(${expression})`)
        if (val) return true
      } catch {}
      await sleep(75)
    }
    throw new Error(`Timed out waiting for Electron expression: ${expression}`)
  }

  const getBoundingRect = async (selector) =>
    evalExpr(`(() => {
      const el = document.querySelector(${JSON.stringify(selector)});
      if (!el) return null;
      const r = el.getBoundingClientRect();
      return { x: r.left, y: r.top, width: r.width, height: r.height, right: r.right, bottom: r.bottom };
    })()`)

  const waitForSelector = async (selector, timeoutMs = 15000, opts = {}) => {
    if (typeof selector !== 'string' || selector.trim().length === 0) {
      throw new Error('waitForSelector requires a non-empty selector string')
    }
    const requireVisible = opts.visible !== false
    const deadline = Date.now() + timeoutMs
    while (Date.now() < deadline) {
      if (child && child.exitCode !== null) {
        throw new Error(`Electron PID ${child.pid} exited while waiting for selector ${selector}`)
      }
      try {
        const match = await evalExpr(`(() => {
          const el = document.querySelector(${JSON.stringify(selector)});
          if (!el) return null;
          const r = el.getBoundingClientRect();
          if (${JSON.stringify(requireVisible)} && !(r.width > 0 && r.height > 0)) return null;
          return { x: r.left, y: r.top, width: r.width, height: r.height, right: r.right, bottom: r.bottom };
        })()`)
        if (match) return match
      } catch {}
      await sleep(75)
    }
    throw new Error(`Timed out waiting for Electron selector: ${selector}`)
  }

  const waitForReady = async (timeoutMs = 15000) => {
    await waitFor(`document.readyState === 'complete'`, timeoutMs)
    await evalExpr('document.fonts.ready.then(() => true)', timeoutMs)
    return true
  }

  const settleAnimations = async () => {
    await evalExpr(`(() => {
      for (const anim of document.getAnimations()) {
        try {
          const timing = anim.effect?.getComputedTiming?.();
          if (timing && Number.isFinite(timing.endTime)) {
            anim.finish();
          }
        } catch {}
      }
      return true;
    })()`)
    await sleep(80)
  }

  const click = async (selector, timeoutMs = 15000) => {
    const rect = await waitForSelector(selector, timeoutMs, { visible: true })
    const x = rect.x + rect.width / 2
    const y = rect.y + rect.height / 2
    await client.send('Input.dispatchMouseEvent', {
      type: 'mouseMoved',
      x,
      y,
      button: 'none',
      clickCount: 0
    })
    await client.send('Input.dispatchMouseEvent', {
      type: 'mousePressed',
      x,
      y,
      button: 'left',
      clickCount: 1
    })
    await client.send('Input.dispatchMouseEvent', {
      type: 'mouseReleased',
      x,
      y,
      button: 'left',
      clickCount: 1
    })
    await sleep(120)
    return rect
  }

  const type = async (selector, text, opts = {}) => {
    await click(selector, opts.timeoutMs ?? 15000)
    if (opts.clear !== false) {
      await evalExpr(`(() => {
        const el = document.querySelector(${JSON.stringify(selector)});
        if (!el) return false;
        el.focus();
        if ('value' in el) {
          el.value = '';
          el.dispatchEvent(new Event('input', { bubbles: true }));
        }
        return true;
      })()`)
    }
    await client.send('Input.insertText', { text: String(text) })
    await sleep(100)
  }

  const queryText = (selector) =>
    evalExpr(`(() => {
      const el = document.querySelector(${JSON.stringify(selector)});
      return el ? (el.innerText ?? el.textContent ?? '') : null;
    })()`)

  const close = () => {
    try {
      onClose?.()
    } catch {}
    client.close()
  }

  return {
    target,
    cdp: client,
    get webSocketUrl() {
      return client.webSocketUrl
    },
    send: (method, params, timeoutMs) => client.send(method, params, timeoutMs),
    on: (method, handler) => client.on(method, handler),
    off: (method, handler) => client.off(method, handler),
    eval: evalExpr,
    waitFor,
    waitForSelector,
    waitForReady,
    settleAnimations,
    getBoundingRect,
    click,
    type,
    queryText,
    close
  }
}

const SIDEBAR_GROUP_BY_PAGE = {
  'streaming-home': 'streaming',
  discover: 'streaming',
  library: 'streaming',
  cloud: 'streaming',
  radio: 'streaming',
  network: 'streaming',
  allSongs: 'local-library',
  albums: 'local-library',
  artists: 'local-library',
  playlists: 'local-library',
  folders: 'local-library',
  genres: 'local-library',
  analytics: 'local-library'
}

export async function launchElectron(options = {}) {
  const referenceRoot = resolve(options.referenceRoot || ELECTRON_REF_ROOT)
  const electronExe = resolve(options.electronExe || ELECTRON_EXECUTABLE)
  if (!existsSync(electronExe)) {
    throw new Error(`Electron executable not found at ${electronExe}`)
  }
  if (!existsSync(join(referenceRoot, 'out', 'main', 'index.js'))) {
    throw new Error(`Built Electron main entrypoint missing under ${referenceRoot}/out/main/index.js`)
  }
  if (!options.userDataDir) {
    throw new Error('launchElectron requires options.userDataDir')
  }

  const userDataDir = resolve(options.userDataDir)
  const logDir = resolve(options.logDir || join(userDataDir, 'logs'))
  mkdirSync(userDataDir, { recursive: true })
  mkdirSync(logDir, { recursive: true })
  const logPath = join(logDir, 'electron.log')

  const enforceSilent = options.allowAudio !== true
  const enforceBridge =
    options.allowHardwareAudio !== true && options.preserveAudioOutput !== true
  if (enforceSilent || enforceBridge) {
    const electronSettingsPath = join(userDataDir, 'settings.json')
    if (!existsSync(electronSettingsPath)) {
      if (options.preserveMissingSettings !== true) {
        const initial = {}
        if (enforceSilent) initial.softwareVolume = 0
        if (enforceBridge) {
          initial.audioOutput = 'bridge-pcm'
          initial.audioDevice = '48000/2'
        }
        writeJsonNoBom(electronSettingsPath, initial)
      }
    } else {
      try {
        const parsed = JSON.parse(readFileSync(electronSettingsPath, 'utf8'))
        if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) {
          let dirty = false
          if (enforceSilent && parsed.softwareVolume === undefined) {
            parsed.softwareVolume = 0
            dirty = true
          }
          if (enforceBridge) {
            if (parsed.audioOutput === undefined) {
              parsed.audioOutput = 'bridge-pcm'
              dirty = true
            }
            if (parsed.audioDevice === undefined) {
              parsed.audioDevice = '48000/2'
              dirty = true
            }
          }
          if (dirty) {
            writeJsonNoBom(electronSettingsPath, parsed)
          }
        }
      } catch {
        // Leave intentionally corrupt settings untouched
      }
    }
  }

  let cachedCaptureExe = null
  const getCaptureExe = () => {
    if (cachedCaptureExe) return cachedCaptureExe
    const explicitCapture = options.captureExe || process.env.TWILIGHT_CAPTURE_EXECUTABLE
    if (explicitCapture) {
      const resolvedCapture = resolve(explicitCapture)
      if (!existsSync(resolvedCapture)) {
        throw new Error(
          `capture_client.exe not found at ${resolvedCapture}. Build with: cargo build -p twilight-app --example capture_client`
        )
      }
      cachedCaptureExe = resolvedCapture
      return cachedCaptureExe
    }
    cachedCaptureExe = resolveGpuiBinaries(options).captureExe
    return cachedCaptureExe
  }
  const tryGetCaptureExe = () => {
    try {
      return getCaptureExe()
    } catch {
      return null
    }
  }
  if (options.requireCaptureClient === true) {
    getCaptureExe()
  }
  const foreground = isForegroundMode(options)

  const env = { ...process.env, ...(options.env || {}) }
  delete env.ELECTRON_RUN_AS_NODE
  delete env.ELECTRON_RENDERER_URL
  env.TWILIGHT_DEV_USER_DATA_DIR = userDataDir
  env.TWILIGHT_LOG_DIRECTORY = logDir
  if (!foreground && env.TWILIGHT_CAPTURE_KEEP_POINTER === undefined) {
    env.TWILIGHT_CAPTURE_KEEP_POINTER = '1'
  }

  const elevated = isElevatedWindowsSession()
  const args = [
    referenceRoot,
    '--inspect=127.0.0.1:0',
    '--remote-debugging-port=0',
    '--remote-debugging-address=127.0.0.1',
    ...(options.allowAudio === true ? [] : ['--mute-audio']),
    ...(elevated || process.env.DSH_SESSION_ID ? ['--no-sandbox'] : []),
    ...(options.extraArgs || [])
  ]

  if (options.signal?.aborted) {
    throw createAbortError(options.signal)
  }

  const portFile = join(userDataDir, 'DevToolsActivePort')
  try {
    unlinkSync(portFile)
  } catch (err) {
    if (err?.code !== 'ENOENT') {
      // Best-effort cleanup of stale DevToolsActivePort before spawn
    }
  }

  const child = spawn(electronExe, args, {
    cwd: referenceRoot,
    env,
    windowsHide: false,
    stdio: ['ignore', 'pipe', 'pipe']
  })

  let combinedLog = ''
  const logStream = createWriteStream(logPath, { flags: 'a' })
  const appendLog = (chunk) => {
    const text = chunk.toString('utf8')
    combinedLog += text
    logStream.write(text)
  }
  child.stdout?.on('data', appendLog)
  child.stderr?.on('data', appendLog)
  child.once('exit', () => {
    try {
      logStream.end()
    } catch {}
  })

  const waitUntil = async (fn, label, timeoutMs = 45000) => {
    const deadline = Date.now() + timeoutMs
    while (Date.now() < deadline) {
      if (options.signal?.aborted) {
        throw createAbortError(options.signal)
      }
      if (child.exitCode !== null) {
        throw new Error(
          `Electron PID ${child.pid} exited (code ${child.exitCode}) while waiting for: ${label}. See ${logPath}`
        )
      }
      const val = await fn()
      if (val) return val
      await abortableSleep(100, options.signal)
    }
    throw new Error(`Timed out after ${timeoutMs}ms waiting for: ${label}. See ${logPath}`)
  }

  let mainCdp = null
  let cdp = null
  let cdpPort = null
  const companionClients = new Set()
  let win = null
  let closePromise = null

  const close = () => {
    if (closePromise) return closePromise
    closePromise = (async () => {
      let closeSignalSent = false
      try {
        if (mainCdp && child.exitCode === null) {
          closeSignalSent = true
          await Promise.race([
            evaluateCdp(
              mainCdp,
              `(()=>{try{const {BrowserWindow}=process.mainModule.require('electron');for(const w of BrowserWindow.getAllWindows()){if(!w.isDestroyed())w.close();}}catch{}})()`,
              3000,
              { awaitPromise: false }
            ),
            sleep(2000)
          ])
        } else if (win?.hwnd && child.exitCode === null) {
          const captureExe = tryGetCaptureExe()
          if (captureExe) {
            closeSignalSent = true
            runCaptureClient(captureExe, ['--close', win.hwnd, child.pid], { timeoutMs: 3000 })
          }
        }
      } catch {}
      for (const compClient of [...companionClients]) {
        try {
          compClient.close()
        } catch {}
      }
      companionClients.clear()
      cdp?.close()
      mainCdp?.close()

      if (closeSignalSent) {
        const deadline = Date.now() + 8000
        while (child.exitCode === null && Date.now() < deadline) {
          await sleep(100)
        }
      }
      let forceKilled = false
      if (child.exitCode === null) {
        forceKilled = true
        killProcessTree(child.pid)
      }
      if (process.platform === 'win32') {
        if (forceKilled) {
          await sleep(80)
        }
        await killElectronByUserDataDir(userDataDir, child.pid, {
          secondPass: forceKilled
        })
      }
    })()
    return closePromise
  }

  if (typeof options.onSpawn === 'function') {
    options.onSpawn(close)
  }

  try {
    const mainInspectorUrl = await waitUntil(
      () =>
        combinedLog.match(/Debugger listening on (ws:\/\/127\.0\.0\.1:\d+\/[^\s]+)/)?.[1] || null,
      'Electron main inspector URL',
      options.startupTimeoutMs ?? 45000
    )
    mainCdp = new CdpClient(mainInspectorUrl)
    await mainCdp.connect()
    if (!foreground) {
      await evaluateCdp(
        mainCdp,
        `(() => {
          try {
            const { BrowserWindow } = process.mainModule.require('electron');
            if (BrowserWindow?.prototype && typeof BrowserWindow.prototype.showInactive === 'function') {
              BrowserWindow.prototype.show = BrowserWindow.prototype.showInactive;
            }
          } catch {}
          return true;
        })()`,
        15000,
        { awaitPromise: false }
      )
    }

    const portFile = join(userDataDir, 'DevToolsActivePort')
    const port = await waitUntil(() => {
      if (!existsSync(portFile)) return null
      const num = Number(readFileSync(portFile, 'utf8').split('\n')[0]?.trim())
      return Number.isFinite(num) && num > 0 ? num : null
    }, 'DevToolsActivePort')
    cdpPort = port

    const target = await waitUntil(async () => {
      try {
        const res = await fetch(`http://127.0.0.1:${port}/json/list`, {
          signal: AbortSignal.timeout(4000)
        })
        const pages = await res.json()
        return findCdpTargetByUrl(pages, '/out/renderer/index.html')
      } catch {
        return null
      }
    }, 'Electron renderer CDP target')

    cdp = new CdpClient(target.webSocketDebuggerUrl)
    await cdp.connect()
    await cdp.send('Page.enable')

    const muteAudio = options.allowAudio !== true
    let fixedDateReloadToken = null

    if (options.fixedDate) {
      fixedDateReloadToken = `${Date.now()}-${Math.random().toString(36).slice(2)}`
      const reloadTimeoutMs = options.startupTimeoutMs ?? 45000

      await evaluateCdp(
        mainCdp,
        `(() => {
          try {
            const { BrowserWindow } = process.mainModule.require('electron');
            if (!${JSON.stringify(foreground)} && BrowserWindow?.prototype && typeof BrowserWindow.prototype.showInactive === 'function') {
              BrowserWindow.prototype.show = BrowserWindow.prototype.showInactive;
            }
            for (const win of BrowserWindow.getAllWindows()) {
              if (!win.isDestroyed()) {
                win.webContents.setBackgroundThrottling(false);
                if (${JSON.stringify(muteAudio)}) {
                  win.webContents.setAudioMuted(true);
                }
              }
            }
          } catch {}
          return true;
        })()`,
        15000,
        { awaitPromise: false }
      )

      let mainFrameId = null
      let preReloadLoaderId = null
      try {
        const frameTreeRes = await cdp.send('Page.getFrameTree')
        mainFrameId = frameTreeRes?.frameTree?.frame?.id || null
        preReloadLoaderId = frameTreeRes?.frameTree?.frame?.loaderId || null
      } catch {}

      try {
        await evaluateCdp(
          cdp,
          `(() => { globalThis.__twilightPreReloadToken = ${JSON.stringify(fixedDateReloadToken)}; return true; })()`
        )
      } catch {}

      await cdp.send('Page.addScriptToEvaluateOnNewDocument', {
        runImmediately: false,
        source: `{
          const NativeDate = Date;
          globalThis.__twilightReferenceDate = NativeDate;
          const fixed = ${JSON.stringify(String(options.fixedDate))};
          globalThis.Date = class extends NativeDate {
            constructor(...args) { super(...(args.length ? args : [fixed])); }
            static now() { return new NativeDate(fixed).getTime(); }
          };
          globalThis.__twilightFixedDateToken = ${JSON.stringify(fixedDateReloadToken)};
        }`
      })

      let committedNav = false
      let loadFired = false
      const reloadDonePromise = new Promise((resolveReload, rejectReload) => {
        let settled = false
        let timer = null
        let offNav = () => {}
        let offLoad = () => {}
        let offStopped = () => {}
        const onCdpClosed = (err) => finish(err)
        const onChildExit = (code) => {
          finish(
            new Error(
              `Electron PID ${child.pid} exited (code ${code}) during Page.reload. See ${logPath}`
            )
          )
        }
        const onAbort = () => finish(createAbortError(options.signal))
        const cleanup = () => {
          if (timer) clearTimeout(timer)
          offNav()
          offLoad()
          offStopped()
          cdp.closeListeners.delete(onCdpClosed)
          child.off('exit', onChildExit)
          options.signal?.removeEventListener('abort', onAbort)
        }
        const finish = (err) => {
          if (settled) return
          settled = true
          cleanup()
          if (err) rejectReload(err)
          else resolveReload()
        }
        const maybeComplete = () => {
          if (committedNav && loadFired) {
            finish()
          }
        }

        if (options.signal?.aborted) {
          finish(createAbortError(options.signal))
          return
        }
        if (child.exitCode !== null) {
          finish(
            new Error(
              `Electron PID ${child.pid} exited (code ${child.exitCode}) before Page.reload. See ${logPath}`
            )
          )
          return
        }

        timer = setTimeout(() => {
          finish(
            new Error(
              `Timed out after ${reloadTimeoutMs}ms waiting for Electron Page.reload completion. See ${logPath}`
            )
          )
        }, reloadTimeoutMs)

        offNav = cdp.on('Page.frameNavigated', (params) => {
          const frame = params?.frame
          if (!frame) return
          if (mainFrameId && frame.id !== mainFrameId) return
          if (!mainFrameId && frame.parentId) return
          if (preReloadLoaderId && frame.loaderId === preReloadLoaderId) return
          committedNav = true
          maybeComplete()
        })
        offLoad = cdp.on('Page.loadEventFired', () => {
          if (committedNav) {
            loadFired = true
            maybeComplete()
          }
        })
        offStopped = cdp.on('Page.frameStoppedLoading', (params) => {
          if (committedNav && (!mainFrameId || params?.frameId === mainFrameId)) {
            loadFired = true
            maybeComplete()
          }
        })

        cdp.closeListeners.add(onCdpClosed)
        child.once('exit', onChildExit)
        if (options.signal) {
          options.signal.addEventListener('abort', onAbort, { once: true })
        }
      })

      await cdp.send('Page.reload')
      await reloadDonePromise
    }

    await evaluateCdp(
      mainCdp,
      `(() => {
        const { BrowserWindow } = process.mainModule.require('electron');
        const useForeground = ${JSON.stringify(foreground)};
        if (!useForeground && BrowserWindow?.prototype && typeof BrowserWindow.prototype.showInactive === 'function') {
          BrowserWindow.prototype.show = BrowserWindow.prototype.showInactive;
        }
        const all = BrowserWindow.getAllWindows();
        const w = all.find((win) => win.getTitle() === 'Twilight Echo') || all[0];
        if (!w) throw new Error('Electron BrowserWindow missing');
        for (const win of all) {
          if (!win.isDestroyed()) {
            win.webContents.setBackgroundThrottling(false);
            if (${JSON.stringify(muteAudio)}) {
              win.webContents.setAudioMuted(true);
            }
          }
        }
        if (useForeground) {
          if (w.isMinimized()) w.restore();
          w.show();
          w.focus();
        } else {
          w.showInactive();
        }
        return w.id;
      })()`,
      15000,
      { awaitPromise: false }
    )

    const readyCheckExpr = fixedDateReloadToken
      ? `globalThis.__twilightFixedDateToken === ${JSON.stringify(fixedDateReloadToken)} && globalThis.__twilightPreReloadToken === undefined && document.readyState === 'complete' && Boolean(window.api?.themes) && (document.body?.innerText?.length || 0) > 10`
      : `document.readyState === 'complete' && Boolean(window.api?.themes) && (document.body?.innerText?.length || 0) > 10`

    await waitUntil(async () => {
      try {
        return await evaluateCdp(cdp, readyCheckExpr)
      } catch {
        return false
      }
    }, 'Electron renderer ready')

    await evaluateCdp(cdp, 'document.fonts.ready.then(() => true)')

    const captureExe = tryGetCaptureExe()
    if (captureExe) {
      win = await waitUntil(() => {
        try {
          return pickMainWindow(listWindows(child.pid, captureExe))
        } catch {
          return null
        }
      }, 'Electron Win32 HWND')

      if (foreground && win?.hwnd) {
        focusWindowForeground(win.hwnd)
        win = pickMainWindow(listWindows(child.pid, captureExe)) || win
      }
    } else {
      win = await waitUntil(async () => {
        try {
          return await evaluateCdp(
            mainCdp,
            `(() => {
              const { BrowserWindow, screen } = process.mainModule.require('electron');
              const w = BrowserWindow.getAllWindows().find((win) =>
                win && !win.isDestroyed() &&
                /^Twilight\\s?Echo(?:\\s+GPUI)?$/i.test(String(win.getTitle() || '')) &&
                win.isVisible() &&
                win.getBounds().width > 500 &&
                win.getBounds().height > 400
              );
              if (!w) return null;
              const bounds = w.getBounds();
              let dpi = 96;
              try {
                const disp = screen.getDisplayMatching(bounds);
                if (disp && Number.isFinite(disp.scaleFactor) && disp.scaleFactor > 0) {
                  dpi = Math.round(disp.scaleFactor * 96);
                }
              } catch {}
              let hwnd = null;
              try {
                const buf = w.getNativeWindowHandle();
                if (buf && buf.length >= 8) hwnd = Number(buf.readBigUInt64LE(0));
                else if (buf && buf.length >= 4) hwnd = buf.readUInt32LE(0);
              } catch {}
              return {
                hwnd,
                pid: process.pid,
                title: w.getTitle(),
                visible: w.isVisible(),
                width: Math.round(bounds.width * (dpi / 96)),
                height: Math.round(bounds.height * (dpi / 96)),
                dpi,
                logicalBounds: bounds
              };
            })()`,
            15000,
            { awaitPromise: false }
          )
        } catch {
          return null
        }
      }, 'Electron BrowserWindow handle')

      if (foreground && win?.hwnd) {
        focusWindowForeground(win.hwnd)
      }
    }
  } catch (err) {
    await close()
    throw err
  }

  const evalRenderer = (expressionOrFn, ...args) => {
    const { expression, timeoutMs } = buildEvalExpression(expressionOrFn, args)
    return evaluateCdp(cdp, expression, timeoutMs)
  }
  const evalMain = (expressionOrFn, ...args) => {
    const { expression, timeoutMs } = buildEvalExpression(expressionOrFn, args)
    return evaluateCdp(mainCdp, expression, timeoutMs, { awaitPromise: false })
  }

  const getAllWindowHandles = async () => {
    const handles = await evalMain(`(() => {
      const { BrowserWindow } = process.mainModule.require('electron');
      return BrowserWindow.getAllWindows()
        .filter((w) => w && !w.isDestroyed())
        .map((w) => {
          let url = '';
          try {
            if (w.webContents && !w.webContents.isDestroyed()) {
              url = w.webContents.getURL() || '';
            }
          } catch {}
          let hwnd = null;
          try {
            const buf = w.getNativeWindowHandle();
            if (buf && buf.length >= 8) {
              hwnd = Number(buf.readBigUInt64LE(0));
            } else if (buf && buf.length >= 4) {
              hwnd = buf.readUInt32LE(0);
            }
          } catch {}
          return {
            id: w.id,
            title: w.getTitle(),
            visible: w.isVisible(),
            bounds: w.getBounds(),
            url,
            hwnd
          };
        });
    })()`)
    return Array.isArray(handles) ? handles : []
  }

  const waitForWindowHandle = async (matcher, timeoutMs = 15000, opts = {}) => {
    return waitUntil(
      async () => {
        const handles = await getAllWindowHandles()
        return findWindowHandleMatch(handles, matcher, opts)
      },
      `Electron window handle matching ${typeof matcher === 'string' ? matcher : 'predicate'}`,
      timeoutMs
    )
  }

  const connectCompanionTarget = async (urlQuerySubstring, timeoutMs = 15000) => {
    if (typeof urlQuerySubstring !== 'string' || urlQuerySubstring.trim().length === 0) {
      throw new Error('connectCompanionTarget requires a non-empty urlQuerySubstring')
    }
    if (!cdpPort) {
      throw new Error('Electron DevTools CDP port is unavailable')
    }
    const target = await waitUntil(async () => {
      try {
        const res = await fetch(`http://127.0.0.1:${cdpPort}/json`, {
          signal: AbortSignal.timeout(4000)
        })
        if (!res.ok) return null
        const pages = await res.json()
        return findCdpTargetByUrl(pages, urlQuerySubstring)
      } catch {
        return null
      }
    }, `Electron companion CDP target (${urlQuerySubstring})`, timeoutMs)

    const companionCdp = new CdpClient(target.webSocketDebuggerUrl)
    companionClients.add(companionCdp)
    try {
      await companionCdp.connect(Math.min(15000, timeoutMs))
      await companionCdp.send('Page.enable')
    } catch (err) {
      companionClients.delete(companionCdp)
      companionCdp.close()
      throw err
    }

    return createCdpTargetWrapper(companionCdp, {
      target,
      child,
      onClose: () => companionClients.delete(companionCdp)
    })
  }

  const setBrowserWindowBounds = async (windowId, bounds) => {
    if (!Number.isFinite(Number(windowId)) || Number(windowId) <= 0) {
      throw new Error(`Invalid BrowserWindow ID: ${windowId}`)
    }
    if (!bounds || typeof bounds !== 'object') {
      throw new Error('setBrowserWindowBounds requires a bounds object')
    }
    return evalMain(
      `((id, nextBounds) => {
        const { BrowserWindow } = process.mainModule.require('electron');
        const w = BrowserWindow.fromId(id);
        if (!w || w.isDestroyed()) throw new Error('BrowserWindow not found: ' + id);
        const wasResizable = w.isResizable();
        if (!wasResizable) w.setResizable(true);
        try {
          const cur = w.getBounds();
          w.setBounds({
            x: nextBounds.x != null ? Math.round(Number(nextBounds.x)) : cur.x,
            y: nextBounds.y != null ? Math.round(Number(nextBounds.y)) : cur.y,
            width: nextBounds.width != null ? Math.round(Number(nextBounds.width)) : cur.width,
            height: nextBounds.height != null ? Math.round(Number(nextBounds.height)) : cur.height
          });
        } finally {
          if (!wasResizable) w.setResizable(false);
        }
        return w.getBounds();
      })(${JSON.stringify(Number(windowId))}, ${JSON.stringify(bounds)})`
    )
  }

  const setWindowBounds = async (matcherOrId, bounds, opts = {}) => {
    if (typeof matcherOrId === 'number') {
      return setBrowserWindowBounds(matcherOrId, bounds)
    }
    const winInfo = await waitForWindowHandle(matcherOrId, opts.timeoutMs ?? 15000, {
      requireVisible: opts.requireVisible === true,
      requireBounds: opts.requireBounds === true
    })
    return setBrowserWindowBounds(winInfo.id, bounds)
  }

  const mainTarget = createCdpTargetWrapper(cdp, { child })
  const waitForSelector = (selector, timeoutMs = 15000, opts = {}) =>
    mainTarget.waitForSelector(selector, timeoutMs, opts)

  const waitFor = async (expression, timeoutMs = 20000) => {
    const deadline = Date.now() + timeoutMs
    while (Date.now() < deadline) {
      if (child.exitCode !== null) {
        throw new Error(`Electron PID ${child.pid} exited while waiting for ${expression}`)
      }
      try {
        const val = await evalRenderer(`Boolean(${expression})`)
        if (val) return true
      } catch {}
      await sleep(75)
    }
    throw new Error(`Timed out waiting for Electron expression: ${expression}`)
  }

  const settleAnimations = async () => {
    await evalRenderer(`(() => {
      for (const anim of document.getAnimations()) {
        try {
          const timing = anim.effect?.getComputedTiming?.();
          if (timing && Number.isFinite(timing.endTime)) {
            anim.finish();
          }
        } catch {}
      }
      return true;
    })()`)
    await sleep(80)
  }

  const getBoundingRect = async (selector) => {
    const rect = await evalRenderer(`(() => {
      const el = document.querySelector(${JSON.stringify(selector)});
      if (!el) return null;
      const r = el.getBoundingClientRect();
      return { x: r.left, y: r.top, width: r.width, height: r.height, right: r.right, bottom: r.bottom };
    })()`)
    return rect
  }

  const click = async (selector, timeoutMs = 15000) => {
    await waitFor(
      `(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return false; const r = el.getBoundingClientRect(); return r.width > 0 && r.height > 0; })()`,
      timeoutMs
    )
    const rect = await getBoundingRect(selector)
    const x = rect.x + rect.width / 2
    const y = rect.y + rect.height / 2
    await cdp.send('Input.dispatchMouseEvent', {
      type: 'mouseMoved',
      x,
      y,
      button: 'none',
      clickCount: 0
    })
    await cdp.send('Input.dispatchMouseEvent', {
      type: 'mousePressed',
      x,
      y,
      button: 'left',
      clickCount: 1
    })
    await cdp.send('Input.dispatchMouseEvent', {
      type: 'mouseReleased',
      x,
      y,
      button: 'left',
      clickCount: 1
    })
    await sleep(120)
    return rect
  }

  const type = async (selector, text, opts = {}) => {
    await click(selector)
    if (opts.clear !== false) {
      await evalRenderer(`(() => {
        const el = document.querySelector(${JSON.stringify(selector)});
        if (!el) return false;
        el.focus();
        if ('value' in el) {
          el.value = '';
          el.dispatchEvent(new Event('input', { bubbles: true }));
        }
        return true;
      })()`)
    }
    await cdp.send('Input.insertText', { text: String(text) })
    await sleep(100)
  }

  const queryText = (selector) =>
    evalRenderer(`(() => {
      const el = document.querySelector(${JSON.stringify(selector)});
      return el ? (el.innerText ?? el.textContent ?? '') : null;
    })()`)

  const openMenu = async () => {
    const isOpen = await evalRenderer(`Boolean(document.querySelector('.side-menu.open'))`)
    if (!isOpen) {
      await click('.title-bar .menu-btn')
      await waitFor(`Boolean(document.querySelector('.side-menu.open'))`)
      await settleAnimations()
    }
  }

  const closeMenu = async () => {
    const isOpen = await evalRenderer(`Boolean(document.querySelector('.side-menu.open'))`)
    if (isOpen) {
      await click('.title-bar .menu-btn')
      await waitFor(`!document.querySelector('.side-menu.open')`)
      await settleAnimations()
    }
  }

  const navigatePage = async (pageId) => {
    if (pageId === 'zones') {
      await openTool('zones')
      return
    }
    await openMenu()
    const group = SIDEBAR_GROUP_BY_PAGE[pageId]
    if (group) {
      const groupBtnSel = `.side-menu .menu-group-toggle[aria-controls="sidebar-group-${group}"]`
      const expanded = await evalRenderer(
        `document.querySelector(${JSON.stringify(groupBtnSel)})?.getAttribute('aria-expanded') === 'true'`
      )
      if (!expanded) {
        await click(groupBtnSel)
        await waitFor(
          `document.querySelector(${JSON.stringify(groupBtnSel)})?.getAttribute('aria-expanded') === 'true'`
        )
      }
    }
    const pageSel = `.side-menu button[data-page-id="${pageId}"]`
    await click(pageSel)
    await waitFor(
      `document.querySelector(${JSON.stringify(pageSel)})?.getAttribute('aria-current') === 'page'`
    )
    await sleep(120)
  }

  const openTool = async (tool) => {
    const map = {
      dsp: '.title-bar .dsp-btn',
      zones: '.title-bar .zones-btn',
      appearance: '.title-bar .appearance-btn',
      plugins: '.title-bar .plugins-btn',
      settings:
        '.title-bar .settings-btn:not(.dsp-btn):not(.zones-btn):not(.appearance-btn):not(.plugin-titlebar-btn)'
    }
    const sel = map[tool]
    if (!sel) throw new Error(`Unknown TitleBar tool: ${tool}`)
    const pressed = await evalRenderer(
      `document.querySelector(${JSON.stringify(sel)})?.getAttribute('aria-pressed') === 'true'`
    )
    if (!pressed) {
      await click(sel)
      await sleep(200)
    }
  }

  const closeTool = async (tool) => {
    if (tool === 'zones') {
      const zonesSel = '.title-bar .zones-btn'
      const pressed = await evalRenderer(
        `document.querySelector(${JSON.stringify(zonesSel)})?.getAttribute('aria-pressed') === 'true'`
      )
      if (pressed) {
        await navigatePage('local-home')
        await closeMenu()
        await waitFor(
          `document.querySelector(${JSON.stringify(zonesSel)})?.getAttribute('aria-pressed') !== 'true'`
        )
        await sleep(160)
      }
      return
    }
    const map = {
      dsp: '.title-bar .dsp-btn',
      appearance: '.title-bar .appearance-btn',
      plugins: '.title-bar .plugins-btn',
      settings:
        '.title-bar .settings-btn:not(.dsp-btn):not(.zones-btn):not(.appearance-btn):not(.plugin-titlebar-btn)'
    }
    const sel = map[tool]
    if (!sel) throw new Error(`Unknown TitleBar tool: ${tool}`)
    const pressed = await evalRenderer(
      `document.querySelector(${JSON.stringify(sel)})?.getAttribute('aria-pressed') === 'true'`
    )
    if (pressed) {
      await click(sel)
      await waitFor(
        `document.querySelector(${JSON.stringify(sel)})?.getAttribute('aria-pressed') !== 'true'`
      )
      await sleep(160)
    }
  }

  const openSettingsSection = async (sectionKey) => {
    const settingsSel =
      '.settings-overlay-root--active .settings-preview-page[data-settings-layout="categories"]:not(.appearance-page)'
    const settingsOpenExpr = `(() => { const el = document.querySelector(${JSON.stringify(settingsSel)}); return Boolean(el && el.getBoundingClientRect().height > 0); })()`
    const hasSettings = await evalRenderer(settingsOpenExpr)
    if (!hasSettings) {
      await openTool('settings')
      await waitFor(settingsOpenExpr)
    }
    await click(`.preview-nav-item[data-settings-category="${sectionKey}"]`)
    await waitFor(
      `(() => { const el = document.querySelector('#${sectionKey}'); return Boolean(el && el.getBoundingClientRect().height > 0); })()`
    )
  }

  const refreshWindow = () => {
    const main = pickMainWindow(listWindows(child.pid, getCaptureExe()))
    if (main) win = main
    return win
  }

  const focusForeground = () => {
    refreshWindow()
    if (!win?.hwnd) {
      throw new Error(`Electron main window HWND unavailable for PID ${child.pid}`)
    }
    const info = focusWindowForeground(win.hwnd)
    refreshWindow()
    return info
  }

  const hotkey = async (combo, hotkeyOpts = {}) => {
    const useForeground = hotkeyOpts.foreground ?? foreground
    if (!useForeground) {
      throw new Error(`Electron hotkey("${combo}") requires foreground: true`)
    }
    refreshWindow()
    const parsed = sendForegroundHotkey(win.hwnd, combo, {
      focus: hotkeyOpts.focus !== false && !/^media|^volume/i.test(String(combo))
    })
    await sleep(140)
    return parsed
  }

  const getScale = () => (win?.dpi && win.dpi > 0 ? win.dpi / 96 : 1)

  const captureWindow = async (outPng, opts = {}) => {
    const absPng = resolve(outPng)
    const useForeground = opts.foreground ?? foreground
    const mode =
      opts.captureMethod || opts.mode || (useForeground ? 'copyFromScreen' : 'printWindow')
    if (mode === 'cdp') {
      const scale = getScale()
      const logicalW = opts.width || 1200
      const logicalH = opts.height || 800
      await cdp.send('Emulation.setDeviceMetricsOverride', {
        width: Math.round(logicalW),
        height: Math.round(logicalH),
        deviceScaleFactor: scale,
        mobile: false
      })
      await settleAnimations()
      const { data } = await cdp.send('Page.captureScreenshot', {
        format: 'png',
        captureBeyondViewport: false
      })
      const { writeFileSync } = await import('node:fs')
      const { dirname } = await import('node:path')
      mkdirSync(dirname(absPng), { recursive: true })
      writeFileSync(absPng, Buffer.from(data, 'base64'))
      const info = inspectPng(absPng)
      return {
        pid: child.pid,
        hwnd: win?.hwnd || null,
        width: info.width,
        height: info.height,
        dpi: win?.dpi || 96,
        backend: 'cdp-Page.captureScreenshot',
        pngPath: absPng
      }
    }

    refreshWindow()
    const scale = getScale()
    const logical = opts.logical !== false
    const width = opts.width
      ? logical
        ? Math.round(opts.width * scale)
        : Math.round(opts.width)
      : win.width
    const height = opts.height
      ? logical
        ? Math.round(opts.height * scale)
        : Math.round(opts.height)
      : win.height

    if (mode === 'copyFromScreen') {
      const captureExe = getCaptureExe()
      if (opts.prepare !== false) {
        const prep = runCaptureClient(
          captureExe,
          ['--prepare-only', win.hwnd, child.pid, width, height],
          { foreground: useForeground }
        )
        if (prep.status !== 0) {
          throw new Error(`--prepare-only ${width}x${height} failed: ${prep.stderr || prep.stdout}`)
        }
        refreshWindow()
      }
      await settleAnimations()
      return captureWindowCopyFromScreen({
        hwnd: win.hwnd,
        pid: child.pid,
        outPng: absPng,
        expectedWidth: width,
        expectedHeight: height,
        region: opts.region || 'client',
        clientOnly: opts.clientOnly !== false,
        focus: opts.focus !== false,
        settleMs: opts.settleMs ?? 180
      })
    }

    await settleAnimations()
    return captureHwndToPng({
      captureExe: getCaptureExe(),
      hwnd: win.hwnd,
      pid: child.pid,
      outPng: absPng,
      width,
      height,
      prepare: opts.prepare !== false
    })
  }

  const captureWindowByHwnd = async (hwnd, outPath, options = {}) => {
    const normalizedHwnd = normalizeWindowHwnd(hwnd)
    if (typeof outPath !== 'string' || outPath.trim().length === 0) {
      throw new Error('captureWindowByHwnd requires a non-empty outPath')
    }
    const captureExe = getCaptureExe()
    const absPng = resolve(outPath)
    const useForeground = options.foreground ?? foreground
    let winEntry =
      options._winEntry ||
      listWindows(child.pid, captureExe).find(
        (w) => String(w.hwnd) === String(normalizedHwnd)
      ) ||
      null

    const plan = resolveCompanionCapturePlan(winEntry, {
      ...options,
      hwnd: normalizedHwnd,
      foreground: useForeground,
      dpi: options.dpi ?? winEntry?.dpi ?? win?.dpi
    })

    if (options.settleAnimations === true) {
      await settleAnimations()
    }

    let result
    if (plan.captureMethod === 'copyFromScreen') {
      if (options.prepare !== false && plan.expectedWidth != null && plan.expectedHeight != null) {
        const prep = runCaptureClient(
          captureExe,
          ['--prepare-only', normalizedHwnd, child.pid, plan.expectedWidth, plan.expectedHeight],
          { foreground: useForeground }
        )
        if (prep.status !== 0) {
          throw new Error(
            `--prepare-only ${plan.expectedWidth}x${plan.expectedHeight} failed for HWND ${normalizedHwnd}: ${prep.stderr || prep.stdout}`
          )
        }
        winEntry =
          listWindows(child.pid, captureExe).find(
            (w) => String(w.hwnd) === String(normalizedHwnd)
          ) || winEntry
      }
      result = captureWindowCopyFromScreen({
        hwnd: normalizedHwnd,
        pid: child.pid,
        outPng: absPng,
        expectedWidth: plan.expectedWidth,
        expectedHeight: plan.expectedHeight,
        region: plan.region,
        clientOnly: plan.clientOnly,
        focus: plan.focus,
        settleMs: plan.settleMs
      })
    } else if (plan.captureMethod === 'ownedSurface') {
      if (options.prepare === true && plan.expectedWidth != null && plan.expectedHeight != null) {
        const prep = runCaptureClient(
          captureExe,
          ['--prepare-only', normalizedHwnd, child.pid, plan.expectedWidth, plan.expectedHeight],
          { foreground: useForeground }
        )
        if (prep.status !== 0) {
          throw new Error(
            `--prepare-only ${plan.expectedWidth}x${plan.expectedHeight} failed for HWND ${normalizedHwnd}: ${prep.stderr || prep.stdout}`
          )
        }
        winEntry =
          listWindows(child.pid, captureExe).find(
            (w) => String(w.hwnd) === String(normalizedHwnd)
          ) || winEntry
      }
      result = captureOwnedSurfaceToPng({
        captureExe,
        hwnd: normalizedHwnd,
        pid: child.pid,
        outPng: absPng
      })
    } else if (plan.expectedWidth != null && plan.expectedHeight != null) {
      result = captureHwndToPng({
        captureExe,
        hwnd: normalizedHwnd,
        pid: child.pid,
        outPng: absPng,
        width: plan.expectedWidth,
        height: plan.expectedHeight,
        prepare: options.prepare !== false
      })
    } else {
      result = captureOwnedSurfaceToPng({
        captureExe,
        hwnd: normalizedHwnd,
        pid: child.pid,
        outPng: absPng
      })
    }

    return validateCapturedWindowResult(
      {
        ...result,
        dpi: result?.dpi ?? winEntry?.dpi ?? null
      },
      plan
    )
  }

  const captureCompanionWindow = async (matcher, outPath, options = {}) => {
    findWindowHandleMatch([], matcher)
    if (typeof outPath !== 'string' || outPath.trim().length === 0) {
      throw new Error('captureCompanionWindow requires a non-empty outPath')
    }
    const timeoutMs = options.timeoutMs ?? 15000

    let ownCompanion = null
    const companion = options.companionTarget || null
    if (
      companion ||
      options.waitForSelector ||
      options.readyExpr ||
      options.waitForDomReady === true
    ) {
      let targetClient = companion
      if (!targetClient) {
        let cdpQuery =
          typeof options.urlQuerySubstring === 'string' &&
          options.urlQuerySubstring.trim().length > 0
            ? options.urlQuerySubstring
            : null
        if (!cdpQuery) {
          cdpQuery = await waitUntil(async () => {
            if (typeof matcher === 'string' && cdpPort) {
              try {
                const res = await fetch(`http://127.0.0.1:${cdpPort}/json`, {
                  signal: AbortSignal.timeout(4000)
                })
                if (res.ok) {
                  const pages = await res.json()
                  if (findCdpTargetByUrl(pages, matcher)) return matcher
                }
              } catch {}
            }
            const handles = await getAllWindowHandles()
            const matched = findWindowHandleMatch(handles, matcher, {
              requireVisible: false,
              requireBounds: false
            })
            return matched?.url ? matched.url : null
          }, 'Electron companion window URL for CDP connection', timeoutMs)
        }
        targetClient = await connectCompanionTarget(cdpQuery, timeoutMs)
        ownCompanion = targetClient
      }
      try {
        await targetClient.waitForReady(timeoutMs)
        if (options.waitForSelector) {
          await targetClient.waitForSelector(options.waitForSelector, timeoutMs)
        }
        if (options.readyExpr) {
          await targetClient.waitFor(options.readyExpr, timeoutMs)
        }
        await targetClient.settleAnimations()
      } finally {
        if (ownCompanion) {
          ownCompanion.close()
        }
      }
    }

    const captureExe = getCaptureExe()
    let winInfo = await waitForWindowHandle(matcher, timeoutMs, {
      requireVisible: options.requireVisible !== false,
      requireBounds: options.requireBounds !== false
    })
    let winEntry =
      listWindows(child.pid, captureExe).find(
        (w) => String(w.hwnd) === String(winInfo.hwnd)
      ) || null

    if (
      (options.bounds && typeof options.bounds === 'object') ||
      (options.setBounds === true && options.width != null && options.height != null)
    ) {
      const dpi = Number(winEntry?.dpi ?? options.dpi ?? win?.dpi ?? 96) || 96
      const scale = dpi / 96
      const nextBounds = options.bounds
        ? options.bounds
        : {
            width:
              options.logical === true
                ? Math.round(Number(options.width))
                : Math.round(Number(options.width) / scale),
            height:
              options.logical === true
                ? Math.round(Number(options.height))
                : Math.round(Number(options.height) / scale)
          }
      await setBrowserWindowBounds(winInfo.id, nextBounds)
      await sleep(120)
      winInfo = await waitForWindowHandle(matcher, timeoutMs, {
        requireVisible: options.requireVisible !== false,
        requireBounds: options.requireBounds !== false
      })
      winEntry =
        listWindows(child.pid, captureExe).find(
          (w) => String(w.hwnd) === String(winInfo.hwnd)
        ) || winEntry
    }

    const cap = await captureWindowByHwnd(winInfo.hwnd, outPath, {
      ...options,
      _winEntry: winEntry,
      logicalBounds: winInfo.bounds
    })

    return {
      ...cap,
      windowId: winInfo.id,
      title: winInfo.title,
      url: winInfo.url,
      logicalBounds: winInfo.bounds
    }
  }

  return {
    pid: child.pid,
    cdpPort,
    foreground,
    get hwnd() {
      return win?.hwnd
    },
    get win() {
      return win
    },
    child,
    userDataDir,
    logPath,
    mainCdp,
    cdp,
    refreshWindow,
    focusForeground,
    hotkey,
    scale: getScale,
    eval: evalRenderer,
    evalMain,
    getAllWindowHandles,
    waitForWindowHandle,
    setWindowBounds,
    connectCompanionTarget,
    waitFor,
    waitForSelector,
    settleAnimations,
    getBoundingRect,
    click,
    type,
    queryText,
    openMenu,
    closeMenu,
    navigatePage,
    openTool,
    closeTool,
    openSettingsSection,
    captureWindow,
    captureWindowByHwnd,
    captureCompanionWindow,
    close
  }
}
