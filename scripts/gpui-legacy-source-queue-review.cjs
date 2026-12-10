'use strict'
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict')
const [ref,migrated,old]=process.argv.slice(2).map(p=>path.resolve(p)), read=f=>JSON.parse(fs.readFileSync(f,'utf8')),rel=d=>path.relative(migrated,d).split(path.sep).join('/')
const card=(dir,name,label)=>{const f=path.join(dir,name+'.png');assert(fs.existsSync(f),f);const href=rel(f);return `<figure><a href="${href}"><img src="${href}" loading=lazy alt="${label}"></a><figcaption>${label}</figcaption></figure>`}
const checks=[]
let body=''
for(const [k,title] of [['sql','已发布的 SQLite 队列'],['split','分体保存的旧数组'],['backup','主文件版本不同，从匹配的备份重建']]){
 const r=read(path.join(migrated,k+'-first/receipt.json')),display=read(path.join(ref,k+'.json'));assert.deepEqual(r.native.rows,r.original.rows);assert.equal(r.native.current,'b-selected');assert.equal(r.native.index,2);assert.equal(r.pausedAt,.25);assert.equal(r.coldDecoderDuration,0);assert.equal(display.findIndex(e=>e.selected),2);assert.equal(display.length,4)
 if(k!=='backup'){assert(Math.abs(r.pcm.hz-330)<20);assert(r.pcm.peak>.002)}
 checks.push({kind:k,selected:r.native.current,position:r.pausedAt,originalOrder:r.native.rows.map(r=>r[3]),pcm:r.pcm})
 body+=`<section><h2>${title}</h2><div>${card(ref,k,'原版 Electron 队列抽屉')}${card(path.join(migrated,k+'-first'),'gpui-cold','GPUI 冷启动：第 3 项，保持暂停')}</div></section>`
}
const saved=read(path.join(migrated,'sql-used/receipt.json'));assert.equal(saved.pausedAt,.625)
const rec=read(path.join(old,'recovery-receipt.json')),again=read(path.join(old,'second-restart-receipt.json'));assert.equal(again.position,.375);assert.deepEqual(rec.seedCursor.rows,again.queue.rows);assert.equal(rec.seedCursor.current,again.queue.current);assert.equal(rec.didNotReplaceQueueWhenDenied,true);for(const audio of [rec.resumed,rec.otherProvider,rec.local]){assert.equal(audio.backend,'bridge-pcm');assert(Math.abs(audio.hz-audio.expected)<20)}
body+=`<section><h2>旧 GPUI：拒绝不会换曲，重新登录后仍是选中的重复项</h2><div>${card(old,'gpui-account-denied','原账号授权缺失')}${card(old,'gpui-recovered-duplicate','授权恢复后由原包重新解析')}</div></section>`
fs.writeFileSync(path.join(migrated,'index.html'),`<!doctype html><meta charset=utf-8><title>旧队列与断点</title><style>body{font:16px/1.5 system-ui;max-width:1460px;margin:3vw auto;color:#1c2028;background:#f5f5f2}section{margin:2.4em 0}section div{display:grid;grid-template-columns:minmax(350px,2fr) 3fr;align-items:center;gap:12px}figure{margin:0}img{display:block;width:100%;height:auto}figcaption{padding:.4em 0;color:#505763}</style><h1>旧队列：同名不等于同一项</h1><p>原版组件使用原库与会话仓库的真实读回数据。GPUI 使用单独的原生资料，以虚拟音频 Bridge 验证录音；点击图片查看原尺寸。</p>${body}<p><a href="sql-first/receipt.json">SQL 首次读回</a> · <a href="sql-used/receipt.json">原生断点不被覆盖</a> · <a href="${rel(path.join(old,'recovery-receipt.json'))}">授权拒绝、三段音频与重复项读回</a></p>`)
console.log(JSON.stringify({checks,adoptedOnce:saved.pausedAt,oldProfile:[rec.resumed.hz,rec.otherProvider.hz,rec.local.hz],secondRestart:again.position}))
