param([Parameter(Mandatory=$true)][string]$Reference, [Parameter(Mandatory=$true)][string]$Native)
$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.Drawing
$presets=@('aurora-reference','obsidian-glass','paper-light','neon-gradient','studio-split','zen-minimal')
$w=480; $h=[int](727*$w/1264); $header=24; $row=$h+$header
$canvas=New-Object System.Drawing.Bitmap ($w*2),($row*$presets.Count)
$g=[Drawing.Graphics]::FromImage($canvas)
$font=New-Object Drawing.Font 'Segoe UI',10
try {
 $g.Clear([Drawing.Color]::FromArgb(24,25,30)); $g.InterpolationMode=[Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
 for($i=0;$i -lt $presets.Count;$i++){
  $id=$presets[$i];$y=$i*$row
  for($k=0;$k -lt 2;$k++){
    if($k -eq 0){$label="Electron";$src=Join-Path $Reference "$id-open.png"} else {$label="GPUI";$src=Join-Path $Native "$id/open.png"}
    $g.DrawString("$id  /  $label",$font,[Drawing.Brushes]::White,[float]($k*$w+5),[float]($y+1))
    $img=[Drawing.Image]::FromFile((Resolve-Path -LiteralPath $src));try{$g.DrawImage($img,($k*$w),($y+$header),$w,$h)}finally{$img.Dispose()}
  }
 }
 $canvas.Save((Join-Path (Resolve-Path -LiteralPath $Native) 'contact.jpg'),[Drawing.Imaging.ImageFormat]::Jpeg)
}finally{$font.Dispose();$g.Dispose();$canvas.Dispose()}
