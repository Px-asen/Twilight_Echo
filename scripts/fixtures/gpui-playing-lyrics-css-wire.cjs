'use strict'
const fs=require('node:fs'),path=require('node:path')
const rows=[
 [0,'Before the city wakes','城市尚未苏醒','cheng shi shang wei su xing'],
 [6,'A small light follows the river','一束微光沿河而行','yi shu wei guang yan he er xing'],
 [12,'The long road carries every quiet story through the rain and all the way back home','长路载着每一个安静的故事穿过雨幕，一直走回家','chang lu zai zhe mei yi ge an jing de gu shi chuan guo yu mu yi zhi zou hui jia'],
 [18,'18 destination: the lantern finds the shore','十八秒：灯火终于靠岸','shi ba miao deng huo zhong yu kao an'],
 [24,'Footsteps answer under the bridge','桥下传来脚步的回声','qiao xia chuan lai jiao bu de hui sheng'],
 [30,'Let the windows open to the dawn','让窗户向黎明敞开','rang chuang hu xiang li ming chang kai'],
 [36,'A second voice remembers the way','另一个声音记得归途','ling yi ge sheng yin ji de gui tu'],
 [42,'We keep the quiet moments close','我们珍藏安静的瞬间','wo men zhen cang an jing de shun jian'],
 [48,'Across the river the lights return','河的另一边，灯火再度亮起','he de ling yi bian deng huo zai du liang qi'],
 [54,'Every road leads into morning','每一条路都通向清晨','mei yi tiao lu dou tong xiang qing chen']
]
const lrc=column=>rows.map(r=>'[00:'+String(r[0]).padStart(2,'0')+'.00]'+r[column]).join('\n')
const duet='<tt xmlns="http://www.w3.org/ns/ttml" xmlns:ttm="http://www.w3.org/ns/ttml#metadata"><head><metadata><ttm:agent xml:id="v1" type="person"/><ttm:agent xml:id="v2" type="person"/></metadata></head><body><div>'+
'<p begin="0" end="7" ttm:agent="v1"><span begin="0" end="4">MMMM</span> <span begin="4" end="7">rises</span><span ttm:role="x-translation" begin="0" end="7">银色的月光</span><span ttm:role="x-roman" begin="0" end="7">yin se de yue guang</span><span ttm:role="x-bg" begin="2.4" end="4.3"><span begin="2.4" end="4.3">echo</span><span ttm:role="x-translation" begin="2.4" end="4.3">回声</span></span></p>'+
'<p begin="0.12" end="7" ttm:agent="v2"><span begin="0.12" end="3.6">星</span><span begin="3.6" end="7">光</span></p>'+
'<p begin="8" end="15" ttm:agent="v2"><span begin="8" end="12">ليالي</span> <span begin="12" end="15">الصيف</span></p>'+
'<p begin="16" end="22" ttm:agent="v1"><span begin="16" end="18">Sil</span><span begin="18" end="20">ver </span><span begin="20" end="22">🌙</span></p></div></body></tt>'
exports.seed={lrc:{original:lrc(1),translation:lrc(2),romanization:lrc(3)},duet:{original:duet,translation:null,romanization:null},plain:{original:'An untimed line stays readable\nIt cannot seek the audio clock\nThe song keeps its own position',translation:null,romanization:null}}
exports.create=context=>{
 Object.assign(context.playback,{position:12.75,positionSec:12.75,positionSeconds:12.75})
 const base=require('./standard-contract.cjs').create(context),commands=[]
 const selection=()=>{const id=base.projection().track?.id;return id===context.tracks[1].id?'duet':id===context.tracks[2].id?'plain':'lrc'}
 const contentRevision=()=>({lrc:1,duet:2,plain:3})[selection()]
 const current=()=>{const p=base.projection();return{trackId:p.track?.id??null,occurrenceId:p.queue?.occurrenceId??null}}
 const effective=()=>({...exports.seed[selection()],originalSource:'local',translationSource:'local',romanizationSource:'local'})
 const saved=()=>fs.writeFileSync(path.join(context.profile,'..','lyrics-commands.json'),JSON.stringify(commands,null,2))
 return{...base,handles:n=>['lyrics.state','lyrics.current'].includes(n)||base.handles(n),
  projection:()=>({...base.projection(),lyricsRevision:1,lyricsContentRevision:contentRevision()}),
  request:async(n,p)=>{
   if(n==='lyrics.state')return{revision:1,contentRevision:contentRevision(),preferences:{globalOffsetMs:0,showOriginal:true,showTranslation:true,showRomanization:true},current:current(),loadState:{trackId:current().trackId,status:'ready'},error:null}
   if(n==='lyrics.current')return{revision:1,contentRevision:contentRevision(),current:current(),automatic:effective(),effective:effective(),override:null,offsetSeconds:0}
   const result=await base.request(n,p)
   if(n.startsWith('playback.')){
    commands.push({n,p,current:current(),position:context.playback.position});saved()
    // This fixture does not execute the standard-player exercise that enables
    // its publish loop. Send the real post-command snapshot through the same
    // production renderer connection instead of leaving its clock/track stale.
    const window=context.window()
    if(window&&!window.isDestroyed())await window.webContents.executeJavaScript('window.compactFixture.publish('+JSON.stringify(context.snap())+')')
   }
   return result
  }
 }
}
