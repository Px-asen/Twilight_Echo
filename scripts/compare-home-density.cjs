'use strict'
const fs = require('node:fs'), path = require('node:path'), assert = require('node:assert/strict')
const [source, native] = process.argv.slice(2, 4).map(p => path.resolve(p))
const read = p => JSON.parse(fs.readFileSync(p, 'utf8'))
const a = read(path.join(source, 'receipt.json')), b = read(path.join(native, 'receipt.json'))
const records = []
assert.equal(b.records.length, b.restoreOnly ? 2 : 19)
for (const n of b.records) {
  const name=n.name, original=a.records.find(r=>r.name===name);assert(original,name)
  const s=original.state
  assert.deepEqual(n.viewport, s.viewport); assert.equal(n.compact, s.density === 'compact'); assert.equal(n.sidebar, s.sidebar)
  const geometry = []
  const compare = (id, rect) => { const actual = n.elements[id]?.[0]; assert(actual, `${name}/${id}`); geometry.push({ id, source: rect, native: actual, delta: actual.map((v,i) => v-rect[i]) }) }
  if (name.endsWith('-top')) {
    // The existing hero marker is an absolute inset canvas inside the 1px
    // card border; DOM getBoundingClientRect includes that border.
    const content = n.elements['appearance-local-home-card']?.[0]
    assert(content, name + '/hero content bounds')
    const borderBox = [content[0]-1,content[1]-1,content[2]+2,content[3]+2]
    geometry.push({id:'hero-border-box',source:s.hero.rect,native:borderBox,nativeContent:content,delta:borderBox.map((v,i)=>v-s.hero.rect[i])})
  }
  if (name.endsWith('-recent')) {
    const columns = s.recent.gridTemplateColumns.split(' ').length
    s.cards.forEach((c, i) => {
      assert.equal(n.values[`home-recent-${i}-cover`].track, c.id)
      assert.equal(n.values[`home-recent-${i}-cover`].columns, columns)
      for (const k of ['card', 'cover', 'name', 'artist']) compare(`home-recent-${i}${k==='card'?'':'-'+k}`, c[k].rect)
    })
  }
  if (name.endsWith('-albums')) {
    const columns = s.gallery.gridTemplateColumns.split(' ').length
    compare('home-gallery-grid', s.gallery.rect)
    s.albums.forEach((c,i) => {
      assert.equal(n.values[`home-gallery-${i}-cover`].columns, columns)
      for (const k of ['tile', 'cover', 'name', 'artist']) compare(`home-gallery-${i}${k==='tile'?'':'-'+k}`, c[k].rect)
    })
  }
  records.push({name, geometry, maxGeometry:Math.max(...geometry.flatMap(g=>g.delta.map(Math.abs)))})
}
if(!b.restoreOnly)for (const [actual, original] of [[b.recentQueue,a.queues[0]], [b.albumQueue,a.queues[1]]]) { assert.deepEqual(actual.ids, original.ids); assert.equal(actual.index, original.index) }
fs.writeFileSync(path.join(native,'comparison.json'),JSON.stringify({records,queues:!b.restoreOnly},null,2))
console.log(JSON.stringify(records.map(({name,maxGeometry})=>({name,maxGeometry})),null,2))
if(records.some(r=>r.maxGeometry>2))process.exitCode=1
