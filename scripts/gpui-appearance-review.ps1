param(
  [Parameter(Mandatory=$true)][string]$Reference,
  [string]$AdvancedReference,
  [Parameter(Mandatory=$true)][string]$Native,
  [string]$AssetReference,
  [string]$AssetNative,
  [string]$DefaultAssetReference,
  [string]$DefaultAssetNative
)
$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.Drawing
$nativeRoot=(Resolve-Path -LiteralPath $Native).Path
$studioRoot=(Resolve-Path -LiteralPath $Reference).Path

$pairs=@()
foreach($source in Get-ChildItem -LiteralPath $studioRoot -Filter '*.png' -File | Sort-Object Name) {
  $pairs+=@{name=$source.BaseName;left=$source.FullName;right=(Join-Path $nativeRoot $source.Name)}
}
if($AdvancedReference){
  $advancedRoot=(Resolve-Path -LiteralPath $AdvancedReference).Path
foreach($source in Get-ChildItem -LiteralPath $advancedRoot -Filter '*.png' -File | Sort-Object Name) {
  $pairs+=@{name="advanced-$($source.BaseName)";left=$source.FullName;right=(Join-Path $nativeRoot "advanced-$($source.Name)")}
}
}
if($AssetReference) {
  $assetRoot=if($AssetNative){(Resolve-Path -LiteralPath $AssetNative).Path}else{$nativeRoot}
  foreach($name in @('12-custom-icon','13-custom-skin')) {
    $pairs+=@{name="paper-light / $name";left=(Resolve-Path -LiteralPath (Join-Path $AssetReference "$name.png")).Path;right=(Join-Path $assetRoot "$name.png")}
  }
}
if($DefaultAssetReference -and $DefaultAssetNative) {
  foreach($name in @('12-custom-icon','13-custom-skin')){
    $pairs+=@{name="twilight-default / $name";left=(Resolve-Path -LiteralPath (Join-Path $DefaultAssetReference "$name.png")).Path;right=(Resolve-Path -LiteralPath (Join-Path $DefaultAssetNative "$name.png")).Path}
  }
}
$receipt=Get-Content -Raw -LiteralPath (Join-Path $nativeRoot 'receipt.json') | ConvertFrom-Json
$blocks=@()
for($start=0;$start -lt $pairs.Count;$start+=4) {
  $rows=[Math]::Min(4,$pairs.Count-$start)
  $page=New-Object Drawing.Bitmap 1000,($rows*312)
  $g=[Drawing.Graphics]::FromImage($page);$font=New-Object Drawing.Font 'Segoe UI',11
  try {
    $g.Clear([Drawing.Color]::White);$g.InterpolationMode=[Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    for($i=0;$i -lt $rows;$i++){
      $p=$pairs[$start+$i]
      $g.DrawString($p.name,$font,[Drawing.Brushes]::Black,4,($i*312+1))
      foreach($side in @('left','right')){
        $img=[Drawing.Image]::FromFile($p[$side])
        try {
          if($img.Width -ne 1264 -or $img.Height -ne 727){throw "Unexpected viewport: $($p[$side]) $($img.Size)"}
          $x=if($side -eq 'left'){0}else{500}
          $g.DrawImage($img,$x,($i*312+24),500,288)
        }finally{$img.Dispose()}
      }
      $left=[IO.Path]::GetRelativePath($nativeRoot,$p.left).Replace('\','/')
      $right=[IO.Path]::GetRelativePath($nativeRoot,$p.right).Replace('\','/')
      $blocks+="<section><h2>$($p.name)</h2><div><a href='$left'><img loading='lazy' src='$left' alt='Electron'></a><a href='$right'><img loading='lazy' src='$right' alt='GPUI'></a></div></section>"
    }
    $page.Save((Join-Path $nativeRoot ('pair-sheet-{0:D2}.png' -f ($start/4+1))),[Drawing.Imaging.ImageFormat]::Png)
  }finally{$font.Dispose();$g.Dispose();$page.Dispose()}
}
@"
<!doctype html><html lang="zh"><meta charset="utf-8"><title>外观工作室 · Windows 实窗</title>
<style>body{font:16px/1.5 system-ui;color:#162031;background:#f4f5f7;margin:2vw}h2{font-size:1rem}section>div{display:flex;gap:6px}a{flex:1;min-width:0}img{width:100%;height:auto;display:block}section{margin:2rem 0}</style>
<h1>外观工作室</h1><p>左：Electron　右：GPUI　·　1264 × 727　·　点击图像查看原图　·　<a href="receipt.json">操作与磁盘读回</a></p>
$($blocks -join [Environment]::NewLine)
</html>
"@ | Set-Content -LiteralPath (Join-Path $nativeRoot 'index.html') -Encoding utf8
"$($pairs.Count) paired states; saved source: $($receipt.savedSource)"
