const test = require('node:test')
const assert = require('node:assert/strict')
const { mkdtempSync, writeFileSync, rmSync } = require('node:fs')
const { tmpdir } = require('node:os')
const { join, resolve } = require('node:path')

// Explicit path keeps this check independent of the installed/staged player.
const native = require(resolve(process.env.TWILIGHT_BRIDGE_TEST_ADDON || 'resources/audio-engine/twilight_audio_node.node'))
const status = () => {
  const value = native.GetDspGraphStatus()
  return typeof value === 'string' ? JSON.parse(value) : value
}

function tone(path, seconds, amplitude = 8192) {
  const rate = 44100, count = rate * seconds
  const wav = Buffer.alloc(44 + count * 4)
  wav.write('RIFF'); wav.writeUInt32LE(wav.length - 8, 4); wav.write('WAVEfmt ', 8); wav.writeUInt32LE(16, 16)
  wav.writeUInt16LE(1, 20); wav.writeUInt16LE(2, 22); wav.writeUInt32LE(rate, 24)
  wav.writeUInt32LE(rate * 4, 28); wav.writeUInt16LE(4, 32); wav.writeUInt16LE(16, 34)
  wav.write('data', 36); wav.writeUInt32LE(count * 4, 40)
  for (let n = 0; n < count; n++) for (let c = 0; c < 2; c++)
    wav.writeInt16LE(Math.round(Math.sin(n * 2 * Math.PI * 1000 / rate) * amplitude), 44 + (n * 2 + c) * 2)
  writeFileSync(path, wav)
}

test('real Core decode/DSP feeds pull-clocked PCM; pause/seek/stop isolate generations', () => {
  const dir = mkdtempSync(join(tmpdir(), 'twilight-bridge-capture-'))
  try {
    const path = join(dir, 'tone.wav'); tone(path, 3)
    native.SetOutputBackend('bridge-pcm'); native.SetOutputDevice('48000/2'); native.SetVolume(1)
    const rms = (db) => {
      native.Stop()
      native.SetOutputConfig(JSON.stringify({ pcmToDsdMode: 'dsd64' })) // local DSD profile must not escape to hardware
      native.SetDspConfig(JSON.stringify({ dspEnabled: true, eqEnabled: true, eqPreamp: db, fftEnabled: false,
        dsdRoute: { enabled: true, backend: 'asio', device: 'do-not-open-a-local-driver' } }))
      native.Play(path)
      let sum = 0, samples = 0
      for (let n = 0; n < 15; n++) {
        const block = native.PullBridgePcm(2048)
        assert.equal(block.sampleRate, 48000); assert.equal(block.channels, 2)
        assert.equal(block.pcm.length, block.frames * 8)
        if (n > 2) for (let i = 0; i < block.pcm.length; i += 4) { sum += block.pcm.readFloatLE(i) ** 2; samples++ }
      }
      return Math.sqrt(sum / samples)
    }
    const unity = rms(0), processed = rms(-6)
    assert.ok(unity > .1); assert.ok(processed / unity > .48 && processed / unity < .53, `${processed / unity}`)
    const before = native.PullBridgePcm(128)
    native.Pause()
    const paused = native.PullBridgePcm(128)
    assert.ok(paused.generation > before.generation); assert.equal(paused.playing, false); assert.equal(paused.frames, 0)
    native.Pause(); native.Seek(1.5)
    const sought = native.PullBridgePcm(128)
    assert.ok(sought.generation > paused.generation); assert.ok(sought.frames > 0)
    native.Stop()
    const stopped = native.PullBridgePcm(128)
    assert.ok(stopped.generation > sought.generation); assert.equal(stopped.frames, 0)
    assert.throws(() => native.PullBridgePcm(4096))
  } finally { native.Stop(); rmSync(dir, { recursive: true, force: true }) }
})

test('output meter follows audible PCM independently of FFT and the rack', async () => {
  const dir = mkdtempSync(join(tmpdir(), 'twilight-output-meter-'))
  try {
    const path = join(dir, 'tone.wav'); tone(path, 9)
    native.SetOutputBackend('bridge-pcm'); native.SetOutputDevice('48000/2'); native.SetVolume(1)
    const play = (revision, nodes) => {
      native.ApplyDspState(revision, JSON.stringify({ revision, processing: { dspEnabled: true, fftEnabled: false },
        graph: { version: 1, enabled: true, bypassAll: false, nodes }, mode: 'replace' }))
      native.Play(path)
    }
    native.SetVisualizationDemand(false)
    play(10, [])
    // The decoder runs on a separate thread. Pace the pull clock so that a
    // scheduling-dependent underrun cannot insert silence in either recording.
    const pull = async (index) => {
      if (index % 5 === 0) await new Promise(resolve => setTimeout(resolve, 10))
      return native.PullBridgePcm(2048).pcm
    }
    const reference = []
    for (let i = 0; i < 90; ++i) reference.push(await pull(i))
    assert.equal(status().meter, null)
    native.Stop(); native.SetVisualizationDemand(true)
    for (const revision of [11, 12]) {
      play(revision, revision === 11 ? [] : [{ id: 'meter-main', type: 'meter', enabled: true, params: {} }])
      for (const [index, pcm] of reference.entries()) {
        assert.ok(pcm.equals(await pull(index)), `PCM changed at block ${index}`)
        if (index === 0) assert.equal(status().meter.momentaryLufs, null)
        if (index === 10) {
          const meter = status().meter
          assert.ok(Number.isFinite(meter.momentaryLufs)); assert.equal(meter.shortTermLufs, null)
          assert.equal(meter.loudnessRangeLu, null)
        }
      }
      const snapshot = status(), m = snapshot.meter
      assert.equal(snapshot.revision, revision); assert.ok(m.updatedAt > 0)
      for (const value of [m.momentaryLufs, m.shortTermLufs, m.integratedLufs, m.truePeakDb])
        assert.ok(Math.abs(value + 12.04) < 0.12, JSON.stringify(m))
      assert.equal(m.correlation, 1); assert.equal(m.loudnessRangeLu, 0); assert.equal(m.clipCount, 0)
      if (revision === 12) {
        assert.ok(snapshot.averageProcessMs > 0); assert.ok(snapshot.nodes[0].averageProcessMs > 0)
        assert.ok(snapshot.nodes[0].processCalls >= 90)
      } else assert.equal(snapshot.averageProcessMs, undefined)
      native.Pause(); assert.deepEqual(status().meter, m)
      native.Pause(); native.Seek(1); assert.equal(status().meter, null)
      for (let i = 0; i < 5 && !status().meter; ++i) await pull(0)
      assert.equal(status().meter.integratedLufs, null)
      native.Stop(); assert.equal(status().meter, null)
    }
    play(13, [{ id: 'boost', type: 'equalizer', enabled: true, params: { preampDb: 18 } }])
    native.PullBridgePcm(2048)
    assert.ok(status().meter.clipCount > 0)
    native.Stop(); tone(path, 6, 0); play(14, [])
    for (let i = 0; i < 90; ++i) await pull(i)
    const silent = status().meter
    assert.equal(silent.truePeakDb, null); assert.equal(silent.integratedLufs, null)
    assert.equal(silent.correlation, null); assert.equal(silent.clipCount, 0)
  } finally { native.Stop(); native.SetVolume(1); rmSync(dir, { recursive: true, force: true }) }
})
