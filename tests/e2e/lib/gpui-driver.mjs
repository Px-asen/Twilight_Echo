import { execFileSync, spawn, spawnSync } from 'node:child_process'
import {
  createWriteStream,
  existsSync,
  mkdirSync,
  readFileSync,
  rmSync,
  statSync
} from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { writeJsonNoBom } from './fixtures.mjs'
import { inspectPng } from './visual-parity.mjs'

const __dirname = dirname(fileURLToPath(import.meta.url))
export const REPO_ROOT = resolve(__dirname, '..', '..', '..')
export const VALID_BUILD_PROFILES = ['release', 'debug', 'auto']

const sleep = (ms) => new Promise((r) => setTimeout(r, ms))

export function isForegroundMode(opts = {}) {
  if (typeof opts.foreground === 'boolean') return opts.foreground
  return process.env.TWILIGHT_E2E_FOREGROUND === '1'
}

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

function cleanLaunchEnv(extra = {}) {
  const env = { ...process.env, ...extra }
  delete env.ELECTRON_RUN_AS_NODE
  delete env.ELECTRON_RENDERER_URL
  return env
}

export function resolveGpuiBinaries(opts = {}) {
  const repoRoot = resolve(opts.repoRoot || REPO_ROOT)
  const buildProfile = String(
    opts.buildProfile || process.env.TWILIGHT_E2E_BUILD_PROFILE || 'auto'
  )
    .trim()
    .toLowerCase()
  if (!VALID_BUILD_PROFILES.includes(buildProfile)) {
    throw new Error(
      `Invalid buildProfile "${buildProfile}" (expected release | debug | auto)`
    )
  }

  const releaseGpui = join(repoRoot, 'target', 'release', 'twilight-echo-gpui.exe')
  const debugGpui = join(repoRoot, 'target', 'debug', 'twilight-echo-gpui.exe')
  const orderedGpui =
    buildProfile === 'debug' ? [debugGpui, releaseGpui] : [releaseGpui, debugGpui]

  const gpuiCandidates = orderedGpui.filter(
    (p) => existsSync(p) && existsSync(join(dirname(p), 'twilight-audio-engine.dll'))
  )
  const fallbackGpui = orderedGpui.find((p) => existsSync(p)) || orderedGpui[0]

  const gpuiExe = resolve(
    opts.gpuiExe ||
      process.env.TWILIGHT_GPUI_EXECUTABLE ||
      gpuiCandidates[0] ||
      fallbackGpui
  )
  if (!existsSync(gpuiExe)) {
    throw new Error(
      `twilight-echo-gpui.exe not found at ${gpuiExe}. Build with: cargo build -p twilight-app`
    )
  }

  const binDir = dirname(gpuiExe)
  const audioDll = join(binDir, 'twilight-audio-engine.dll')
  if (!existsSync(audioDll)) {
    throw new Error(
      `Co-located twilight-audio-engine.dll missing next to ${gpuiExe} (expected ${audioDll})`
    )
  }

  const colocatedServer = join(binDir, 'twilight-server.exe')
  const releaseServer = join(repoRoot, 'target', 'release', 'twilight-server.exe')
  const debugServer = join(repoRoot, 'target', 'debug', 'twilight-server.exe')
  const orderedServers =
    buildProfile === 'debug'
      ? [debugServer, colocatedServer, releaseServer]
      : [releaseServer, colocatedServer, debugServer]
  const serverCandidates = [...new Set(orderedServers.map((p) => resolve(p)))].filter((p) =>
    existsSync(p)
  )
  const serverExe = resolve(
    opts.serverExe ||
      process.env.TWILIGHT_SERVER_EXECUTABLE ||
      serverCandidates[0] ||
      colocatedServer
  )

  const debugCapture = join(repoRoot, 'target', 'debug', 'examples', 'capture_client.exe')
  const releaseCapture = join(repoRoot, 'target', 'release', 'examples', 'capture_client.exe')
  const orderedCapture =
    buildProfile === 'debug' ? [debugCapture, releaseCapture] : [releaseCapture, debugCapture]
  const captureCandidates = orderedCapture.filter((p) => existsSync(p))
  const captureExe = resolve(
    opts.captureExe ||
      process.env.TWILIGHT_CAPTURE_EXECUTABLE ||
      captureCandidates[0] ||
      debugCapture
  )
  if (!existsSync(captureExe)) {
    throw new Error(
      `capture_client.exe not found at ${captureExe}. Build with: cargo build -p twilight-app --example capture_client`
    )
  }

  return {
    repoRoot,
    buildProfile,
    binDir,
    gpuiExe,
    serverExe,
    captureExe,
    audioDll
  }
}

const INTRUSIVE_CAPTURE_FLAGS = new Set([
  '--click',
  '--right-click',
  '--hover',
  '--hotkey',
  '--expose-pointer-target',
  '--restore-pointer-target'
])

export function ensureSilentVolumeInSettings(settingsPath, options = {}) {
  const enforceSilent = options.allowAudio !== true
  const enforceBridge =
    options.allowHardwareAudio !== true && options.preserveAudioOutput !== true
  if (!enforceSilent && !enforceBridge) return

  if (!existsSync(settingsPath)) {
    if (!options.legacyProfileDir && options.preserveMissingSettings !== true) {
      const initial = {}
      if (enforceSilent) initial.softwareVolume = 0
      if (enforceBridge) {
        initial.audioOutput = 'bridge-pcm'
        initial.audioDevice = '48000/2'
      }
      writeJsonNoBom(settingsPath, initial)
    }
    return
  }
  try {
    const raw = readFileSync(settingsPath, 'utf8')
    const parsed = JSON.parse(raw)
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
        writeJsonNoBom(settingsPath, parsed)
      }
    }
  } catch {
    // Leave intentionally corrupt or non-JSON settings files untouched for negative-path tests
  }
}

export function runCaptureClient(captureExe, args, opts = {}) {
  const stringArgs = args.map(String)
  const foreground = isForegroundMode(opts)
  if (!foreground) {
    for (const flag of stringArgs) {
      if (INTRUSIVE_CAPTURE_FLAGS.has(flag)) {
        throw new Error(
          `Refusing intrusive capture_client flag "${flag}" (uses SetCursorPos/SetForegroundWindow/SendInput/TopMost)`
        )
      }
    }
  }
  const extraEnv = { ...(opts.env || {}) }
  if (!foreground && extraEnv.TWILIGHT_CAPTURE_KEEP_POINTER === undefined) {
    extraEnv.TWILIGHT_CAPTURE_KEEP_POINTER = '1'
  }
  const env = cleanLaunchEnv(extraEnv)
  const res = spawnSync(captureExe, stringArgs, {
    encoding: 'utf8',
    windowsHide: true,
    timeout: opts.timeoutMs ?? 20000,
    env
  })
  return {
    status: res.status ?? (res.error ? 1 : 0),
    stdout: res.stdout || '',
    stderr: res.stderr || '',
    error: res.error || null
  }
}

const WIN32_PS_PREAMBLE = `
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$win32Code = @"
using System;
using System.Runtime.InteropServices;

public static class TwilightE2EWin32 {
  public const int SW_RESTORE = 9;
  public const uint SWP_NOSIZE = 0x0001;
  public const uint SWP_NOMOVE = 0x0002;
  public const uint SWP_NOACTIVATE = 0x0010;
  public const uint SWP_SHOWWINDOW = 0x0040;
  public const int DWMWA_EXTENDED_FRAME_BOUNDS = 9;
  public const uint INPUT_KEYBOARD = 1;
  public const uint KEYEVENTF_EXTENDEDKEY = 0x0001;
  public const uint KEYEVENTF_KEYUP = 0x0002;

  [StructLayout(LayoutKind.Sequential)]
  public struct RECT {
    public int Left;
    public int Top;
    public int Right;
    public int Bottom;
  }

  [StructLayout(LayoutKind.Sequential)]
  public struct POINT {
    public int X;
    public int Y;
  }

  [StructLayout(LayoutKind.Sequential)]
  public struct MOUSEINPUT {
    public int dx;
    public int dy;
    public uint mouseData;
    public uint dwFlags;
    public uint time;
    public IntPtr dwExtraInfo;
  }

  [StructLayout(LayoutKind.Sequential)]
  public struct KEYBDINPUT {
    public ushort wVk;
    public ushort wScan;
    public uint dwFlags;
    public uint time;
    public IntPtr dwExtraInfo;
  }

  [StructLayout(LayoutKind.Sequential)]
  public struct HARDWAREINPUT {
    public uint uMsg;
    public ushort wParamL;
    public ushort wParamR;
  }

  [StructLayout(LayoutKind.Explicit)]
  public struct INPUT_UNION {
    [FieldOffset(0)] public MOUSEINPUT mi;
    [FieldOffset(0)] public KEYBDINPUT ki;
    [FieldOffset(0)] public HARDWAREINPUT hi;
  }

  [StructLayout(LayoutKind.Sequential)]
  public struct INPUT {
    public uint type;
    public INPUT_UNION U;
  }

  [DllImport("user32.dll")]
  public static extern bool SetProcessDpiAwarenessContext(IntPtr value);

  [DllImport("user32.dll")]
  public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);

  [DllImport("user32.dll")]
  public static extern bool SetForegroundWindow(IntPtr hWnd);

  [DllImport("user32.dll")]
  public static extern IntPtr GetForegroundWindow();

  [DllImport("user32.dll")]
  public static extern bool IsIconic(IntPtr hWnd);

  [DllImport("user32.dll")]
  public static extern bool SetWindowPos(IntPtr hWnd, IntPtr hWndInsertAfter, int X, int Y, int cx, int cy, uint uFlags);

  [DllImport("user32.dll")]
  public static extern bool GetWindowRect(IntPtr hWnd, out RECT lpRect);

  [DllImport("user32.dll")]
  public static extern bool GetClientRect(IntPtr hWnd, out RECT lpRect);

  [DllImport("user32.dll")]
  public static extern bool ClientToScreen(IntPtr hWnd, ref POINT lpPoint);

  [DllImport("user32.dll")]
  public static extern uint GetDpiForWindow(IntPtr hWnd);

  [DllImport("user32.dll")]
  public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint lpdwProcessId);

  [DllImport("kernel32.dll")]
  public static extern uint GetCurrentThreadId();

  [DllImport("user32.dll")]
  public static extern bool AttachThreadInput(uint idAttach, uint idAttachTo, bool fAttach);

  [DllImport("dwmapi.dll")]
  public static extern int DwmGetWindowAttribute(IntPtr hwnd, int dwAttribute, out RECT pvAttribute, int cbAttribute);

  [DllImport("user32.dll", SetLastError = true)]
  public static extern uint SendInput(uint nInputs, INPUT[] pInputs, int cbSize);

  public static void FocusWindow(IntPtr hwnd) {
    try { SetProcessDpiAwarenessContext(new IntPtr(-4)); } catch {}
    if (IsIconic(hwnd)) {
      ShowWindow(hwnd, SW_RESTORE);
    } else {
      ShowWindow(hwnd, SW_RESTORE);
    }
    SetWindowPos(hwnd, IntPtr.Zero, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW);
    SetForegroundWindow(hwnd);
    if (GetForegroundWindow() != hwnd) {
      IntPtr fg = GetForegroundWindow();
      uint fgPid = 0;
      uint fgTid = fg != IntPtr.Zero ? GetWindowThreadProcessId(fg, out fgPid) : 0;
      uint curTid = GetCurrentThreadId();
      bool attached = false;
      if (fgTid != 0 && fgTid != curTid) {
        attached = AttachThreadInput(curTid, fgTid, true);
      }
      try {
        SetWindowPos(hwnd, new IntPtr(-1), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW);
        SetWindowPos(hwnd, new IntPtr(-2), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW);
        SetForegroundWindow(hwnd);
        SetWindowPos(hwnd, IntPtr.Zero, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW);
      } finally {
        if (attached) {
          AttachThreadInput(curTid, fgTid, false);
        }
      }
    }
  }
}
"@
Add-Type -TypeDefinition $win32Code -Language CSharp
try { [TwilightE2EWin32]::SetProcessDpiAwarenessContext([IntPtr]::new(-4)) | Out-Null } catch {}
`

function runWin32PowerShell(bodyScript, envVars = {}, timeoutMs = 20000) {
  if (process.platform !== 'win32') {
    throw new Error('Win32 foreground/capture helper requires Windows')
  }
  const fullScript = `${WIN32_PS_PREAMBLE}\n${bodyScript}`
  const encoded = Buffer.from(fullScript, 'utf16le').toString('base64')
  const res = spawnSync(
    'powershell.exe',
    ['-NoProfile', '-NonInteractive', '-EncodedCommand', encoded],
    {
      encoding: 'utf8',
      windowsHide: true,
      timeout: timeoutMs,
      env: cleanLaunchEnv(envVars)
    }
  )
  if (res.status !== 0) {
    throw new Error(
      `Win32 PowerShell helper failed (exit ${res.status}): ${res.stderr || res.stdout || res.error?.message || ''}`
    )
  }
  return (res.stdout || '').trim()
}

export function focusWindowForeground(hwnd) {
  if (!hwnd) {
    throw new Error('focusWindowForeground requires a valid HWND')
  }
  const stdout = runWin32PowerShell(
    `
$hwnd = [IntPtr]::new([Int64]$env:TWILIGHT_WIN32_HWND)
[TwilightE2EWin32]::FocusWindow($hwnd)
Start-Sleep -Milliseconds 80
$fg = [TwilightE2EWin32]::GetForegroundWindow()
$dpi = [TwilightE2EWin32]::GetDpiForWindow($hwnd)
$rect = New-Object TwilightE2EWin32+RECT
[void][TwilightE2EWin32]::GetClientRect($hwnd, [ref]$rect)
[pscustomobject]@{
  hwnd = $hwnd.ToInt64().ToString()
  foregroundHwnd = $fg.ToInt64().ToString()
  isForeground = ($fg -eq $hwnd)
  dpi = [int]$dpi
  clientWidth = ($rect.Right - $rect.Left)
  clientHeight = ($rect.Bottom - $rect.Top)
} | ConvertTo-Json -Compress
`,
    { TWILIGHT_WIN32_HWND: String(hwnd) }
  )
  return stdout ? JSON.parse(stdout) : null
}

export function captureWindowCopyFromScreen({
  hwnd,
  pid = null,
  outPng,
  expectedWidth = null,
  expectedHeight = null,
  region = 'client',
  clientOnly = true,
  focus = true,
  settleMs = 150
}) {
  if (!hwnd) {
    throw new Error('captureWindowCopyFromScreen requires a valid HWND')
  }
  const absPng = resolve(outPng)
  mkdirSync(dirname(absPng), { recursive: true })
  rmSync(absPng, { force: true })

  const effectiveRegion = region !== 'client' ? region : clientOnly ? 'client' : 'extendedFrame'
  const stdout = runWin32PowerShell(
    `
$hwnd = [IntPtr]::new([Int64]$env:TWILIGHT_WIN32_HWND)
$expectedPid = 0
[void][UInt32]::TryParse($env:TWILIGHT_WIN32_PID, [ref]$expectedPid)
if ($expectedPid -gt 0) {
  $actualPid = [UInt32]0
  [void][TwilightE2EWin32]::GetWindowThreadProcessId($hwnd, [ref]$actualPid)
  if ($actualPid -ne $expectedPid) {
    throw "PID mismatch for HWND $($hwnd.ToInt64()): expected $expectedPid, got $actualPid"
  }
}
if ($env:TWILIGHT_WIN32_FOCUS -eq '1') {
  [TwilightE2EWin32]::FocusWindow($hwnd)
} else {
  [TwilightE2EWin32]::SetWindowPos($hwnd, [IntPtr]::Zero, 0, 0, 0, 0, [TwilightE2EWin32]::SWP_NOMOVE -bor [TwilightE2EWin32]::SWP_NOSIZE -bor [TwilightE2EWin32]::SWP_SHOWWINDOW -bor [TwilightE2EWin32]::SWP_NOACTIVATE) | Out-Null
}
$waitMs = [int]$env:TWILIGHT_WIN32_SETTLE_MS
if ($waitMs -gt 0) { Start-Sleep -Milliseconds $waitMs }

$regionMode = $env:TWILIGHT_WIN32_REGION
$srcX = 0; $srcY = 0; $w = 0; $h = 0
if ($regionMode -eq 'client') {
  $crect = New-Object TwilightE2EWin32+RECT
  if (-not [TwilightE2EWin32]::GetClientRect($hwnd, [ref]$crect)) { throw "GetClientRect failed" }
  $pt = New-Object TwilightE2EWin32+POINT
  $pt.X = $crect.Left; $pt.Y = $crect.Top
  if (-not [TwilightE2EWin32]::ClientToScreen($hwnd, [ref]$pt)) { throw "ClientToScreen failed" }
  $srcX = $pt.X; $srcY = $pt.Y
  $w = $crect.Right - $crect.Left
  $h = $crect.Bottom - $crect.Top
} elseif ($regionMode -eq 'extendedFrame') {
  $rect = New-Object TwilightE2EWin32+RECT
  $hr = [TwilightE2EWin32]::DwmGetWindowAttribute($hwnd, [TwilightE2EWin32]::DWMWA_EXTENDED_FRAME_BOUNDS, [ref]$rect, [System.Runtime.InteropServices.Marshal]::SizeOf([type]([TwilightE2EWin32].GetNestedType('RECT'))))
  if ($hr -ne 0) {
    if (-not [TwilightE2EWin32]::GetWindowRect($hwnd, [ref]$rect)) { throw "GetWindowRect failed" }
  }
  $srcX = $rect.Left; $srcY = $rect.Top
  $w = $rect.Right - $rect.Left
  $h = $rect.Bottom - $rect.Top
} else {
  $rect = New-Object TwilightE2EWin32+RECT
  if (-not [TwilightE2EWin32]::GetWindowRect($hwnd, [ref]$rect)) { throw "GetWindowRect failed" }
  $srcX = $rect.Left; $srcY = $rect.Top
  $w = $rect.Right - $rect.Left
  $h = $rect.Bottom - $rect.Top
}
if ($w -le 0 -or $h -le 0) { throw "Invalid capture bounds: $($w)x$($h)" }

$bmp = New-Object System.Drawing.Bitmap($w, $h, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
$g = [System.Drawing.Graphics]::FromImage($bmp)
try {
  $g.CopyFromScreen($srcX, $srcY, 0, 0, (New-Object System.Drawing.Size($w, $h)), [System.Drawing.CopyPixelOperation]::SourceCopy)
  $bmp.Save($env:TWILIGHT_WIN32_OUT_PNG, [System.Drawing.Imaging.ImageFormat]::Png)
} finally {
  $g.Dispose()
  $bmp.Dispose()
}
$dpi = [TwilightE2EWin32]::GetDpiForWindow($hwnd)
[pscustomobject]@{
  pid = [int]$expectedPid
  hwnd = $hwnd.ToInt64().ToString()
  x = $srcX
  y = $srcY
  width = $w
  height = $h
  dpi = [int]$dpi
  backend = "CopyFromScreen-$regionMode"
} | ConvertTo-Json -Compress
`,
    {
      TWILIGHT_WIN32_HWND: String(hwnd),
      TWILIGHT_WIN32_PID: pid ? String(pid) : '0',
      TWILIGHT_WIN32_OUT_PNG: absPng,
      TWILIGHT_WIN32_REGION: effectiveRegion,
      TWILIGHT_WIN32_FOCUS: focus ? '1' : '0',
      TWILIGHT_WIN32_SETTLE_MS: String(Math.max(0, Number(settleMs) || 0))
    },
    25000
  )

  const parsed = stdout ? JSON.parse(stdout) : {}
  const info = inspectPng(absPng)
  if (expectedWidth != null && info.width !== Number(expectedWidth)) {
    throw new Error(
      `CopyFromScreen PNG width mismatch for ${absPng}: expected ${expectedWidth}, got ${info.width}`
    )
  }
  if (expectedHeight != null && info.height !== Number(expectedHeight)) {
    throw new Error(
      `CopyFromScreen PNG height mismatch for ${absPng}: expected ${expectedHeight}, got ${info.height}`
    )
  }
  if (info.isBlankBlack) {
    throw new Error(`CopyFromScreen PNG is blank/all-black: ${absPng}`)
  }
  return {
    ...parsed,
    width: info.width,
    height: info.height,
    pngPath: absPng
  }
}

const VK_MODIFIER_MAP = {
  ctrl: { vk: 0x11, canonical: 'Ctrl' },
  control: { vk: 0x11, canonical: 'Ctrl' },
  commandorcontrol: { vk: 0x11, canonical: 'Ctrl' },
  shift: { vk: 0x10, canonical: 'Shift' },
  alt: { vk: 0x12, canonical: 'Alt' },
  menu: { vk: 0x12, canonical: 'Alt' },
  win: { vk: 0x5b, canonical: 'Win', extended: true },
  lwin: { vk: 0x5b, canonical: 'Win', extended: true },
  meta: { vk: 0x5b, canonical: 'Win', extended: true },
  super: { vk: 0x5b, canonical: 'Win', extended: true }
}

const VK_KEY_MAP = {
  space: { vk: 0x20, canonical: 'Space', extended: false },
  esc: { vk: 0x1b, canonical: 'Esc', extended: false },
  escape: { vk: 0x1b, canonical: 'Esc', extended: false },
  enter: { vk: 0x0d, canonical: 'Enter', extended: false },
  return: { vk: 0x0d, canonical: 'Enter', extended: false },
  tab: { vk: 0x09, canonical: 'Tab', extended: false },
  backspace: { vk: 0x08, canonical: 'Backspace', extended: false },
  delete: { vk: 0x2e, canonical: 'Delete', extended: true },
  del: { vk: 0x2e, canonical: 'Delete', extended: true },
  insert: { vk: 0x2d, canonical: 'Insert', extended: true },
  ins: { vk: 0x2d, canonical: 'Insert', extended: true },
  home: { vk: 0x24, canonical: 'Home', extended: true },
  end: { vk: 0x23, canonical: 'End', extended: true },
  pageup: { vk: 0x21, canonical: 'PageUp', extended: true },
  pgup: { vk: 0x21, canonical: 'PageUp', extended: true },
  pagedown: { vk: 0x22, canonical: 'PageDown', extended: true },
  pgdn: { vk: 0x22, canonical: 'PageDown', extended: true },
  left: { vk: 0x25, canonical: 'Left', extended: true },
  up: { vk: 0x26, canonical: 'Up', extended: true },
  right: { vk: 0x27, canonical: 'Right', extended: true },
  down: { vk: 0x28, canonical: 'Down', extended: true },
  mediaplaypause: { vk: 0xb3, canonical: 'MediaPlayPause', extended: true },
  medianexttrack: { vk: 0xb0, canonical: 'MediaNextTrack', extended: true },
  medianext: { vk: 0xb0, canonical: 'MediaNextTrack', extended: true },
  mediaprevioustrack: { vk: 0xb1, canonical: 'MediaPreviousTrack', extended: true },
  mediaprev: { vk: 0xb1, canonical: 'MediaPreviousTrack', extended: true },
  mediastop: { vk: 0xb2, canonical: 'MediaStop', extended: true },
  volumeup: { vk: 0xaf, canonical: 'VolumeUp', extended: true },
  volumedown: { vk: 0xae, canonical: 'VolumeDown', extended: true },
  volumemute: { vk: 0xad, canonical: 'VolumeMute', extended: true },
  printscreen: { vk: 0x2c, canonical: 'PrintScreen', extended: true },
  minus: { vk: 0xbd, canonical: 'Minus', extended: false },
  '-': { vk: 0xbd, canonical: 'Minus', extended: false },
  equal: { vk: 0xbb, canonical: 'Equal', extended: false },
  plus: { vk: 0xbb, canonical: 'Equal', extended: false },
  '=': { vk: 0xbb, canonical: 'Equal', extended: false },
  comma: { vk: 0xbc, canonical: 'Comma', extended: false },
  ',': { vk: 0xbc, canonical: 'Comma', extended: false },
  period: { vk: 0xbe, canonical: 'Period', extended: false },
  '.': { vk: 0xbe, canonical: 'Period', extended: false },
  slash: { vk: 0xbf, canonical: 'Slash', extended: false },
  '/': { vk: 0xbf, canonical: 'Slash', extended: false }
}

const CAPTURE_CLIENT_HOTKEY_TOKENS = new Set([
  'Ctrl',
  'Shift',
  'Alt',
  'E',
  'K',
  'Backspace',
  'MediaPlayPause'
])

export function parseHotkeyCombo(combo) {
  const raw = String(combo || '').trim()
  if (!raw) {
    throw new Error('Hotkey combo must be a non-empty string')
  }
  const parts = raw
    .split('+')
    .map((p) => p.trim())
    .filter(Boolean)
  if (parts.length === 0) {
    throw new Error(`Invalid hotkey combo "${combo}"`)
  }
  const keys = []
  for (const part of parts) {
    const lower = part.toLowerCase()
    if (VK_MODIFIER_MAP[lower]) {
      const m = VK_MODIFIER_MAP[lower]
      keys.push({ vk: m.vk, extended: Boolean(m.extended), token: m.canonical, isModifier: true })
    } else if (VK_KEY_MAP[lower]) {
      const k = VK_KEY_MAP[lower]
      keys.push({ vk: k.vk, extended: k.extended, token: k.canonical, isModifier: false })
    } else if (/^[a-z]$/i.test(part)) {
      const upper = part.toUpperCase()
      keys.push({ vk: upper.charCodeAt(0), extended: false, token: upper, isModifier: false })
    } else if (/^[0-9]$/.test(part)) {
      keys.push({ vk: part.charCodeAt(0), extended: false, token: part, isModifier: false })
    } else if (/^f([1-9]|1[0-2])$/i.test(part)) {
      const fn = Number(part.slice(1))
      keys.push({ vk: 0x70 + (fn - 1), extended: false, token: `F${fn}`, isModifier: false })
    } else {
      throw new Error(`Unsupported hotkey token "${part}" in combo "${combo}"`)
    }
  }
  const normalized = keys.map((k) => k.token).join('+')
  const isCaptureClientSupported =
    keys.every((k) => CAPTURE_CLIENT_HOTKEY_TOKENS.has(k.token)) &&
    keys.some((k) => !k.isModifier)
  return { normalized, keys, isCaptureClientSupported }
}

export function sendForegroundHotkey(hwnd, combo, opts = {}) {
  const parsed = parseHotkeyCombo(combo)
  if (!hwnd && opts.requireHwnd !== false) {
    throw new Error(`sendForegroundHotkey(${combo}) requires a valid HWND`)
  }
  const events = []
  for (const k of parsed.keys) {
    events.push({ vk: k.vk, flags: k.extended ? 1 : 0 })
  }
  for (let i = parsed.keys.length - 1; i >= 0; i -= 1) {
    const k = parsed.keys[i]
    events.push({ vk: k.vk, flags: 2 | (k.extended ? 1 : 0) })
  }
  const spec = events.map((e) => `${e.vk}:${e.flags}`).join(',')
  runWin32PowerShell(
    `
$hwnd = [IntPtr]::new([Int64]$env:TWILIGHT_WIN32_HWND)
if ($hwnd -ne [IntPtr]::Zero -and $env:TWILIGHT_WIN32_FOCUS -eq '1') {
  [TwilightE2EWin32]::FocusWindow($hwnd)
  Start-Sleep -Milliseconds 60
}
$pairs = $env:TWILIGHT_WIN32_KEYS -split ','
$inputs = New-Object TwilightE2EWin32+INPUT[] $pairs.Count
for ($i = 0; $i -lt $pairs.Count; $i++) {
  $parts = $pairs[$i] -split ':'
  $vk = [uint16]$parts[0]
  $fl = [uint32]$parts[1]
  $inp = New-Object TwilightE2EWin32+INPUT
  $inp.type = [TwilightE2EWin32]::INPUT_KEYBOARD
  $inp.U.ki.wVk = $vk
  $inp.U.ki.dwFlags = $fl
  $inputs[$i] = $inp
}
$sent = [TwilightE2EWin32]::SendInput([uint32]$inputs.Length, $inputs, [System.Runtime.InteropServices.Marshal]::SizeOf([type]([TwilightE2EWin32].GetNestedType('INPUT'))))
if ($sent -ne $inputs.Length) {
  $err = [System.Runtime.InteropServices.Marshal]::GetLastWin32Error()
  throw "Win32 SendInput failed: sent $sent of $($inputs.Length) events (Win32Error=$err)"
}
`,
    {
      TWILIGHT_WIN32_HWND: hwnd ? String(hwnd) : '0',
      TWILIGHT_WIN32_FOCUS: opts.focus === false ? '0' : '1',
      TWILIGHT_WIN32_KEYS: spec
    }
  )
  return parsed
}

export function listWindows(pid, captureExe) {
  const exe = captureExe || resolveGpuiBinaries().captureExe
  const res = runCaptureClient(exe, ['--list', String(pid)])
  if (res.status !== 0) {
    throw new Error(
      `capture_client --list ${pid} failed (exit ${res.status}): ${res.stderr || res.error?.message || ''}`
    )
  }
  return JSON.parse(res.stdout || '[]')
}

export function pickMainWindow(windows) {
  const matches = windows.filter(
    (w) =>
      /^Twilight\s?Echo(?:\s+(?:GPUI|Nova))?$/i.test(String(w.title || '')) &&
      w.visible &&
      w.width > 500 &&
      w.height > 400
  )
  if (matches.length > 1) {
    throw new Error(`Ambiguous main application windows (${matches.length} matched)`)
  }
  return matches[0] || null
}

export async function findMainWindow(pid, opts = {}) {
  const captureExe = opts.captureExe || resolveGpuiBinaries().captureExe
  const timeoutMs = opts.timeoutMs ?? 30000
  const deadline = Date.now() + timeoutMs
  while (Date.now() < deadline) {
    if (opts.signal?.aborted) {
      throw createAbortError(opts.signal)
    }
    if (opts.child && opts.child.exitCode !== null) {
      throw new Error(`Application PID ${pid} exited prematurely with code ${opts.child.exitCode}`)
    }
    try {
      const windows = listWindows(pid, captureExe)
      const main = pickMainWindow(windows)
      if (main) return main
    } catch {
      // Window may not be created yet
    }
    await abortableSleep(150, opts.signal)
  }
  throw new Error(`Timed out waiting for main window of PID ${pid}`)
}

export function captureHwndToPng({
  captureExe,
  hwnd,
  pid,
  outPng,
  width,
  height,
  prepare = true
}) {
  const absPng = resolve(outPng)
  const expectedWidth = Number(width)
  const expectedHeight = Number(height)
  mkdirSync(dirname(absPng), { recursive: true })
  rmSync(absPng, { force: true })
  const args = [String(hwnd), String(pid), String(width), String(height), absPng]
  if (prepare) args.push('--prepare')

  const res = runCaptureClient(captureExe, args, { timeoutMs: 25000 })
  if (res.status === 0) {
    const parsed = JSON.parse(res.stdout.trim())
    const info = inspectPng(absPng)
    if (info.width !== expectedWidth || info.height !== expectedHeight) {
      throw new Error(
        `Captured PNG dimension mismatch for ${absPng}: expected ${expectedWidth}x${expectedHeight}, got ${info.width}x${info.height}`
      )
    }
    if (info.isBlankBlack) {
      throw new Error(`Captured PNG is blank/all-black: ${absPng}`)
    }
    return {
      ...parsed,
      pngPath: absPng,
      cursorQuerySkipped: false
    }
  }

  const stderr = res.stderr || ''
  const isCursorPosDenied =
    /GetCursorPos|Access is denied|拒绝访问|0x80070005|os error 5/i.test(stderr) &&
    !/PrintWindow|PID mismatch|geometry mismatch|window geometry changed|SetWindowPos|ShowWindow|outside|strict client capture|all-black/i.test(
      stderr
    )

  if (isCursorPosDenied && existsSync(absPng) && statSync(absPng).size > 64) {
    const info = inspectPng(absPng)
    if (info.width === expectedWidth && info.height === expectedHeight && !info.isBlankBlack) {
      return {
        pid: Number(pid),
        hwnd: String(hwnd),
        width: info.width,
        height: info.height,
        dpi: null,
        backend: 'PrintWindow-client-fullcontent',
        cursorQuerySkipped: true,
        pngPath: absPng
      }
    }
  }

  throw new Error(
    `capture_client failed (exit ${res.status}) for hwnd=${hwnd} pid=${pid} ${width}x${height}: stdout=${res.stdout} stderr=${stderr} err=${res.error?.message || ''}`
  )
}

export function captureOwnedSurfaceToPng({ captureExe, hwnd, pid, outPng }) {
  const absPng = resolve(outPng)
  mkdirSync(dirname(absPng), { recursive: true })
  rmSync(absPng, { force: true })
  const res = runCaptureClient(captureExe, ['--owned-surface', String(hwnd), String(pid), absPng])
  if (res.status !== 0) {
    throw new Error(
      `capture_client --owned-surface failed (exit ${res.status}): ${res.stderr || res.stdout}`
    )
  }
  const info = inspectPng(absPng)
  if (info.isBlankBlack) {
    throw new Error(`Owned-surface PNG is blank/all-black: ${absPng}`)
  }
  return {
    pid: Number(pid),
    hwnd: String(hwnd),
    width: info.width,
    height: info.height,
    pngPath: absPng
  }
}

export function killProcessTree(pid) {
  if (!pid) return
  try {
    execFileSync('taskkill', ['/PID', String(pid), '/T', '/F'], {
      stdio: 'ignore',
      windowsHide: true,
      timeout: 10000
    })
  } catch {
    // Process already exited
  }
}

export function isProcessAlive(pid) {
  if (!pid || !Number.isInteger(Number(pid)) || Number(pid) <= 0) return false
  try {
    process.kill(Number(pid), 0)
    return true
  } catch (err) {
    return err?.code === 'EPERM'
  }
}

export async function waitForChildExit(child, timeoutMs = 5000) {
  if (!child || child.exitCode !== null || child.signalCode !== null) {
    return true
  }
  return new Promise((resolveExit) => {
    let timer = null
    let settled = false
    const finish = (exited) => {
      if (settled) return
      settled = true
      if (timer) clearTimeout(timer)
      child.removeListener('exit', onExit)
      child.removeListener('error', onError)
      resolveExit(exited)
    }
    const onExit = () => finish(true)
    const onError = () => finish(child.exitCode !== null || child.signalCode !== null)
    child.once('exit', onExit)
    child.once('error', onError)
    timer = setTimeout(() => {
      finish(child.exitCode !== null || child.signalCode !== null)
    }, Math.max(0, Number(timeoutMs) || 0))
  })
}

export async function terminateChildProcess(child, opts = {}) {
  if (!child) return
  const pid = child.pid
  const killWaitMs = opts.killWaitMs ?? 5000
  const settleMs = opts.settleMs ?? 150
  const killFn = opts.killFn || killProcessTree

  if (child.exitCode === null && child.signalCode === null) {
    killFn(pid)
    await waitForChildExit(child, killWaitMs)
  }

  if (pid) {
    const osDeadline = Date.now() + killWaitMs
    let rekilled = false
    while (isProcessAlive(pid) && Date.now() < osDeadline) {
      if (!rekilled && osDeadline - Date.now() <= Math.floor(killWaitMs / 2)) {
        rekilled = true
        killFn(pid)
      }
      await sleep(100)
    }
    if (isProcessAlive(pid)) {
      throw new Error(`Timed out waiting for process PID ${pid} to terminate`)
    }
  }

  if (settleMs > 0) {
    await sleep(settleMs)
  }
}

export function pickElementRect(rects, opts = {}) {
  if (!Array.isArray(rects) || rects.length === 0) return null
  if (typeof opts.pickRect === 'function') {
    const picked = opts.pickRect(rects)
    return Array.isArray(picked) && picked[2] > 0 && picked[3] > 0 ? picked : null
  }
  if (opts.rectIndex != null) {
    const idx = Number(opts.rectIndex)
    if (!Number.isInteger(idx) || idx < 0 || idx >= rects.length) return null
    const picked = rects[idx]
    return Array.isArray(picked) && picked[2] > 0 && picked[3] > 0 ? picked : null
  }
  return rects.find((r) => Array.isArray(r) && r[2] > 0 && r[3] > 0) || null
}

export function rectsMatchWithinTolerance(a, b, tolerancePx = 2) {
  if (!Array.isArray(a) || !Array.isArray(b) || a.length < 4 || b.length < 4) {
    return false
  }
  const rawTol = tolerancePx == null ? 0 : Number(tolerancePx)
  const tol = Number.isFinite(rawTol) ? Math.max(0, rawTol) : 0
  return (
    Math.abs(a[0] - b[0]) <= tol &&
    Math.abs(a[1] - b[1]) <= tol &&
    Math.abs(a[2] - b[2]) <= tol &&
    Math.abs(a[3] - b[3]) <= tol
  )
}

export function isStaleTitleBarMenuRect(elementId, ui, rect) {
  return (
    elementId === 'tb-menu' &&
    ui?.tool == null &&
    !ui?.elements?.['tb-back'] &&
    !ui?.elements?.['tb-forward'] &&
    Array.isArray(rect) &&
    rect[0] >= 30
  )
}

export function createGpuiElementHelpers({
  readUi,
  waitUntil,
  logicalToPhysical,
  dispatchClick,
  dispatchRightClick,
  dispatchHover,
  dispatchScroll,
  signal = null,
  logPath = null
}) {
  const waitForElement = async (elementId, timeoutMs = 20000, opts = {}) => {
    const rawCount = opts.minStableCount == null ? 3 : Number(opts.minStableCount)
    const rawMs = opts.minStableMs == null ? 180 : Number(opts.minStableMs)
    const minStableCount = Number.isFinite(rawCount) ? Math.max(2, rawCount) : 3
    const minStableMs = Number.isFinite(rawMs) ? Math.max(0, rawMs) : 180
    let prior = null
    let stable = 0
    let firstMatchAt = 0
    return waitUntil(
      () => {
        const ui = readUi()
        const rect = pickElementRect(ui?.elements?.[elementId], opts)
        if (!rect || isStaleTitleBarMenuRect(elementId, ui, rect)) {
          prior = null
          stable = 0
          firstMatchAt = 0
          return null
        }
        const serialized = JSON.stringify(rect)
        const now = Date.now()
        if (serialized === prior) {
          stable += 1
        } else {
          prior = serialized
          stable = 1
          firstMatchAt = now
        }
        return stable >= minStableCount && now - firstMatchAt >= minStableMs ? rect : null
      },
      `stable element "${elementId}"`,
      timeoutMs
    )
  }

  const waitForSettledElement = async (elementId, timeoutMs = 20000, opts = {}) => {
    const rawReverifyMs = opts.reverifyMs == null ? 90 : Number(opts.reverifyMs)
    const rawShiftTol = opts.shiftTolerancePx == null ? 2 : Number(opts.shiftTolerancePx)
    const reverifyMs = Number.isFinite(rawReverifyMs) ? Math.max(0, rawReverifyMs) : 90
    const shiftTolerancePx = Number.isFinite(rawShiftTol) ? Math.max(0, rawShiftTol) : 2
    const deadline = Date.now() + timeoutMs
    while (true) {
      const remaining = deadline - Date.now()
      if (remaining <= 0) {
        const suffix = logPath ? `. See ${logPath}` : ''
        throw new Error(
          `Timed out after ${timeoutMs}ms waiting for settled element "${elementId}"${suffix}`
        )
      }
      const rect1 = await waitForElement(elementId, remaining, opts)
      if (reverifyMs <= 0) {
        return rect1
      }
      const sleepBudget = deadline - Date.now()
      if (sleepBudget <= 0) {
        const suffix = logPath ? `. See ${logPath}` : ''
        throw new Error(
          `Timed out after ${timeoutMs}ms waiting for settled element "${elementId}"${suffix}`
        )
      }
      await abortableSleep(Math.min(reverifyMs, sleepBudget), signal)
      const ui2 = readUi()
      const rect2 = pickElementRect(ui2?.elements?.[elementId], opts)
      if (
        rect2 &&
        !isStaleTitleBarMenuRect(elementId, ui2, rect2) &&
        rectsMatchWithinTolerance(rect1, rect2, shiftTolerancePx)
      ) {
        return rect2
      }
    }
  }

  const clickElement = async (elementId, timeoutMs = 20000, clickOpts = {}) => {
    const deadline = Date.now() + timeoutMs
    for (let attempt = 0; attempt < 2; attempt += 1) {
      const remaining = Math.max(1, deadline - Date.now())
      const rect = await waitForSettledElement(elementId, remaining, clickOpts)
      const pt = logicalToPhysical(rect[0] + rect[2] / 2, rect[1] + rect[3] / 2)
      const res = await dispatchClick(pt, clickOpts, elementId, attempt)
      if (res?.retry) {
        continue
      }
      return rect
    }
    return null
  }

  const rightClickElement = async (elementId, timeoutMs = 20000, clickOpts = {}) => {
    const rect = await waitForSettledElement(elementId, timeoutMs, clickOpts)
    const pt = logicalToPhysical(rect[0] + rect[2] / 2, rect[1] + rect[3] / 2)
    await dispatchRightClick(pt, clickOpts, elementId)
    return rect
  }

  const hoverElement = async (elementId, timeoutMs = 20000, hoverOpts = {}) => {
    const rect = await waitForSettledElement(elementId, timeoutMs, hoverOpts)
    const pt = logicalToPhysical(rect[0] + rect[2] / 2, rect[1] + rect[3] / 2)
    const res = await dispatchHover(pt, hoverOpts, elementId)
    return { rect, hover: res }
  }

  const scrollElement = async (elementId, delta, timeoutMs = 20000, scrollOpts = {}) => {
    const rect = await waitForElement(elementId, timeoutMs, scrollOpts)
    const pt = logicalToPhysical(rect[0] + rect[2] / 2, rect[1] + rect[3] / 2)
    await dispatchScroll(pt, delta, scrollOpts, elementId)
    return rect
  }

  return {
    waitForElement,
    waitForSettledElement,
    clickElement,
    rightClickElement,
    hoverElement,
    scrollElement
  }
}

export async function launchDesktop(options = {}) {
  const bins = resolveGpuiBinaries(options)
  const foreground = isForegroundMode(options)
  if (!options.profileDir) {
    throw new Error('launchDesktop requires options.profileDir')
  }
  const profileDir = resolve(options.profileDir)
  mkdirSync(join(profileDir, 'data'), { recursive: true })
  mkdirSync(join(profileDir, 'cache'), { recursive: true })
  ensureSilentVolumeInSettings(join(profileDir, 'data', 'settings.json'), options)

  const auditPath = resolve(options.auditPath || join(profileDir, 'audit.json'))
  const sessionPath = auditPath.replace(/\.json$/i, '.session.json')
  const logDir = resolve(options.logDir || join(profileDir, 'logs'))
  mkdirSync(logDir, { recursive: true })
  const logPath = join(logDir, `gpui-${Date.now()}.log`)

  const envExtra = {
    PATH: `${bins.binDir};${process.env.PATH || ''}`,
    TWILIGHT_GPUI_PROFILE: profileDir,
    TWILIGHT_GPUI_AUDIT_STATE: auditPath,
    ...(options.legacyProfileDir
      ? { TWILIGHT_GPUI_TEST_LEGACY_PROFILE: resolve(options.legacyProfileDir) }
      : {}),
    ...(options.visualDate ? { TWILIGHT_GPUI_VISUAL_DATE: String(options.visualDate) } : {}),
    ...(options.visualFrameSeconds != null
      ? { TWILIGHT_GPUI_VISUAL_FRAME_SECONDS: String(options.visualFrameSeconds) }
      : {}),
    ...(options.rustLog ? { RUST_LOG: String(options.rustLog) } : {}),
    ...(options.env || {})
  }
  if (!foreground && envExtra.TWILIGHT_CAPTURE_KEEP_POINTER === undefined) {
    envExtra.TWILIGHT_CAPTURE_KEEP_POINTER = '1'
  }
  const env = cleanLaunchEnv(envExtra)

  if (options.signal?.aborted) {
    throw createAbortError(options.signal)
  }

  const child = spawn(bins.gpuiExe, options.args || [], {
    cwd: bins.repoRoot,
    env,
    windowsHide: false,
    stdio: ['ignore', 'pipe', 'pipe']
  })

  const logStream = createWriteStream(logPath, { flags: 'a' })
  child.stdout?.pipe(logStream)
  child.stderr?.pipe(logStream)
  child.once('exit', () => {
    try {
      logStream.end()
    } catch {}
  })

  const snapshots = new Map()
  const readAuditFile = (filePath) => {
    try {
      if (!existsSync(filePath)) return snapshots.get(filePath) || null
      const parsed = JSON.parse(readFileSync(filePath, 'utf8'))
      if (parsed && parsed.pid === child.pid) {
        snapshots.set(filePath, parsed)
      }
    } catch {
      // Non-atomic write (especially audit.session.json) may race; return cached snapshot
    }
    const cached = snapshots.get(filePath)
    return cached?.pid === child.pid ? cached : null
  }

  const readUi = () => readAuditFile(auditPath)
  const readSession = () => readAuditFile(sessionPath)

  const waitUntil = async (fn, label, timeoutMs = 45000) => {
    const deadline = Date.now() + timeoutMs
    while (Date.now() < deadline) {
      if (options.signal?.aborted) {
        throw createAbortError(options.signal)
      }
      if (child.exitCode !== null) {
        throw new Error(
          `GPUI PID ${child.pid} exited (code ${child.exitCode}) while waiting for: ${label}. See ${logPath}`
        )
      }
      const value = await fn()
      if (value) return value
      await abortableSleep(100, options.signal)
    }
    throw new Error(`Timed out after ${timeoutMs}ms waiting for: ${label}. See ${logPath}`)
  }

  const verifyBridgePcm = async (opts = {}) => {
    const expectedRate = opts.expectedRate != null ? Number(opts.expectedRate) : null
    const matches = (sess) => {
      if (!sess?.native || sess.native.actualBackend !== 'bridge-pcm') return false
      if (expectedRate != null && Number.isFinite(expectedRate)) {
        return Number(sess.native.rate) === expectedRate
      }
      return true
    }
    const timeoutMs = Number(opts.timeoutMs ?? 0)
    if (timeoutMs > 0) {
      try {
        return await waitUntil(
          () => {
            const sess = readSession()
            return matches(sess) ? sess : null
          },
          expectedRate != null
            ? `bridge-pcm backend at ${expectedRate}Hz`
            : 'bridge-pcm backend',
          timeoutMs
        )
      } catch (err) {
        const latest = readSession()
        throw new Error(
          `Bridge PCM verification failed: actualBackend=${JSON.stringify(latest?.native?.actualBackend ?? null)}, rate=${JSON.stringify(latest?.native?.rate ?? null)}, error=${JSON.stringify(latest?.error ?? null)} (${err.message})`
        )
      }
    }
    const sess = readSession()
    if (!matches(sess)) {
      throw new Error(
        `Expected Bridge PCM actualBackend === "bridge-pcm"${expectedRate != null ? ` and rate === ${expectedRate}` : ''}, got actualBackend=${JSON.stringify(sess?.native?.actualBackend ?? null)}, rate=${JSON.stringify(sess?.native?.rate ?? null)}, sessionError=${JSON.stringify(sess?.error ?? null)}. See ${logPath}`
      )
    }
    return sess
  }

  let closePromise = null
  let win = null

  const close = () => {
    if (closePromise) return closePromise
    closePromise = (async () => {
      let usedGracefulClose = false
      if (child.exitCode === null && child.signalCode === null && win?.hwnd) {
        usedGracefulClose = true
        try {
          runCaptureClient(bins.captureExe, ['--close', win.hwnd, child.pid], { timeoutMs: 5000 })
        } catch {}
        await waitForChildExit(child, 8000)
      }
      const exitedGracefully =
        usedGracefulClose && (child.exitCode !== null || child.signalCode !== null)
      await terminateChildProcess(child, {
        killWaitMs: 6000,
        settleMs: exitedGracefully ? 100 : 200
      })
    })()
    return closePromise
  }

  if (typeof options.onSpawn === 'function') {
    options.onSpawn(close)
  }

  try {
    win = await findMainWindow(child.pid, {
      captureExe: bins.captureExe,
      timeoutMs: options.startupTimeoutMs ?? 45000,
      child,
      signal: options.signal
    })

    await waitUntil(
      () => {
        const ui = readUi()
        const sess = readSession()
        if (!ui || ui.pid !== child.pid) return false
        if (!sess || sess.pid !== child.pid) return false
        if (!options.skipReadyWait && sess.ready !== true) return false
        return { ui, sess }
      },
      'GPUI audit & session ready',
      options.startupTimeoutMs ?? 45000
    )

    if (options.verifyBridgePcm === true) {
      await verifyBridgePcm({
        expectedRate: options.expectedBridgeRate,
        timeoutMs: options.verifyBridgePcmTimeoutMs ?? 5000
      })
    }

    if (options.viewport) {
      if (options.signal?.aborted) {
        throw createAbortError(options.signal)
      }
      const logical = options.viewport.logical !== false
      const scale = win.dpi ? win.dpi / 96 : 1
      const physW = logical ? Math.round(options.viewport.width * scale) : options.viewport.width
      const physH = logical ? Math.round(options.viewport.height * scale) : options.viewport.height
      const prep = runCaptureClient(bins.captureExe, [
        '--prepare-only',
        win.hwnd,
        child.pid,
        physW,
        physH
      ])
      if (prep.status !== 0) {
        throw new Error(`--prepare-only ${physW}x${physH} failed: ${prep.stderr || prep.stdout}`)
      }
      win = await findMainWindow(child.pid, {
        captureExe: bins.captureExe,
        child,
        signal: options.signal
      })
    }

    if (foreground && win?.hwnd) {
      focusWindowForeground(win.hwnd)
      win =
        pickMainWindow(listWindows(child.pid, bins.captureExe)) ||
        win
    }
  } catch (err) {
    await close()
    throw err
  }

  const refreshWindow = () => {
    const main = pickMainWindow(listWindows(child.pid, bins.captureExe))
    if (main) win = main
    return win
  }

  const focusForeground = () => {
    refreshWindow()
    if (!win?.hwnd) {
      throw new Error(`Main window HWND unavailable for PID ${child.pid}`)
    }
    const info = focusWindowForeground(win.hwnd)
    refreshWindow()
    return info
  }

  const getScale = () => {
    if (win?.dpi && win.dpi > 0) return win.dpi / 96
    const ui = readUi()
    if (ui?.width && win?.width) return win.width / ui.width
    return 1
  }

  const logicalToPhysical = (x, y) => {
    const scale = getScale()
    return {
      x: Math.round(x * scale),
      y: Math.round(y * scale),
      scale
    }
  }

  const callInput = (args, label, inputOpts = {}) => {
    const res = runCaptureClient(bins.captureExe, args, {
      foreground: inputOpts.foreground ?? foreground,
      ...inputOpts
    })
    if (res.status !== 0) {
      throw new Error(`${label} failed (exit ${res.status}): ${res.stderr || res.stdout}`)
    }
    return res.stdout
  }

  const click = async (physX, physY, clickOpts = {}) => {
    refreshWindow()
    const useForeground = clickOpts.foreground ?? foreground
    const x = Math.max(0, Math.min(win.width - 1, Math.round(physX)))
    const y = Math.max(0, Math.min(win.height - 1, Math.round(physY)))
    const flag = useForeground && !clickOpts.clientOnly ? '--click' : '--client-click'
    if (flag === '--click') {
      focusForeground()
    }
    callInput([flag, win.hwnd, child.pid, x, y], `${flag} (${x},${y})`, {
      foreground: useForeground
    })
    await sleep(120)
  }

  const clickLogical = async (logX, logY, clickOpts = {}) => {
    const pt = logicalToPhysical(logX, logY)
    await click(pt.x, pt.y, clickOpts)
  }

  const rightClick = async (physX, physY, clickOpts = {}) => {
    refreshWindow()
    const useForeground = clickOpts.foreground ?? foreground
    const x = Math.max(0, Math.min(win.width - 1, Math.round(physX)))
    const y = Math.max(0, Math.min(win.height - 1, Math.round(physY)))
    const flag =
      useForeground && !clickOpts.clientOnly ? '--right-click' : '--client-right-click'
    if (flag === '--right-click') {
      focusForeground()
    }
    callInput([flag, win.hwnd, child.pid, x, y], `${flag} (${x},${y})`, {
      foreground: useForeground
    })
    await sleep(120)
  }

  const hover = async (physX, physY, hoverOpts = {}) => {
    refreshWindow()
    const useForeground = hoverOpts.foreground ?? foreground
    if (!useForeground) {
      throw new Error('hover() requires foreground: true (--hover moves the OS cursor)')
    }
    focusForeground()
    const x = Math.max(0, Math.min(win.width - 1, Math.round(physX)))
    const y = Math.max(0, Math.min(win.height - 1, Math.round(physY)))
    const out = callInput(['--hover', win.hwnd, child.pid, x, y], `--hover (${x},${y})`, {
      foreground: true
    })
    await sleep(100)
    return out ? JSON.parse(out) : null
  }

  const drag = async (x1, y1, x2, y2, mode = 'client') => {
    const flag = mode === 'screen' ? '--screen-drag' : '--client-drag'
    callInput(
      [flag, win.hwnd, child.pid, Math.round(x1), Math.round(y1), Math.round(x2), Math.round(y2)],
      `${flag}`
    )
    await sleep(140)
  }

  const dragLogical = async (x1, y1, x2, y2, mode = 'client') => {
    const p1 = logicalToPhysical(x1, y1)
    const p2 = logicalToPhysical(x2, y2)
    await drag(p1.x, p1.y, p2.x, p2.y, mode)
  }

  const scroll = async (physX, physY, delta) => {
    callInput(
      ['--scroll', win.hwnd, child.pid, Math.round(physX), Math.round(physY), Math.round(delta)],
      '--scroll'
    )
    await sleep(120)
  }

  const scrollLogical = async (logX, logY, delta) => {
    const pt = logicalToPhysical(logX, logY)
    await scroll(pt.x, pt.y, delta)
  }

  const {
    waitForElement,
    waitForSettledElement,
    clickElement,
    rightClickElement,
    hoverElement,
    scrollElement
  } = createGpuiElementHelpers({
    readUi,
    waitUntil,
    logicalToPhysical,
    signal: options.signal || null,
    logPath,
    dispatchClick: async (pt, clickOpts, elementId, attempt) => {
      const useForeground = clickOpts.foreground ?? foreground
      const flag = useForeground && !clickOpts.clientOnly ? '--click' : '--client-click'
      try {
        if (flag === '--click') {
          focusForeground()
        }
        callInput([flag, win.hwnd, child.pid, pt.x, pt.y], `clickElement(${elementId})`, {
          foreground: useForeground
        })
        await sleep(140)
        return { retry: false }
      } catch (err) {
        const current = pickMainWindow(listWindows(child.pid, bins.captureExe))
        if (
          attempt === 0 &&
          err.message.includes('outside the client area') &&
          (!current || current.width === 0 || current.height === 0)
        ) {
          runCaptureClient(bins.captureExe, [
            '--prepare-only',
            win.hwnd,
            child.pid,
            win.width,
            win.height
          ])
          refreshWindow()
          return { retry: true }
        }
        throw err
      }
    },
    dispatchRightClick: (pt, clickOpts) => rightClick(pt.x, pt.y, clickOpts),
    dispatchHover: (pt, hoverOpts) => hover(pt.x, pt.y, hoverOpts),
    dispatchScroll: (pt, delta) => scroll(pt.x, pt.y, delta)
  })

  const typeText = async (text) => {
    callInput(['--text', win.hwnd, child.pid, String(text)], '--text')
    await sleep(100)
  }

  const pressKey = async (keyName) => {
    callInput(['--key', win.hwnd, child.pid, String(keyName)], `--key ${keyName}`)
    await sleep(100)
  }

  const hotkey = async (combo, hotkeyOpts = {}) => {
    const useForeground = hotkeyOpts.foreground ?? foreground
    if (!useForeground) {
      if (/^ctrl\+k$/i.test(String(combo).trim())) {
        callInput(['--client-hotkey', win.hwnd, child.pid, 'Ctrl+K'], '--client-hotkey Ctrl+K', {
          foreground: false
        })
        await sleep(140)
        return
      }
      throw new Error(
        `Unsupported non-intrusive hotkey "${combo}": only "Ctrl+K" via --client-hotkey (PostMessageW) is allowed; pass foreground: true or --foreground for general hotkeys`
      )
    }

    refreshWindow()
    const parsed = parseHotkeyCombo(combo)
    if (parsed.isCaptureClientSupported && hotkeyOpts.usePowerShell !== true) {
      if (!/^mediaplaypause$/i.test(parsed.normalized)) {
        focusForeground()
      }
      callInput(['--hotkey', win.hwnd, child.pid, parsed.normalized], `--hotkey ${parsed.normalized}`, {
        foreground: true
      })
    } else {
      sendForegroundHotkey(win.hwnd, parsed.normalized, {
        focus: hotkeyOpts.focus !== false && !/^media|^volume/i.test(parsed.normalized)
      })
    }
    await sleep(140)
  }

  const prepareWindow = (width, height, logical = true) => {
    const scale = getScale()
    const physW = logical ? Math.round(width * scale) : Math.round(width)
    const physH = logical ? Math.round(height * scale) : Math.round(height)
    callInput(
      ['--prepare-only', win.hwnd, child.pid, physW, physH],
      `--prepare-only ${physW}x${physH}`
    )
    if (foreground) {
      focusWindowForeground(win.hwnd)
    }
    return refreshWindow()
  }

  const captureWindow = (outPng, opts = {}) => {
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

    const useForeground = opts.foreground ?? foreground
    const method = opts.captureMethod || opts.mode || (useForeground ? 'copyFromScreen' : 'printWindow')
    if (method === 'copyFromScreen') {
      if (opts.prepare !== false) {
        callInput(
          ['--prepare-only', win.hwnd, child.pid, width, height],
          `--prepare-only ${width}x${height}`,
          { foreground: useForeground }
        )
        refreshWindow()
      }
      return captureWindowCopyFromScreen({
        hwnd: win.hwnd,
        pid: child.pid,
        outPng,
        expectedWidth: width,
        expectedHeight: height,
        region: opts.region || 'client',
        clientOnly: opts.clientOnly !== false,
        focus: opts.focus !== false,
        settleMs: opts.settleMs ?? 180
      })
    }

    return captureHwndToPng({
      captureExe: bins.captureExe,
      hwnd: win.hwnd,
      pid: child.pid,
      outPng,
      width,
      height,
      prepare: opts.prepare !== false
    })
  }

  const captureOwnedSurface = (targetHwnd, outPng, opts = {}) => {
    const useForeground = opts.foreground ?? foreground
    const method = opts.captureMethod || opts.mode || (useForeground ? 'copyFromScreen' : 'printWindow')
    if (method === 'copyFromScreen') {
      return captureWindowCopyFromScreen({
        hwnd: targetHwnd,
        pid: child.pid,
        outPng,
        region: opts.region || 'window',
        clientOnly: opts.clientOnly === true,
        focus: opts.focus === true,
        settleMs: opts.settleMs ?? 120
      })
    }
    return captureOwnedSurfaceToPng({
      captureExe: bins.captureExe,
      hwnd: targetHwnd,
      pid: child.pid,
      outPng
    })
  }

  const thumbbar = async (action) => {
    refreshWindow()
    callInput(['--thumbbar', win.hwnd, child.pid, String(action)], `--thumbbar ${action}`)
    await sleep(120)
  }

  const trayEvent = async (kind, targetHwnd = null) => {
    const trayHwnd =
      targetHwnd ||
      listWindows(child.pid, bins.captureExe).find((w) => w.title === 'Twilight Echo Tray')?.hwnd
    if (!trayHwnd) {
      throw new Error(`Twilight Echo Tray window not found for PID ${child.pid}`)
    }
    callInput(['--tray-event', trayHwnd, child.pid, String(kind)], `--tray-event ${kind}`)
    await sleep(120)
  }

  const windowState = async (state) => {
    if (!win?.hwnd) {
      throw new Error(`Main window HWND unavailable for PID ${child.pid}`)
    }
    callInput(['--window-state', win.hwnd, child.pid, String(state)], `--window-state ${state}`)
    await sleep(150)
    try {
      refreshWindow()
    } catch {}
    return win
  }

  return {
    pid: child.pid,
    foreground,
    get hwnd() {
      return win?.hwnd
    },
    get win() {
      return win
    },
    child,
    profileDir,
    auditPath,
    sessionPath,
    logPath,
    binaries: bins,
    listWindows: () => listWindows(child.pid, bins.captureExe),
    refreshWindow,
    focusForeground,
    scale: getScale,
    logicalToPhysical,
    readUi,
    readSession,
    verifyBridgePcm,
    waitUntil,
    waitForElement,
    waitForSettledElement,
    click,
    clickLogical,
    clickElement,
    rightClick,
    rightClickElement,
    hover,
    hoverElement,
    drag,
    dragLogical,
    scroll,
    scrollLogical,
    scrollElement,
    typeText,
    pressKey,
    hotkey,
    thumbbar,
    trayEvent,
    windowState,
    prepareWindow,
    captureWindow,
    captureOwnedSurface,
    close
  }
}

export function runServerCli(args, opts = {}) {
  const bins = resolveGpuiBinaries(opts)
  if (!existsSync(bins.serverExe)) {
    throw new Error(`twilight-server.exe not found at ${bins.serverExe}`)
  }
  const serverDir = dirname(bins.serverExe)
  const pathPrefix = serverDir === bins.binDir ? bins.binDir : `${serverDir};${bins.binDir}`
  const res = spawnSync(bins.serverExe, args.map(String), {
    cwd: opts.cwd || bins.repoRoot,
    env: cleanLaunchEnv({ PATH: `${pathPrefix};${process.env.PATH || ''}`, ...(opts.env || {}) }),
    encoding: 'utf8',
    windowsHide: true,
    timeout: opts.timeoutMs ?? 20000
  })
  let json = null
  try {
    const trimmed = (res.stdout || '').trim()
    if (trimmed.startsWith('{') || trimmed.startsWith('[')) {
      json = JSON.parse(trimmed)
    }
  } catch {}
  return {
    status: res.status ?? (res.error ? 1 : 0),
    stdout: res.stdout || '',
    stderr: res.stderr || '',
    json,
    error: res.error || null
  }
}

export async function stopServer(dataDir, pid = null, opts = {}) {
  const absData = resolve(dataDir)
  try {
    runServerCli(['stop', '--data', absData], { ...opts, timeoutMs: 10000 })
  } catch {}
  if (pid) {
    const deadline = Date.now() + 5000
    while (Date.now() < deadline) {
      try {
        process.kill(pid, 0)
        await sleep(100)
      } catch {
        return
      }
    }
    killProcessTree(pid)
  }
}

export async function startServer(options = {}) {
  const bins = resolveGpuiBinaries(options)
  if (!existsSync(bins.serverExe)) {
    throw new Error(`twilight-server.exe not found at ${bins.serverExe}`)
  }
  if (!options.dataDir) {
    throw new Error('startServer requires options.dataDir (empty absolute directory)')
  }
  if (options.signal?.aborted) {
    throw createAbortError(options.signal)
  }
  const dataDir = resolve(options.dataDir)
  mkdirSync(dataDir, { recursive: true })

  if (!options.skipInit) {
    const initArgs = ['init', '--data', dataDir]
    for (const lib of options.libraryDirs || []) {
      initArgs.push('--library', resolve(lib))
    }
    const initRes = runServerCli(initArgs, options)
    if (initRes.status !== 0) {
      throw new Error(
        `twilight-server init failed (exit ${initRes.status}): ${initRes.stderr || initRes.stdout}`
      )
    }
  }

  if (options.signal?.aborted) {
    throw createAbortError(options.signal)
  }

  const startArgs = ['start', '--data', dataDir]
  if (options.bridgeOnly) startArgs.push('--bridge-only')

  const serverDir = dirname(bins.serverExe)
  const pathPrefix = serverDir === bins.binDir ? bins.binDir : `${serverDir};${bins.binDir}`
  const child = spawn(bins.serverExe, startArgs, {
    cwd: bins.repoRoot,
    env: cleanLaunchEnv({ PATH: `${pathPrefix};${process.env.PATH || ''}`, ...(options.env || {}) }),
    windowsHide: true,
    stdio: ['ignore', 'pipe', 'pipe']
  })

  let stdoutBuf = ''
  let stderrBuf = ''
  let parsedStatus = null

  child.stdout?.on('data', (chunk) => {
    stdoutBuf += chunk.toString('utf8')
    if (!parsedStatus) {
      for (const line of stdoutBuf.split(/\r?\n/)) {
        const t = line.trim()
        if (t.startsWith('{') && t.endsWith('}')) {
          try {
            const candidate = JSON.parse(t)
            if (candidate && typeof candidate === 'object') {
              parsedStatus = candidate
              break
            }
          } catch {}
        }
      }
    }
  })
  child.stderr?.on('data', (chunk) => {
    stderrBuf += chunk.toString('utf8')
  })

  let stopPromise = null
  const stop = () => {
    if (stopPromise) return stopPromise
    stopPromise = stopServer(dataDir, child.exitCode === null ? child.pid : null, options)
    return stopPromise
  }

  if (typeof options.onSpawn === 'function') {
    options.onSpawn(stop)
  }

  try {
    const deadline = Date.now() + (options.timeoutMs ?? 25000)
    while (Date.now() < deadline) {
      if (options.signal?.aborted) {
        throw createAbortError(options.signal)
      }
      if (child.exitCode !== null) {
        throw new Error(
          `twilight-server exited early (${child.exitCode}): stdout=${stdoutBuf} stderr=${stderrBuf}`
        )
      }
      if (parsedStatus && parsedStatus.phase === 'ready') {
        break
      }
      const healthRes = runServerCli(['health', '--data', dataDir], options)
      if (healthRes.status === 0 && healthRes.json?.phase === 'ready') {
        parsedStatus = healthRes.json
        break
      }
      await abortableSleep(150, options.signal)
    }
    if (!parsedStatus || parsedStatus.phase !== 'ready') {
      throw new Error(
        `Timed out waiting for twilight-server ready state: stdout=${stdoutBuf} stderr=${stderrBuf}`
      )
    }
  } catch (err) {
    await stop()
    throw err
  }

  return {
    pid: child.pid,
    child,
    dataDir,
    status: parsedStatus,
    remotePort: parsedStatus.remotePort ?? null,
    bridgePort: parsedStatus.bridgePort ?? null,
    cli: (subcmd, extraArgs = []) => runServerCli([subcmd, '--data', dataDir, ...extraArgs], options),
    health: () => runServerCli(['health', '--data', dataDir], options),
    stop
  }
}
