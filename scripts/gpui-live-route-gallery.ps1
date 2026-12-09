param([Parameter(Mandatory=$true)][string]$Evidence, [string]$Reference = 'D:/Project/Twilight_Echo')
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$dir = (Resolve-Path -LiteralPath $Evidence).Path
$rows = @(Get-Content -Raw -LiteralPath (Join-Path $dir 'routes.json') | ConvertFrom-Json)
if (!$rows.Count) { throw 'No observed routes' }
$labels = @{'local-home'='本地首页';'albums'='专辑';'artists'='艺术家';'playlists'='歌单';'genres'='流派';'recent'='最近播放';'search'='搜索';'streaming-home'='推荐主页';'discover'='发现';'library'='我的音乐';'cloud'='云盘';'radio'='电台与播客';'network'='网络音源';'tb-zones'='声区';'tb-dsp'='DSP';'tb-appearance'='外观';'tb-plugins'='扩展';'tb-settings'='设置';'tb-notifications'='任务中心';'pb-cover'='正在播放';'pb-queue'='播放队列';'pb-hifi'='HiFi 信号链'}
$refs = @{'local-home'='LocalDashboard';'albums'='SongList';'artists'='SongList';'playlists'='SongList';'genres'='music-genres/GenreBrowsePanel';'recent'='navigation/RecentPlaybackPage';'search'='StreamingSearch';'streaming-home'='StreamingHome';'discover'='StreamingDiscovery';'library'='StreamingLibrary';'cloud'='NcmCloudPanel';'radio'='RadioPodcastPage';'network'='NetworkSourcesPage';'tb-zones'='zones/ZonesPage';'tb-dsp'='DspRackPage';'tb-appearance'='AppearancePage';'tb-plugins'='PluginPage';'tb-settings'='SettingsPage';'tb-notifications'='AppNoticeHost';'pb-cover'='PlayingMusic';'pb-queue'='player-bar/LibraryQueueDrawer';'pb-hifi'='player-bar/HiFiSidebar'}
$cols = 4; $cardW = 400; $cardH = 254
$bmp = [Drawing.Bitmap]::new($cols*$cardW+32, [int]([Math]::Ceiling($rows.Count/$cols)*$cardH+106))
$g = [Drawing.Graphics]::FromImage($bmp)
$g.Clear([Drawing.Color]::FromArgb(248,249,251))
$g.InterpolationMode = [Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
$title = [Drawing.Font]::new('Microsoft YaHei UI', 20, [Drawing.FontStyle]::Bold)
$heading = [Drawing.Font]::new('Microsoft YaHei UI', 10, [Drawing.FontStyle]::Bold)
$small = [Drawing.Font]::new('Microsoft YaHei UI', 10)
$ink = [Drawing.SolidBrush]::new([Drawing.Color]::FromArgb(22,32,53))
$muted = [Drawing.SolidBrush]::new([Drawing.Color]::FromArgb(82,94,114))
$g.DrawString('Twilight Echo  /  Windows 原生主窗口', $title, $ink, 20, 12)
$g.DrawString('真实导航输入 · 点击网页版缩略图可查看原始 GPU 帧；未配对的页面不计作原版视觉验收。',$small,$muted,21,60)
$html = @('<!doctype html><meta charset="utf-8"><title>Windows 主路由实机巡检</title><style>*{box-sizing:border-box}body{margin:32px;font:15px/1.55 "Segoe UI","Microsoft YaHei UI",sans-serif;background:#f8f9fb;color:#162035}section{display:grid;grid-template-columns:repeat(auto-fit,minmax(340px,1fr));gap:24px}article{min-width:0}img{width:100%;border:1px solid #d4dae5}h2{font-size:17px;margin-bottom:4px}p{color:#48576d;margin:4px 0 12px}code{font-size:12px}a{color:#305b9c}</style><h1>Windows 主路由实机巡检</h1><p>六首本地 WAV、三个专辑与艺术家、一个三曲歌单、两条聆听记录和一个离线插件音源。使用临时原生数据库；未播放音频。默认隐藏的电台与网络音源在此配置中已启用。</p><p><a href="routes.json">交互与组件状态</a> · <a href="contact.png">主路由联系图</a></p><section>')
for($n=0; $n -lt $rows.Count; $n++) {
 $r=$rows[$n];$name=$labels[$r.id];if (!$name) {$name=$r.id}
 $img=[Drawing.Image]::FromFile((Join-Path $dir $r.image))
 $x=16+($n % $cols)*$cardW;$y=85+[int]([Math]::Floor($n/$cols))*$cardH
 $g.DrawString(('{0:00}   {1}' -f ($n+1),$name), $heading,$ink,$x,$y)
 $height=[int](($cardW-12)*$img.Height/$img.Width)
 $g.DrawImage($img,[Drawing.Rectangle]::new($x,$y+23,$cardW-12,$height))
 $img.Dispose()
 $status=if($r.navigationError){'入口未通过：'+$r.navigationError}else{(@($r.input) -join ' → ')}
 $status=[Net.WebUtility]::HtmlEncode($status)
 $component=$refs[$r.id]+'.vue'; $refFile=Join-Path $Reference ('src/renderer/src/components/'+$component);if (!(Test-Path -LiteralPath $refFile -PathType Leaf)) { throw "Reference component missing: $component" }; $refURL=([Uri](Resolve-Path -LiteralPath $refFile).Path).AbsoluteUri
 $html += "<article><h2>$name</h2><p><code>$status</code></p><a href='$($r.image)'><img alt='$name 原生窗口' src='$($r.image)'></a><small>原版入口：<a href='$refURL'>$component</a></small></article>"
}
$bmp.Save((Join-Path $dir 'contact.png'),[Drawing.Imaging.ImageFormat]::Png)
$g.Dispose();$title.Dispose();$heading.Dispose();$small.Dispose();$ink.Dispose();$muted.Dispose();$bmp.Dispose()
[IO.File]::WriteAllText((Join-Path $dir 'index.html'),($html -join [Environment]::NewLine)+'</section>')
