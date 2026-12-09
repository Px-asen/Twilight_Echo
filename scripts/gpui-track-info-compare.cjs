'use strict'
// Compare the two real jobs only after both have closed and committed their work.
// Source and native local filenames deliberately point at different disposable roots.
const fs = require('node:fs'), path = require('node:path'), assert = require('node:assert/strict')
const [source, native] = process.argv.slice(2).map(p => path.resolve(p))
const read = (p,f) => JSON.parse(fs.readFileSync(path.join(p,f+'.json'),'utf8'))
const a=read(source,'track-info-result'), b=read(native,'track-info-result')
assert.equal(read(native,'track-info-run').passed,true)
assert.equal(read(native,'track-info-window-closed').closed,true)
assert.deepEqual(read(native,'probe-lifecycle').phase,'runtime-shutdown-complete')
assert.equal(read(native,'probe-lifecycle').error,null)
assert.deepEqual(b.credits,a.credits)
for (const side of [a,b]) {
  assert(side.keyboardDraftSaved && side.realCatalog && side.hidden)
  assert.equal(side.savedRating.scope,'identity'); assert.equal(side.savedRating.value.steps,10)
  assert.equal(side.realRating.scope,'entity');assert.equal(side.realRating.value,null)
}
const sa=read(source,'version-entries-result'), nb=read(native,'version-entries-result')
for (const key of ['localSelected','onlineSelected','cancelNoWrite','ratingDraftDiscarded','trackTabPreserved','trackParentReturn','inboxReturnFiles','inboxEscapeCloses','inboxReopened']) {
  assert.equal(sa[key],true,key+' electron'); assert.equal(nb[key],true,key+' gpui')
}
assert.equal(sa.trackEscapeReturnsParent,false); assert.equal(nb.trackEscapeReturnsParent,false)
assert.equal(nb.trackEscapeReturnsShelf,true)
const online=read(native,'versions-online-open-versions'), local=read(native,'versions-track-open-versions')
assert.deepEqual(online.selected,[JSON.stringify(['old','tide'])])
assert(online.rows.some(r=>r.key===online.selected[0] && r.provider==='old' && r.title==='Tide'))
assert(local.rows.some(r=>r.key===local.selected[0] && r.provider==='local'))
const [provider,filename,subTrack,cue]=JSON.parse(local.selected[0])
assert.equal(provider,'local'); assert(filename.endsWith('/music/a1.wav'));assert.equal(subTrack,null);assert.equal(cue,null)
const relation = (doc,localKey) => Object.fromEntries(['tracks','albums'].map(scope=>[scope,doc[scope].versions.map(v=>({
  label:v.label,sources:v.sources.map(k=>k===localKey?'fixture/local/a1.wav':k),preferredSource:v.preferredSource
}))]))
assert.deepEqual(relation(nb.document,local.selected[0]),relation(sa.document,JSON.stringify(['local','c:/music/a1.wav',null,null])))
const groups = [
  ['歌曲信息', ['info-local-all','info-local-rating','info-rating-draft','info-rating-saved','info-rating-history','info-local-credits','info-credits-refreshed','info-identity-history','info-credits-empty','info-credit-exploration','info-local-unconfirmed','info-online-empty']],
  ['版本管理与退出位置',['versions-track-open','versions-track-preview','versions-track-return','versions-track-saved','versions-track-escape','versions-online-open','versions-inbox-open','versions-inbox-return','versions-inbox-reopened']]
]
for (const [,states] of groups) for(const id of states) for(const dir of [source,native]) assert(fs.statSync(path.join(dir,id+'.png')).size>0)
const ref=path.relative(native,source).split(path.sep).map(encodeURIComponent).join('/')
fs.writeFileSync(path.join(native,'comparison.html'),`<!doctype html><meta charset="utf-8"><title>歌曲信息和版本管理 · 双端实机对照</title>
<style>body{margin:2rem;background:#f6f6f4;color:#222;font:15px system-ui}header{position:sticky;top:0;background:#f6f6f4;padding:.6rem 0}main{display:grid;grid-template-columns:1fr 1fr;gap:12px}figure{margin:0}img{width:100%;height:auto}section{margin-block:2rem}figcaption{margin-bottom:.4rem}</style>
<header><b>歌曲信息和版本管理</b> · 左 Electron，右 GPUI。点击原图放大。</header>
${groups.map(([title,ids])=>'<h1>'+title+'</h1>'+ids.map(id=>'<section><h2>'+id+'</h2><main>'+[[ref+'/'+id+'.png','Electron'],[id+'.png','GPUI']].map(([url,side])=>'<figure><figcaption>'+side+'</figcaption><a href="'+url+'"><img loading="lazy" src="'+url+'"></a></figure>').join('')+'</main></section>').join('')).join('')}`)
fs.writeFileSync(path.join(native,'comparison.json'),JSON.stringify({source,native,states:groups.flatMap(g=>g[1]),
  onlineCatalogRow:online.selected[0],ratingSteps:b.savedRating.value.steps,matchingCredits:b.credits.length,
  playlistShelfAfterEscape:true,versionRelations:relation(nb.document,local.selected[0])},null,2))
