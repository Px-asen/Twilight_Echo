# A release outside the original HWND must never actuate another application's control.
param([Parameter(Mandatory)][Int64]$Window,[Parameter(Mandatory)][Int32]$Owner,[Parameter(Mandatory)][int]$From,[Parameter(Mandatory)][int]$To,[Parameter(Mandatory)][int]$Y)
$ErrorActionPreference='Stop'
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class DspPointer {
 [StructLayout(LayoutKind.Sequential)] public struct P{public int x,y; public P(int a,int b){x=a;y=b;}}
 [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr h, ref P p);
 [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(P p);
 [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr h,uint mode);
 [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h,out uint owner);
 [DllImport("user32.dll")] static extern bool SetCursorPos(int x,int y);
 [DllImport("user32.dll")] public static extern void mouse_event(uint flag,uint dx,uint dy,uint data,UIntPtr extra);
 [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr c);
 public static void Position(long window,int owner,int x,int y){
 SetThreadDpiAwarenessContext(new IntPtr(-4));var h=new IntPtr(window);uint pid;
 var p=new P(x,y);if(GetWindowThreadProcessId(h,out pid)==0||pid!=(uint)owner||!ClientToScreen(h,ref p)||GetAncestor(WindowFromPoint(p),2)!=h)throw new Exception("drag point does not belong to candidate");
 if(!SetCursorPos(p.x,p.y))throw new Exception("SetCursorPos failed");
 }
}
"@
[DspPointer]::Position($Window,$Owner,$From,$Y)
Start-Sleep -Milliseconds 110
try {
 [DspPointer]::mouse_event(2,0,0,0,[UIntPtr]::Zero)
 for($i=1;$i -le 9;$i++){
  Start-Sleep -Milliseconds 52
  [DspPointer]::Position($Window,$Owner,[int][math]::Round($From+($To-$From)*$i/9),$Y)
 }
 Start-Sleep -Milliseconds 85
} finally {[DspPointer]::mouse_event(4,0,0,0,[UIntPtr]::Zero)}

