// Extend only the six-track isolated local search fixture, using the original database owner.
'use strict'
const fs = require('node:fs'),
  path = require('node:path'),
  { pathToFileURL } = require('node:url'),
  { PNG } = require('pngjs')
function portrait() {
  const w = 576,
    h = 420,
    png = new PNG({ width: w, height: h })
  const players = [
    [0.18, 0.48, 0.072],
    [0.39, 0.41, 0.068],
    [0.61, 0.46, 0.077],
    [0.81, 0.38, 0.064]
  ]
  for (let y = 0; y < h; y++)
    for (let x = 0; x < w; x++) {
      const u = x / w,
        v = y / h,
        light = Math.max(0, 1 - Math.hypot(u - 0.79, (v - 0.11) * 1.25)),
        grain = (Math.sin((x + 1) * 12.9898 + (y + 1) * 78.233) * 43758.5453) % 1
      let c = [34 + 66 * light, 63 + 49 * light, 78 + 28 * light].map((z) => z + grain * 5)
      if (Math.hypot((u - 0.8) * w, (v - 0.2) * h) < h * 0.102) c = [246, 187, 113]
      for (const [cx, cy, r] of players) {
        const dx = (u - cx) * 1.31,
          dy = v - cy
        if (
          Math.hypot(dx, dy) < r ||
          (v > cy + r * 0.9 &&
            ((dx / (r * 1.7)) ** 2 + ((dy - r * 3.75) / (r * 3.2)) ** 2 < 1 ||
              (Math.abs(dx) < r * 0.78 && v > cy + r * 3.5)))
        )
          c = [22 + u * 13, 32 + u * 11, 39 + u * 10]
        if (
          v > cy + r * 2.1 &&
          v < cy + r * 5.2 &&
          Math.abs(dx + (v - cy - r * 3.6) * 0.19) < 0.0025
        )
          c = [213, 161, 102]
      }
      if (v > 0.89) c = c.map((z) => z * 0.81)
      png.data.set(
        [...c.map((z) => Math.max(0, Math.min(255, Math.round(z)))), 255],
        (y * w + x) * 4
      )
    }
  return PNG.sync.write(png)
}
const biography =
  'Echo Quartet 从海岸的排练室开始，以弦乐和人声记录潮汐的节奏。首张作品《Night Garden》收录了 Night Bloom 与 Night Rain。'
module.exports = { biography }
async function main() {
  const [root, out] = process.argv.slice(2)
  const { LibraryDatabase } = await import(
    pathToFileURL(path.join(root, 'src/main/library/libraryDatabase.ts')).href
  )
  const profile = path.join(out, 'fixture-legacy', 'music-library.sqlite'),
    ref = path.join(out, 'electron-profile', 'music-library.sqlite')
  if (
    !fs.existsSync(profile) ||
    !fs.existsSync(ref) ||
    !fs.existsSync(path.join(out, 'fixture-music'))
  )
    throw Error('Create the isolated six-track search catalog before adding artist evidence')
  const db = new LibraryDatabase(profile)
  const png = portrait(),
    data = 'data:image/png;base64,' + png.toString('base64')
  fs.writeFileSync(path.join(out, 'artist-portrait.png'), png)
  try {
    while (db.catalogStatus().localPending) db.catalogAdvance(200)
    const rows = (name) =>
      db.catalogQuery({
        kind: 'artist',
        source: 'local',
        artistName: name,
        context: { type: 'collection', collection: 'artists', id: name },
        limit: 20
      }).items
    const refs = rows('Echo Quartet').sort(
      (a, b) => b.sourceCount - a.sourceCount || (a.id < b.id ? -1 : 1)
    )
    const [a, other] = refs
    if (refs.length !== 2)
      throw Error('Expected the two original, distinct Echo Quartet catalog identities')
    const detail = () => db.metadataDetail(a.id, 'zh-Hans')
    db.metadataOverride(
      {
        entityId: a.id,
        revision: detail().revision,
        language: 'zh-Hans',
        mode: 'value',
        value: biography
      },
      1200
    )
    db.metadataArtworkOverride(
      {
        entityId: a.id,
        revision: detail().revision,
        language: 'zh-Hans',
        mode: 'value',
        dataUrl: data
      },
      1201
    )
    db.metadataOverride(
      {
        entityId: other.id,
        revision: db.metadataDetail(other.id, 'zh-Hans').revision,
        language: 'zh-Hans',
        mode: 'value',
        value: '另一条同名来源的私人笔记。'
      },
      1202
    )
    if (detail().manualArtwork?.width !== 576)
      throw Error('The persisted source portrait did not decode')
    fs.writeFileSync(
      path.join(out, 'artist-fixture.json'),
      JSON.stringify(
        {
          id: a.id,
          other: other.id,
          revision: detail().revision,
          biography,
          dimensions: [576, 420]
        },
        null,
        2
      )
    )
  } finally {
    db.close()
  }
  fs.copyFileSync(profile, ref)
}
if (require.main === module)
  main().catch((e) => {
    console.error(e)
    process.exitCode = 1
  })
