'use strict'

const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { compareFiles } = require('./gpui-pixel-diff.cjs')

const dir = path.resolve(process.argv[2])
const scenes = [
  ['initial', '尚未评分'],
  ['draft', '选择 3.5 星，尚未保存'],
  ['saved', '保存 3.5 星'],
  ['half-star', '点击第二颗星左侧，立即保存 1.5 星'],
  ['clear', '清除评分']
]
const results = scenes.map(([id, label]) => {
  const read = (side) => JSON.parse(fs.readFileSync(path.join(dir, side + '-' + id + '.json')))
  const reference = read('electron')
  const native = read('gpui')
  const saved = native.selection.detail.value?.steps ?? null
  const draft = native.draft == null ? null : native.draft / 2
  assert.equal(reference.hidden, true)
  assert.equal(native.selection.detail.kind, 'recording')
  assert.equal(reference.saved, saved)
  if (draft != null) assert.ok(reference.draft?.includes(draft + ' 星'))
  else assert.equal(reference.draft, null)
  const difference = compareFiles(path.join(dir, 'electron-' + id + '.png'), path.join(dir, 'gpui-' + id + '.png'), path.join(dir, 'comparisons', id))
  assert.notEqual(difference.reason, 'dimensions-differ')
  return {id, label, savedSteps:saved, draftStars:draft, difference}
})
if(process.argv.includes('--personal')){
  const personal=[['preference-initial','重新读取偏好'],['favorite','喜欢录音'],['ban','禁播取代喜欢'],['unban','取消禁播'],['manager','打开标签管理'],['create','创建 night'],['assigned','加入当前录音'],['detail','查看引用与库内歌曲'],['renamed','重命名为 studio'],['removed','移出录音'],['confirm-delete','确认前保留标签'],['deleted','删除标签后重新读取']]
  for(const [id,label] of personal){
    const reference=JSON.parse(fs.readFileSync(path.join(dir,'electron-'+id+'.json')))
    const native=JSON.parse(fs.readFileSync(path.join(dir,'personal-'+id+'.json')))
    assert(reference.hidden)
    if(native.entity_id && 'saved' in native){
      assert(native.ready&&!native.blocked);assert.equal(native.saved??'none',reference.preference??'none')
    }else{
      const snap=native.snapshot
      assert(snap&&!native.blocked&&!native.loading)
      assert.equal(snap.assigned.total,reference.assigned?1:0)
      assert.equal(snap.list?.total,reference.tag?1:0)
      if(reference.tag)assert.equal(snap.list.items[0].name,reference.tag.name)
      if(id==='detail'){assert.equal(snap.selected.members.total,1);assert.equal(snap.selected.recordings.total,1)}
    }
    const difference=compareFiles(path.join(dir,'electron-'+id+'.png'),path.join(dir,'gpui-'+id+'.png'),path.join(dir,'comparisons',id))
    assert.notEqual(difference.reason,'dimensions-differ');scenes.push([id,label]);results.push({id,label,scope:'recording',difference})
  }
}
fs.writeFileSync(path.join(dir, 'report.json'), JSON.stringify({
  viewport:'1264 × 727', backgroundOnly:true, hardwareExercised:false,
  source:'Original Electron/Vue song information and recording rating components with a fixture Core transport. Background shell and unopened detail panels are not mounted.',
  native:'Production Windows GPUI shell, song information dialog and controllers with an isolated SQLite library. Offscreen input; no audio engine.',
  results
}, null, 2))
const h = (side,id) => side + '-' + id + '.png'
fs.writeFileSync(path.join(dir, 'review.html'), `<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>歌曲信息 · 实机对照</title>
<style>body{background:#151619;color:#e7e7eb;font:16px/1.6 system-ui;margin:2rem}h1{font-size:1.6rem}section{margin:2rem 0;display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:12px}h2{grid-column:span 2;font-size:1.1rem;margin:0}figure{margin:0}img{width:100%;height:auto}figcaption{color:#a9aab2}@media(max-width:700px){section{display:block}figure{margin-bottom:1rem}}</style>
<h1>歌曲信息 · 个人资料</h1><p>同一首 Nocturne，1264 × 727。左侧为 Electron 原版组件，右侧为接入隔离曲库的 GPUI 窗口。两侧均在 Windows 后台渲染。点击截图可查看原图。</p>
${scenes.map(([id,label])=>'<section><h2>'+label+'</h2>'+['electron','gpui'].map(side=>'<figure><a href="'+h(side,id)+'"><img src="'+h(side,id)+'"></a><figcaption>'+side.toUpperCase()+'</figcaption></figure>').join('')+'</section>').join('')}`)
