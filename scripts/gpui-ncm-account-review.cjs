'use strict'
// Compare actual reference components against the complete GPUI window, and validate
// the two acoustic identities and ordered occurrence list before publishing the sheet.
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict')
const [reference,native]=process.argv.slice(2).map(p=>path.resolve(p)),read=(p,n)=>JSON.parse(fs.readFileSync(path.join(p,n)))
const rr=read(reference,'receipt.json'),r=read(native,'receipt.json'),failure=read(native,'failure-queue.json'),retry=read(native,'retry-pcm.json')
assert.equal(rr.loggedIn,false);assert(r.loginSessionWasStored&&r.logoutRemovedStoredSession);assert.equal(r.version,'1.1.4');assert.deepEqual(failure.queueBefore,failure.queueAfter);assert.deepEqual(failure.queueBefore.items,retry.queue.items);assert.equal(retry.queue.current,failure.queueBefore.items[2].entry)
for(const [p,id,hz] of [[r.pcm,'ncm:502',660],[r.retry,'ncm:503',880]]){assert.equal(p.track,id);assert.equal(p.backend,'bridge-pcm');assert(p.frames>=8192&&p.peak>.005&&Math.abs(p.frequency-hz)<15)}
const table=[['01-account','授权须知'],['02-pending-qr','脱敏二维码（仅本机）'],['03-signed-in','登录后资料'],['04-results','同名结果与音源身份'],['05-selected','点击第二首'],['07-confirm-logout','退出前确认'],['08-signed-out','退出后的账号状态']]
const ref=path.relative(native,reference).split(path.sep).join('/')
for(const [name] of table){for(const root of [native,reference])assert(fs.existsSync(path.join(root,name+'.png')))}
const cells=(dir,n)=>`<a href="${dir}${n}.png"><img src="${dir}${n}.png" loading="lazy"></a>`
fs.writeFileSync(path.join(native,'index.html'),`<!doctype html><html lang="zh-CN"><meta charset=utf-8><title>网易云 1.1.4 · 登录到播放</title><style>body{max-width:1450px;margin:3% auto;background:#f5f4f0;color:#182022;font:16px/1.6 system-ui}h1,h2{line-height:1.2}h2{font-size:20px}article{margin:2rem 0}section{display:grid;grid-template-columns:1fr 1fr;gap:10px}img{width:100%;display:block}a{color:#155c66}</style><h1>网易云 1.1.4：账号、选歌与实际声音</h1><p>左：原版 LoginPage 和 StreamingSearch 内容窗口；右：完整 GPUI 主窗。界面截图用于核对状态，音频由 Bridge PCM 实测，不使用物理声卡。<a href="receipt.json">原生回执</a> · <a href="${ref}/receipt.json">原版回执</a></p>${table.map(([n,title])=>`<article><h2>${title}</h2><section>${cells(ref+'/',n)}${cells('',n)}</section></article>`).join('')}<h2>原生媒体失败与保留队列重试</h2><section>${cells('','06-media-failed')}${cells('','06-retry-playing')}</section><p><a href="failure-queue.json">失败前后队列</a> · <a href="retry-pcm.json">重试声音与 occurrence</a></p></html>`)
console.log(`7 paired states and 2 native failure/retry frames; ${r.pcm.frequency} Hz, ${r.retry.frequency} Hz.`)

