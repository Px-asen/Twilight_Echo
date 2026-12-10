# Observe/invoke only the real popup windows belonging to this disposable Electron instance.
param([Parameter(Mandatory)][int]$ProcessId,[Parameter(Mandatory)][string]$Capture,[Parameter(Mandatory)][string]$Owner,[string]$Label,[switch]$Expand)
$ErrorActionPreference='Stop'
[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false)
$OutputEncoding=[Console]::OutputEncoding
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
$condition=[Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::ControlTypeProperty,[Windows.Automation.ControlType]::MenuItem)
$wins=((& $Capture --list "$ProcessId") -join "")|ConvertFrom-Json
$found=@()
foreach($w in $wins){
 if(!$w.visible -or $w.minimized){continue}
 $h=[IntPtr]([long]$w.hwnd)
 try{$root=[Windows.Automation.AutomationElement]::FromHandle($h);$nodes=$root.FindAll([Windows.Automation.TreeScope]::Descendants,$condition)}catch{continue}
 foreach($node in $nodes){
  try{$name=$node.Current.Name;$rect=$node.Current.BoundingRectangle;if(!$name -or $rect.IsEmpty){continue}
   $found+=@{label=$name;hwnd=$w.hwnd;rect=@($rect.X,$rect.Y,$rect.Width,$rect.Height);window=@($w.x,$w.y,$w.width,$w.height)}
   if($Label -and $name -eq $Label){
     $pattern=$null
     if($Expand -and $node.TryGetCurrentPattern([Windows.Automation.ExpandCollapsePattern]::Pattern,[ref]$pattern)){$pattern.Expand();'true';return}
     if($node.TryGetCurrentPattern([Windows.Automation.InvokePattern]::Pattern,[ref]$pattern)){$pattern.Invoke();'true';return}
   }
  }catch{continue}
 }
}
if($Label){'false'}else{ConvertTo-Json -InputObject @($found) -Depth 4 -Compress}
