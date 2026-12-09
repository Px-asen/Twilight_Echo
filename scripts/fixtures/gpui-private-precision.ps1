param([Parameter(Mandatory=$true)][string]$Binary,[Parameter(Mandatory=$true)][string]$OutputDir,[switch]$HarnessCheck,[switch]$Draft,[string]$Reopen)
$ErrorActionPreference='Stop';$base=(Resolve-Path .).Path;$bin=(Resolve-Path -LiteralPath $Binary).Path;[IO.Directory]::CreateDirectory($OutputDir)|Out-Null;$out=(Resolve-Path -LiteralPath $OutputDir).Path
Add-Type -TypeDefinition @"
using System;
using System.IO;
using System.Text;
using System.Runtime.InteropServices;
using System.ComponentModel;
public static class PrecisionDesktop {
 [StructLayout(LayoutKind.Sequential,CharSet=CharSet.Unicode)]struct SI {public int cb;public string reserved,desktop,title;public int x,y,cx,cy,cxc,cyc,fill,flags;public short show,res;public IntPtr data,input,output,error;}
 [StructLayout(LayoutKind.Sequential)]struct PI {public IntPtr process,thread;public uint pid,tid;}
 [DllImport("user32",CharSet=CharSet.Unicode,SetLastError=true)]static extern IntPtr CreateDesktop(string name,IntPtr device,IntPtr mode,uint flags,uint access,IntPtr attrs);
 [DllImport("user32",SetLastError=true)]static extern bool CloseDesktop(IntPtr desktop);
 [DllImport("kernel32",CharSet=CharSet.Unicode,SetLastError=true)]static extern bool CreateProcess(string file,StringBuilder cmd,IntPtr p,IntPtr t,bool inherit,uint flags,IntPtr env,string dir,ref SI si,out PI pi);
 [DllImport("kernel32")]static extern uint WaitForSingleObject(IntPtr h,uint ms);
 [DllImport("kernel32")]static extern bool GetExitCodeProcess(IntPtr h,out uint code);
 [DllImport("kernel32")]static extern bool TerminateProcess(IntPtr h,uint code);
 [DllImport("kernel32")]static extern bool CloseHandle(IntPtr h);
 [DllImport("kernel32",SetLastError=true)]static extern bool SetHandleInformation(IntPtr h,uint mask,uint flags);
 public static int Run(string name,string file,string args,string cwd,string log) {
   var desktop=CreateDesktop(name,IntPtr.Zero,IntPtr.Zero,0,0x10000000,IntPtr.Zero);if(desktop==IntPtr.Zero)throw new Win32Exception();
   try{using(var output=new FileStream(log,FileMode.Create,FileAccess.Write,FileShare.ReadWrite)){
     IntPtr handle=output.SafeFileHandle.DangerousGetHandle();if(!SetHandleInformation(handle,1,1))throw new Win32Exception();
     var si=new SI();si.cb=Marshal.SizeOf(si);si.desktop="winsta0\\"+name;si.flags=0x100;si.output=si.error=handle;
     PI pi;if(!CreateProcess(file,new StringBuilder("\""+file+"\" "+args),IntPtr.Zero,IntPtr.Zero,true,0x08000000,IntPtr.Zero,cwd,ref si,out pi))throw new Win32Exception();
     CloseHandle(pi.thread);try{if(WaitForSingleObject(pi.process,125000)!=0){TerminateProcess(pi.process,99);throw new Exception("Private fixture timeout");}uint code;GetExitCodeProcess(pi.process,out code);return (int)code;}finally{CloseHandle(pi.process);}
   }}finally{CloseDesktop(desktop);}
 }
}
"@
$name="TwilightEcho-Precision-$([guid]::NewGuid().ToString('N'))";$env:TWILIGHT_GPUI_PRIVATE_DESKTOP=$name;$env:TWILIGHT_GPUI_PLUGIN_PRECISION=(Resolve-Path '.cache/official-plugins-20261125/installed/com.bad0rang3.dynamic-island/1.0.0').Path
if($Draft){$env:TWILIGHT_GPUI_PRECISION_DRAFT='1'}else{Remove-Item Env:TWILIGHT_GPUI_PRECISION_DRAFT -ErrorAction Ignore}
if($Reopen){$env:TWILIGHT_GPUI_PRECISION_REOPEN=(Resolve-Path $Reopen).Path}else{Remove-Item Env:TWILIGHT_GPUI_PRECISION_REOPEN -ErrorAction Ignore}
$env:PATH="$(Split-Path $bin);F:/TwilightEchoBuild/gpui-acceptance/debug;$(Resolve-Path resources/audio-engine);$env:PATH"
$m=[Threading.Mutex]::new($false,'Local\TwilightEchoIsolatedVisualAcceptance');try{try{$held=$m.WaitOne([timespan]::FromMinutes(10))}catch [Threading.AbandonedMutexException]{$held=$true};if(!$held){throw 'no slot'}
 $args2=if($HarnessCheck){'/d /c exit 0'}else{'--probe plugin-contribution-page "'+$out+'"'};$rc=[PrecisionDesktop]::Run($name,$bin,$args2,$base,(Join-Path $out 'runtime.txt'));Get-Content "$out/runtime.txt" -Tail 12
}finally{if($held){$m.ReleaseMutex()};$m.Dispose()};exit $rc
