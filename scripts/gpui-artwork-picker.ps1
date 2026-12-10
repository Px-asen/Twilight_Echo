# Exercise the OS file name field and dialog button on the observed fixture HWND, not a desktop-wide SendKeys.
param([Parameter(Mandatory)][int]$ProcessId,[Parameter(Mandatory)][string]$Selection,[switch]$NewFile)
$ErrorActionPreference='Stop'
# capture_client emits UTF-8 JSON. A legacy Windows code page can consume the
# closing quote after a Chinese dialog title when decoding the subprocess pipe.
[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false)
$OutputEncoding=[Console]::OutputEncoding
Add-Type -TypeDefinition @"
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class FileDialogInput {
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr window,StringBuilder name,int capacity);
 public delegate bool Visit(IntPtr h,IntPtr l);
 [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr parent,Visit f,IntPtr l);
 [DllImport("user32.dll")] static extern int GetDlgCtrlID(IntPtr w);
 [DllImport("user32.dll")] static extern IntPtr GetParent(IntPtr w);
 [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr w);
 public static IntPtr SaveEdit(IntPtr dialog,out string description){
   var edits=new System.Collections.Generic.List<IntPtr>();var desc=new StringBuilder();
   EnumChildWindows(dialog,(w,l)=>{var c=new StringBuilder(160);GetClassName(w,c,c.Capacity);
     if(c.ToString()=="Edit" && IsWindowVisible(w)){
       bool filename=false;desc.Append(" Edit:");
       for(var p=w;p!=dialog && p!=IntPtr.Zero;p=GetParent(p)){int id=GetDlgCtrlID(p);desc.Append(id).Append("/");if(id==1148 || id==1152 || id==1001)filename=true;}
       if(filename)edits.Add(w);
     }return true;},IntPtr.Zero);
   description=desc.ToString();return edits.Count==1?edits[0]:IntPtr.Zero;
 }
 [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr parent,int id);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowEx(IntPtr parent,IntPtr after,string className,string name);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern IntPtr SendMessageTimeout(IntPtr hwnd,uint msg,IntPtr wp,string lp,uint flags,uint timeout,out IntPtr result);
 [DllImport("user32.dll",SetLastError=true)] public static extern bool PostMessage(IntPtr window,uint msg,IntPtr wp,IntPtr lp);
 [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr window,out uint pid);
}
"@
$capture=Join-Path $PSScriptRoot '../target/debug/examples/capture_client.exe'
if($NewFile){
    Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
    $parent=(Resolve-Path -LiteralPath (Split-Path -Parent $Selection)).Path
    $file=Join-Path $parent ([IO.Path]::GetFileName($Selection))
    if(Test-Path -LiteralPath $file){throw 'Export fixture must be a new file'}
}
$description=''
$end=[DateTime]::UtcNow.AddSeconds(10)
do{
    $windows=((& $capture --list $ProcessId) -join [Environment]::NewLine | ConvertFrom-Json)
    foreach($w in $windows){
        if(!$w.visible){continue}
        $h=[IntPtr]::new([long]$w.hwnd);$class=[Text.StringBuilder]::new(256)
        [void][FileDialogInput]::GetClassName($h,$class,256)
        if($class.ToString() -ne '#32770'){continue}
        if($NewFile){
            $edit=[FileDialogInput]::SaveEdit($h,[ref]$description)
            $ok=[FileDialogInput]::GetDlgItem($h,1)
            if($edit -ne [IntPtr]::Zero -and $ok -ne [IntPtr]::Zero){break}
            try{
            $root=[Windows.Automation.AutomationElement]::FromHandle($h)
            $scope=[Windows.Automation.TreeScope]::Descendants
            $edits=$root.FindAll($scope,[Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::ControlTypeProperty,[Windows.Automation.ControlType]::Edit))
            $buttons=$root.FindAll($scope,[Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::ControlTypeProperty,[Windows.Automation.ControlType]::Button))
            $description+=((@($edits)+@($buttons)|ForEach-Object {"$($_.Current.AutomationId):$($_.Current.Name)"}) -join ', ')
            $name=$edits|Where-Object {$_.Current.ProcessId -eq $ProcessId -and $_.Current.IsEnabled -and ($_.Current.AutomationId -in '1001','1148' -or $_.Current.Name -match '\u6587\u4EF6\u540D|File name')}|Select-Object -First 1
            $save=$buttons|Where-Object {$_.Current.ProcessId -eq $ProcessId -and $_.Current.IsEnabled -and ($_.Current.AutomationId -eq '1' -or $_.Current.Name -match '^\u4FDD\u5B58|^Save')}|Select-Object -First 1
            if($name -and $save){
                $name.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).SetValue($file)
                $save.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke()
                return
            }
            }catch [System.Management.Automation.MethodInvocationException]{
                # The shell can replace the dialog's automation root while laying it out.
                $description+=' '+$_.Exception.InnerException.Message
            }
        }
        $hostbox=[FileDialogInput]::GetDlgItem($h,1148)
        if($hostbox -eq [IntPtr]::Zero){continue}
        $combo=[FileDialogInput]::FindWindowEx($hostbox,[IntPtr]::Zero,'ComboBox',$null)
        if($combo -eq [IntPtr]::Zero){$combo=$hostbox}
        if($combo -ne [IntPtr]::Zero){$edit=[FileDialogInput]::FindWindowEx($combo,[IntPtr]::Zero,'Edit',$null)}
        $ok=[FileDialogInput]::GetDlgItem($h,1)
        if($ok -ne [IntPtr]::Zero -and $edit -and $edit -ne [IntPtr]::Zero){break}
    }
    if($edit -and $edit -ne [IntPtr]::Zero -and $ok -ne [IntPtr]::Zero){break}
    Start-Sleep -Milliseconds 100
}while([DateTime]::UtcNow -lt $end)
if(!$edit -or $edit -eq [IntPtr]::Zero){throw "File dialog did not expose the filename edit for $ProcessId ($description)"}
[uint32]$owner=0;[void][FileDialogInput]::GetWindowThreadProcessId($h,[ref]$owner)
if($owner -ne $ProcessId){throw 'File dialog owner changed'}
[void][FileDialogInput]::GetWindowThreadProcessId($edit,[ref]$owner)
if($owner -ne $ProcessId){throw 'Filename control owner changed'}
if($Selection -eq ':cancel'){$id=2}else{
    $id=1
    $result=[IntPtr]::Zero
    if(!$NewFile){$file=(Resolve-Path -LiteralPath $Selection).Path}
    if([FileDialogInput]::SendMessageTimeout($edit,12,[IntPtr]::Zero,$file,2,3000,[ref]$result) -eq [IntPtr]::Zero -or $result -eq [IntPtr]::Zero){throw 'Cannot fill file name'}
}
if(![FileDialogInput]::PostMessage($h,273,[IntPtr]::new($id),[FileDialogInput]::GetDlgItem($h,$id))){throw 'Cannot activate the file dialog button'}
