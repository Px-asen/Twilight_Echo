const assert = require('node:assert/strict')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const test = require('node:test')
const { verifyShaderDelivery, verifyExtractedPayload } = require('./package-gpui-windows.cjs')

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
