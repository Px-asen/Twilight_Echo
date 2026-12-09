"""Compare complete, already-captured compact-bar windows; retain originals at full size."""
import html,json,sys
from pathlib import Path
base=Path(sys.argv[1]).resolve()
def load(side,key):
    return json.loads((base/side/f"{key}.json").read_text(encoding="utf-8-sig"))
assert load('native','result')['passed'] and load('source','result')['passed']
s,n=load('source','available'),load('native','available')
assert s['favorite']['available'] and n['favorite']['available']
assert all(load(side,'liked')['favorite']['liked'] for side in ('source','native'))
assert not load('source','stale-occurrence')['controls']['favorite']
assert not load('source','unavailable')['controls']['favorite'] and 'pb-fav' not in load('native','unavailable')['bounds']
for side in ('source','native'):
    status=load(side,'unavailable')['favorite']
    assert status['available'] is False and status['loading'] is False and status['liked'] is False
mapping={'previous':'pb-prev','play':'pb-play-pause','next':'pb-next','favorite':'pb-fav','mini':'pb-mini','lyrics':'pb-dlyrics'}
centers={}
for control,id in mapping.items():
    a=s['controls'][control]['bounds'];b=n['bounds'][id][0]
    center=lambda rect:[round(rect[i]+rect[i+2]/2,2) for i in (0,1)]
    expected,actual=center(a),center(b)
    centers[control]={'originalCenter':expected,'nativeContentCenter':actual,'deltaX':round(actual[0]-expected[0],2)}
assert max(abs(centers[k]['deltaX']) for k in ('previous','play','next'))<=2.5,centers
assert s['controls']['title']['tag']=='DIV' and load('source','no-cover')['controls']['title']['tag']=='BUTTON'
assert load('source','title-destination')['playingPage'] and load('native','title-destination')['playingPage']
assert load('native','local-artist')['artist']=='Mira Chen'
assert load('native','provider-artist')['detail']['id']=='artist-17'
summary={'viewport':[1264,727],'visualClock':'2026-11-25T14:30:00+08:00','visualFrameSeconds':0,'layout':s['layout']['compact'],'centers':centers,'scope':'Actual renderer button rectangles compared to GPUI control content centers. Both alignment centers are taken from the visible control.','staleSourceFavorite':load('source','stale-occurrence')['favorite'],'nativeOutput':n['backend'],'sourceErrors':load('source','result')['rendererErrors']}
(base/'geometry.json').write_text(json.dumps(summary,ensure_ascii=False,indent=2),encoding='utf-8')
states=[('available','有效的本地歌曲票据'),('liked','收藏已写入'),('playing','播放'),('controls','暂停与切换模式'),('lyrics-on','桌面歌词开启'),('lyrics-off','桌面歌词关闭'),('next','下一首'),('previous','上一首'),('local-artist','点击本地歌手'),('cover-destination','封面进入播放页'),('no-cover','用户移除封面'),('title-destination','标题接替播放页入口'),('unavailable','不可收藏的音源')]
head="""<!doctype html><html lang=zh-CN><meta charset=utf-8><meta name=viewport content="width=device-width,initial-scale=1"><title>紧凑播放条 · 两端真实渲染</title><style>*{box-sizing:border-box}body{max-width:1900px;margin:auto;background:#101318;color:#e9edf7;padding:32px;font:15px/1.55 system-ui}p{color:#b9c3d2}a{color:#9cbfff}h2{margin-bottom:4px}.row{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:16px}figure{margin:0}img{display:block;width:100%}figcaption{margin:0 0 5px}.clip{display:block;overflow:hidden;aspect-ratio:1264/72;position:relative;background:#07090c}.clip img{position:absolute;bottom:0;width:100%}section{margin:32px 0}details{margin:5px 0}@media(max-width:900px){.row{grid-template-columns:1fr}}</style><h1>紧凑播放条</h1><p>同一张 1264 × 727 窗口、Aurora 深色、12 首本地曲目、同一三栏编排，固定 2026-11-25 14:30（UTC+8）及第 0 秒的视觉帧。点击下列裁切窗口看完整实机原图。两端均无系统输入、无实体音频。Electron 使用原版播放器状态投影及离线传输端口；GPUI 播放经内存 Bridge。</p><p><a href="geometry.json">读取实机控制中心</a> · <a href="source/stale-occurrence.png">原版过期票据：即使同名同曲也不显示喜欢</a> · <a href="native/provider-artist.png">原生：依播放来源的艺人 ID 打开获授权插件的条目</a> · <a href="native/lyrics-on.png">原生：桌面歌词开启</a> · <a href="native/lyrics-off.png">关闭</a></p>"""
rows=[]
for k,label in states:
    figures=[]
    for side,name in [('source','Electron 原版'),('native','Windows GPUI')]:
        im=f'{side}/{k}.png'; assert (base/im).is_file()
        figures.append(f'<figure><figcaption>{name} · <a href="{side}/{k}.json">状态</a></figcaption><a class="clip" href="{im}"><img src="{im}" alt="{name} · {label}"></a><details><summary>整窗</summary><a href="{im}"><img src="{im}" loading="lazy"></a></details></figure>')
    rows.append(f'<section><h2>{html.escape(label)}</h2><div class=row>{"".join(figures)}</div></section>')
(base/'review.html').write_text(head+''.join(rows),encoding='utf-8')
