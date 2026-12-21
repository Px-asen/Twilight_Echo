const assert = require('node:assert/strict')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const test = require('node:test')
const { stageNativeAudio, verifyShaderDelivery, verifyExtractedPayload } = require('./package-gpui-windows.cjs')
const { createMinimalPe } = require('./pe-fixture.cjs')

test('GPUI requires both ASIO architectures beside the engine and in the manifest', (t) => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'twilight-asio-stage-'))
  t.after(() => {
    assert.equal(path.dirname(fs.realpathSync(root)), fs.realpathSync(os.tmpdir()))
    fs.rmSync(root, { recursive: true })
  })
  const audio = path.join(root, 'resources', 'audio-engine')
  const dest = path.join(root, 'package')
  fs.mkdirSync(audio, { recursive: true })
  const x86 = 'twilight-asio-helper-x86.exe'
  const x64 = 'twilight-asio-helper.exe'
  for (const file of [x64, 'twilight-audio-engine.dll', 'libtwilight-soxr.dll', 'msvcp140.dll',
    'vcruntime140.dll', 'vcruntime140_1.dll', 'twilight-vst3-scanner.exe', 'twilight-vst3-host.exe',
    'twilight-crash-helper.exe', 'twilight-crash-helper-x86.exe'])
    fs.writeFileSync(path.join(audio, file), createMinimalPe())
  const stage = () => stageNativeAudio(audio, dest)
  assert.throws(stage, /Missing required ASIO x86 helper/)
  fs.writeFileSync(path.join(audio, x86), createMinimalPe())
  assert.throws(stage, /must be a Windows x86 PE/)
  const helper = createMinimalPe({ machine: 0x14c })
  fs.writeFileSync(path.join(audio, x86), helper)
  const manifest = (files) => fs.writeFileSync(path.join(audio, 'audio-capabilities.json'),
    JSON.stringify({ nativeArtifacts: files.map((file) => ({ path: file, bytes: fs.statSync(path.join(audio, file)).size })) }))
  manifest([x64])
  assert.throws(stage, /stale audio capability entry: twilight-asio-helper-x86/)
  manifest([x64, x86])
  stage()
  assert.deepEqual(fs.readFileSync(path.join(dest, x86)), helper)
  assert.ok(fs.existsSync(path.join(dest, x64)))
})

test('portable packaging rejects a local-only shader launch even if the window drew', () => {
  assert.throws(() => verifyShaderDelivery({ hiddenWindowDrawn: true }), /embedded Windows shaders/)
  assert.throws(
    () => verifyShaderDelivery({ hiddenWindowDrawn: true, shaderDelivery: 'runtime-hlsl' }),
    /without runtime_shaders/
  )
  assert.doesNotThrow(() =>
    verifyShaderDelivery({ hiddenWindowDrawn: true, shaderDelivery: 'embedded-dxbc' })
  )
})

test('portable payload verification rejects missing, extra and altered archive files', (t) => {
  const scratch = fs.mkdtempSync(path.join(os.tmpdir(), 'twilight-payload-test-'))
  t.after(() => {
    assert.equal(path.dirname(fs.realpathSync(scratch)), fs.realpathSync(os.tmpdir()))
    fs.rmSync(scratch, { recursive: true })
  })
  const staged = path.join(scratch, 'staged')
  const extracted = path.join(scratch, 'extracted')
  fs.mkdirSync(path.join(staged, 'resources'), { recursive: true })
  fs.writeFileSync(path.join(staged, 'player.exe'), 'candidate')
  fs.writeFileSync(path.join(staged, 'resources', 'plugin.json'), '{}')
  fs.cpSync(staged, extracted, { recursive: true })
  assert.equal(verifyExtractedPayload(staged, extracted), 2)

  const resource = path.join(extracted, 'resources', 'plugin.json')
  fs.writeFileSync(resource, '[]')
  assert.throws(() => verifyExtractedPayload(staged, extracted), /content differs/)
  fs.rmSync(resource)
  assert.throws(() => verifyExtractedPayload(staged, extracted), /inventory differs/)
  fs.writeFileSync(resource, '{}')
  fs.writeFileSync(path.join(extracted, 'extra.dll'), 'unexpected')
  assert.throws(() => verifyExtractedPayload(staged, extracted), /inventory differs/)
})
