#Requires -Version 7.4
# Run after cargo desktop --release. Auto with an empty library shows online discovery.
# Example: ./scripts/gpui-perf-idle.ps1 -OutputDir target/idle-01 -HomePageMode local -Gpu
param(
  [Parameter(Mandatory)][string]$OutputDir,
  [ValidateSet('local', 'auto')][string]$HomePageMode = 'local',
  [switch]$Gpu
)
$ErrorActionPreference = 'Stop'

$exe = (Resolve-Path -LiteralPath "$PSScriptRoot/../target/release/twilight-echo-gpui.exe").Path
$out = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDir)
if (Test-Path -LiteralPath $out) { throw 'Choose a new output directory.' }
if ($env:TWILIGHT_GPUI_TEST_LEGACY_PROFILE -or $env:TWILIGHT_GPUI_AUDIT_STATE) {
  throw 'Run without legacy import or UI auditing.'
}

Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class TwilightPerfIdle {
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hwnd);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hwnd);
  [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr hwnd);
}
'@

function Get-HomeMarker {
  $root = [Windows.Automation.AutomationElement]::FromHandle($hwnd)
  $nodes = $root.FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition)
  $names = foreach ($node in $nodes) { $node.Current.Name }
  $local = $names -match '^(添加音乐文件夹|Add a music folder)$'
  $online = $names -match '^(切换音源|Switch source|搜索在线音乐|Search online music|添加本地音乐|Add local music)$'
  if ($HomePageMode -eq 'local' -and $local -and !$online) { return $local[0] }
  if ($HomePageMode -eq 'auto' -and $online -and !$local) { return $online[0] }
  throw "Unexpected home page for mode $HomePageMode (local: $local, online: $online, controls: $($nodes.Count))."
}

function Read-Sample {
  $app.Refresh()
  $thread = $app.Threads | Where-Object Id -eq $uiId
  if (!$thread -or $app.HasExited) { throw 'Lost the desktop window thread.' }
  $sample = [pscustomobject]@{
    sec = $timer.Elapsed.TotalSeconds
    processMs = $app.TotalProcessorTime.TotalMilliseconds
    uiMs = $thread.TotalProcessorTime.TotalMilliseconds
    privateMB = [Math]::Round($app.PrivateMemorySize64 / 1MB, 2)
    engines = @{}
  }
  foreach ($counter in $counters) {
    $s = $counter.NextSample()
    $sample.engines[$counter.InstanceName] = @{ busy = $s.RawValue; time = $s.TimeStamp100nSec }
  }
  $sample
}

function Measure-Interval($first, $last) {
  $duration = $last.sec - $first.sec
  $load = @{}
  foreach ($name in $first.engines.Keys) {
    $a = $first.engines[$name]
    $b = $last.engines[$name]
    if ($b.busy -lt $a.busy -or $b.time -le $a.time) { throw "Invalid GPU interval: $name" }
    $load[$name] = 100.0 * ($b.busy - $a.busy) / ($b.time - $a.time)
  }
  [ordered]@{
    elapsedSec = $duration
    processOneCorePct = ($last.processMs - $first.processMs) / $duration / 10
    uiOneCorePct = ($last.uiMs - $first.uiMs) / $duration / 10
    gpu3dPct = $load
  }
}

# Use a fresh data directory and a separate single-instance scope for this child only.
$null = New-Item -ItemType Directory -Path $out
$data = [IO.Directory]::CreateDirectory((Join-Path $out 'profile/data'))
$settings = @{
  onboardingCompleted = $true
  welcomeRevision = 1
  frontendEdition = 'nova'
  startupHomePage = 'local'
  homePageMode = $HomePageMode.ToLowerInvariant()
  closeWindowBehavior = 'quit'
  smtcEnabled = $false
  discordRpcEnabled = $false
  globalShortcuts = $false
}
[IO.File]::WriteAllText((Join-Path $data.FullName 'settings.json'), ($settings | ConvertTo-Json))
$counters = @()
$app = Start-Process -FilePath $exe -WorkingDirectory (Split-Path $exe) -PassThru -WindowStyle Normal -Environment @{
  TWILIGHT_GPUI_PROFILE = $data.Parent.FullName
}
try {
  $startup = [Diagnostics.Stopwatch]::StartNew()
  do {
    Start-Sleep -Milliseconds 100
    $app.Refresh()
  } while (!$app.HasExited -and $app.MainWindowHandle -eq [IntPtr]::Zero -and $startup.Elapsed.TotalSeconds -lt 10)
  if ($app.HasExited) { throw "Desktop exited before sampling: $($app.ExitCode)" }
  $hwnd = $app.MainWindowHandle
  [uint32]$owner = 0
  $uiId = [TwilightPerfIdle]::GetWindowThreadProcessId($hwnd, [ref]$owner)
  if ($owner -ne $app.Id -or $app.Path -ne $exe) { throw 'Unexpected window owner.' }
  # Keep accessibility queries outside the measured interval.
  Start-Sleep -Seconds 6
  $firstMarker = Get-HomeMarker
  # Ask once after the home page is ready, never while sampling.
  if ([TwilightPerfIdle]::GetForegroundWindow() -ne $hwnd) {
    $null = [TwilightPerfIdle]::SetForegroundWindow($hwnd)
  }
  Start-Sleep -Seconds 2

  if ($Gpu) {
    $category = [Diagnostics.PerformanceCounterCategory]::new('GPU Engine')
    foreach ($name in $category.GetInstanceNames()) {
      if ($name -like "pid_$($app.Id)_*engtype_3D") {
        $counters += [Diagnostics.PerformanceCounter]::new('GPU Engine', 'Utilization Percentage', $name, $true)
      }
    }
    if (!$counters.Count) { throw 'No 3D counter for the desktop process.' }
  }
  $checks = 0
  $samples = @()
  $timer = [Diagnostics.Stopwatch]::StartNew()
  while ($samples.Count -lt 19) {
    if ([TwilightPerfIdle]::GetForegroundWindow() -ne $hwnd -or
        ![TwilightPerfIdle]::IsWindowVisible($hwnd) -or [TwilightPerfIdle]::IsIconic($hwnd)) {
      throw ("Invalid sample at {0:F2}s: foreground={1}, visible={2}, minimized={3}" -f
        $timer.Elapsed.TotalSeconds, ([TwilightPerfIdle]::GetForegroundWindow() -eq $hwnd),
        [TwilightPerfIdle]::IsWindowVisible($hwnd), [TwilightPerfIdle]::IsIconic($hwnd))
    }
    $checks++
    if ($timer.Elapsed.TotalSeconds -ge 5 * $samples.Count) {
      $samples += Read-Sample
    }
    Start-Sleep -Milliseconds 100
  }
  $lastMarker = Get-HomeMarker
} finally {
  foreach ($counter in $counters) { $counter.Dispose() }
  if (!$app.HasExited -and (!$app.CloseMainWindow() -or !$app.WaitForExit(12000))) {
    throw "Could not close test process $($app.Id)."
  }
}
if ($app.ExitCode -ne 0) { throw "Desktop exited with code $($app.ExitCode)." }

# Include the 30-second startup jobs in the first interval only.
$report = [ordered]@{
  path = $exe
  homePageMode = $settings.homePageMode
  homeMarkers = @($firstMarker, $lastMarker)
  processId = $app.Id
  uiThread = $uiId
  foregroundChecks = $checks
  warmupSec = 8
  early = Measure-Interval $samples[0] $samples[6]
  steady = Measure-Interval $samples[6] $samples[-1]
  samples = $samples
}
[IO.File]::WriteAllText((Join-Path $out 'desktop.json'), ($report | ConvertTo-Json -Depth 4))
$report.early
$report.steady
