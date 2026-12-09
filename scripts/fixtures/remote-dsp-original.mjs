// Interoperability acceptance using the independently maintained Electron source.
import assert from 'node:assert/strict'
import { mkdir, writeFile } from 'node:fs/promises'
import { resolve, join } from 'node:path'
import { pathToFileURL } from 'node:url'

const [mode, sourceRoot, directory, archive] = process.argv.slice(2)
assert.ok(mode === 'export' || mode === 'import')
assert.ok(sourceRoot && directory)
const source = relative => pathToFileURL(join(resolve(sourceRoot), relative)).href
await import(source('src/adapters-node/index.ts'))
const { DspAssetLibrary } = await import(source('src/main/dsp/dspAssetLibrary.ts'))
const { createDspProfile, exportDspProfileArchive, importDspProfileArchive } = await import(source('src/main/dsp/dspProfileArchive.ts'))
const { createDspFactoryScene } = await import(source('src/shared/dspGraph.ts'))
const { parseCorrectionProfileFile } = await import(source('src/core/audio/correctionProfile.ts'))
const out = resolve(directory)
await mkdir(out, { recursive: true })
const assets = new DspAssetLibrary(join(out, `${mode}-assets`))
await assets.initialize()
if (mode === 'export') {
  const file = join(out, 'original.apo')
  await writeFile(file, 'Preamp: -5 dB\nFilter: ON PK Fc 1200 Hz Gain 1 dB Q 1.1\n')
  const asset = await assets.importFile({kind: 'correctionProfile', sourcePath: file, fileName: 'original.apo', name: 'Original portable correction'})
  const scene = createDspFactoryScene('transparent', 'original-portable-scene')
  scene.name = '原版导出 · 便携校正'
  const correction = await parseCorrectionProfileFile(file)
  scene.graph.nodes.unshift({id: 'original-eq', type: 'equalizer', enabled: true, params: {correctionAssetId: asset.id, mode: 'parametric', preampDb: correction.preampDb, bands: correction.bands}})
  const profile = createDspProfile({name: 'Original portable profile', scenes: [scene], pinnedSceneId: scene.id, assetIds: [asset.id]})
  await exportDspProfileArchive({outputPath: join(out, 'original.tedsp'), profile}, assets)
  await writeFile(join(out, 'export.json'), JSON.stringify({passed: true, profile, asset}, null, 2))
} else {
  const imported = await importDspProfileArchive(resolve(archive), assets)
  for (const [name, preamp, frequency, gain, q] of [
    ['原版导出 · 便携校正', -5, 1200, 1, 1.1],
    ['远程创建 · 夜间校正', -4, 1000, 2, 1]
  ]) {
    const scene = imported.profile.scenes.find(s => s.name === name)
    assert.ok(scene, `Missing scene: ${name}`)
    const eq = scene.graph.nodes.find(n => n.type === 'equalizer' && n.params.correctionAssetId)
    assert.ok(eq, `Missing correction: ${name}`)
    assert.equal(eq.params.preampDb, preamp)
    const asset = await assets.get(eq.params.correctionAssetId)
    assert.ok(asset, `Missing correction asset: ${name}`)
    const correction = await parseCorrectionProfileFile(await assets.getPath(asset.id))
    assert.equal(correction.preampDb, preamp)
    assert.equal(correction.bands[0].frequency, frequency)
    assert.equal(correction.bands[0].gain, gain)
    assert.equal(correction.bands[0].q, q)
  }
  assert.equal(imported.importedAssets.length, 2)
  for (const scene of imported.profile.scenes) for (const node of scene.graph.nodes) {
    if (node.params.correctionAssetId) assert.ok(await assets.get(node.params.correctionAssetId))
  }
  await writeFile(join(out, 'readback.json'), JSON.stringify({passed: true, imported}, null, 2))
}
console.log(`Original DSP ${mode}: PASS`)
