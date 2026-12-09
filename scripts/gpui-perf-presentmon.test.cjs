'use strict'
const assert = require('node:assert/strict')
const test = require('node:test')
const { parseCsv, inventory, measure } = require('./gpui-perf-presentmon.cjs')

const header = 'Application,ProcessID,SwapChainAddress,PresentMode,CPUStartQPCTime,DisplayLatency,DisplayedTime'
const raw = [
  header,
  'gpui.exe,100,0xA,Composed: Flip,999,2,16', // submitted before input, displayed inside it
  'gpui.exe,100,0xA,Composed: Flip,1030,4,33',
  'gpui.exe,100,0xA,Composed: Flip,1040,NA,NA',
  'gpui.exe,100,0xA,Composed: Flip,1069,1,36',
  'gpui.exe,100,0xA,Composed: Flip,1098,4,12', // displayed after the window
  '"other, app",200,0xB,Composed: Flip,1050,2,16',
].join('\r\n')
const input = { completed: true, sentQpcMs: [1000, 1033, 1066], eventCount: 3,
  endQpcMs: 1100, intervalMs: 33, wheelDelta: -120 }

test('counts only the chosen content chain and measures gaps at display time', () => {
  const rows = parseCsv(raw)
  assert.deepEqual(inventory(rows, input).map(s => s.pid), [100, 200])
  const report = measure(rows, input, 100, '0xA')
  assert.equal(report.presented, 4)
  assert.equal(report.dropped, 1)
  assert.equal(report.displayFrameCount, 3)
  assert.deepEqual(report.intervalMs, { p50: 33, p95: 36, p99: 36, max: 36 })
  assert.deepEqual(report.edgeGapsMs, { fromFirstInput: 1, toWindowEnd: 30 })
  assert.equal(report.input.actualIntervalP95Ms, 33)
})
test('rejects wrong timestamp units, invalid wheel intervals and unobserved display chains', () => {
  assert.throws(() => parseCsv(raw.replace('CPUStartQPCTime', 'CPUStartQPC')), /Missing CPUStartQPCTime/)
  const rows = parseCsv(raw)
  assert.throws(() => inventory(rows, { ...input, sentQpcMs: [1000, 1033, 1033] }), /monotonic/)
  assert.throws(() => measure(rows, input, 200, '0xB'), /Fewer than two displayed frames/)
})
