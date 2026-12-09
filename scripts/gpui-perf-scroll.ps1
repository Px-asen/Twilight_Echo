param(
  [Parameter(Mandatory)][long]$Hwnd,
  [Parameter(Mandatory)][int]$OwnerPid,
  [Parameter(Mandatory)][int]$ClientX,
  [Parameter(Mandatory)][int]$ClientY,
  [Parameter(Mandatory)][int]$ClientWidth,
  [Parameter(Mandatory)][int]$ClientHeight,
  [Parameter(Mandatory)][string]$OutputPath,
  [ValidateRange(2, 600)][int]$EventCount = 150,
  [ValidateRange(16, 250)][int]$IntervalMs = 33,
  [ValidateSet(-240, -120, 120, 240)][int]$WheelDelta = -120,
  [ValidateRange(100, 2000)][int]$TailMs = 250
)
$ErrorActionPreference = 'Stop'
$out = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputPath)
if ((Test-Path -LiteralPath $out) -or !(Test-Path -LiteralPath ([IO.Path]::GetDirectoryName($out)) -PathType Container)) {
  throw 'The receipt must be a new file in an existing evidence directory'
}

Add-Type @'
using System;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Threading;
public static class TwilightPerfWheel {
  [StructLayout(LayoutKind.Sequential)] struct Point { public int x, y; }
  [StructLayout(LayoutKind.Sequential)] struct Rect { public int left, top, right, bottom; }
  [StructLayout(LayoutKind.Sequential)] struct Mouse {
    public int x, y;
    public uint data, flags, time;
    public UIntPtr extra;
  }
  // Only mouse input is sent. Mouse is the largest member of Win32's INPUT union.
  [StructLayout(LayoutKind.Sequential)] struct Input { public uint type; public Mouse mouse; }
  [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
  [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
  [DllImport("user32.dll")] static extern bool IsIconic(IntPtr hwnd);
  [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr hwnd, out Rect rect);
  [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr hwnd, ref Point point);
  [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] static extern bool GetCursorPos(out Point point);
  [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(Point point);
  [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr hwnd, uint flags);
  [DllImport("user32.dll", SetLastError=true)] static extern uint SendInput(uint count, ref Input input, int size);

  static double QpcMs() { return Stopwatch.GetTimestamp() * 1000.0 / Stopwatch.Frequency; }
  static void WaitUntil(double target) {
    for (;;) {
      double remaining = target - QpcMs();
      if (remaining <= 0) return;
      if (remaining > 3) Thread.Sleep(1);
      else Thread.SpinWait(64);
    }
  }
  static void Validate(IntPtr hwnd, uint expectedPid, int width, int height) {
    uint pid;
    Rect rect;
    if (GetForegroundWindow() != hwnd || GetWindowThreadProcessId(hwnd, out pid) == 0 ||
        pid != expectedPid || !IsWindowVisible(hwnd) || IsIconic(hwnd) ||
        !GetClientRect(hwnd, out rect) || rect.right - rect.left != width || rect.bottom - rect.top != height)
      throw new InvalidOperationException("Foreground window, owner, visibility or physical client rect differs");
  }
  public static double[] Run(long handle, uint pid, int x, int y, int width, int height, int count, int interval, int delta, int tail) {
    IntPtr hwnd = new IntPtr(handle), previous = SetThreadDpiAwarenessContext(new IntPtr(-4));
    if (previous == IntPtr.Zero) throw new InvalidOperationException("Per-monitor DPI context unavailable");
    try {
      Validate(hwnd, pid, width, height);
      if (x < 0 || x >= width || y < 0 || y >= height) throw new ArgumentOutOfRangeException("x/y");
      Point p = new Point { x = x, y = y };
      if (!ClientToScreen(hwnd, ref p) || GetAncestor(WindowFromPoint(p), 2) != hwnd || !SetCursorPos(p.x, p.y))
        throw new InvalidOperationException("Wheel point is not exposed on the target client");
      Thread.Sleep(250);
      Input input = new Input { mouse = new Mouse { data = unchecked((uint)delta), flags = 0x0800 } };
      int size = Marshal.SizeOf(typeof(Input));
      double[] stamps = new double[count + 1];
      double due = QpcMs();
      for (int i = 0; i < count; i++) {
        WaitUntil(due);
        Validate(hwnd, pid, width, height);
        Point current;
        if (!GetCursorPos(out current) || current.x != p.x || current.y != p.y || GetAncestor(WindowFromPoint(current), 2) != hwnd)
          throw new InvalidOperationException("Pointer moved or target was occluded during scroll");
        stamps[i] = QpcMs();
        if (SendInput(1, ref input, size) != 1)
          throw new InvalidOperationException("SendInput did not send the wheel event");
        // Preserve the minimum cadence instead of bunching events after a stall.
        due = stamps[i] + interval;
      }
      WaitUntil(stamps[count - 1] + tail);
      Validate(hwnd, pid, width, height);
      stamps[count] = QpcMs();
      return stamps;
    } finally { SetThreadDpiAwarenessContext(previous); }
  }
}
'@

$stamps = [TwilightPerfWheel]::Run($Hwnd, $OwnerPid, $ClientX, $ClientY, $ClientWidth, $ClientHeight, $EventCount, $IntervalMs, $WheelDelta, $TailMs)
$receipt = @{
  completed = $true; hwnd = $Hwnd; ownerPid = $OwnerPid; client = @($ClientWidth, $ClientHeight)
  pointer = @($ClientX, $ClientY); source = 'Win32 SendInput wheel'
  eventCount = $EventCount; intervalMs = $IntervalMs; wheelDelta = $WheelDelta
  sentQpcMs = @($stamps[0..($EventCount - 1)]); endQpcMs = $stamps[$EventCount]; tailMs = $TailMs
} | ConvertTo-Json -Depth 3
$stream = [IO.File]::Open($out, [IO.FileMode]::CreateNew)
try {
  $bytes = [Text.Encoding]::UTF8.GetBytes($receipt)
  $stream.Write($bytes, 0, $bytes.Length)
} finally { $stream.Dispose() }
