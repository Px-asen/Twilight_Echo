'use strict'
// Offline inspection of PresentMon 2.3.0 --qpc_time_ms CSV, never screenshot timing.
const fs = require('node:fs')
const assert = require('node:assert/strict')

function parseCsv(text) {
  const rows = text.trim().replace(/^\uFEFF/, '').split(/\r?\n/).filter(Boolean).map(line =>
    Array.from(line.matchAll(/(?:^|,)(?:"((?:[^"]|"")*)"|([^",]*))/g),
      row => (row[1]?.replaceAll('""', '"') ?? row[2]).trim()))
  const header = rows.shift() ?? []
  for (const key of ['ProcessID', 'SwapChainAddress', 'CPUStartQPCTime', 'DisplayLatency', 'DisplayedTime', 'PresentMode']) {
    assert(header.includes(key), `Missing ${key}; collect the PresentMon 2.3.0 console CSV with --qpc_time_ms and display tracking enabled`)
  }
  return rows.map((fields, i) => {
    assert.equal(fields.length, header.length, `Invalid CSV row ${i + 2}`)
    const row = Object.fromEntries(header.map((key, index) => [key, fields[index]]))
    const pid = Number(row.ProcessID), startMs = Number(row.CPUStartQPCTime)
    assert(Number.isSafeInteger(pid) && pid > 0 && Number.isFinite(startMs) && startMs > 0 &&
      row.SwapChainAddress, `Invalid process/swap chain timestamp on row ${i + 2}`)
    const latency = Number(row.DisplayLatency), time = Number(row.DisplayedTime)
    const displayed = row.DisplayLatency === 'NA' && row.DisplayedTime === 'NA' ? null : startMs + latency
    assert(displayed === null || (row.DisplayLatency !== '' && Number.isFinite(latency) && latency >= 0 &&
      Number.isFinite(time) && time > 0), `Invalid display metrics on row ${i + 2}`)
    return { pid, chain: row.SwapChainAddress.toLowerCase(), mode: row.PresentMode, startMs, displayed }
  })
}

function validateInput(input) {
  assert(input?.completed === true && Array.isArray(input.sentQpcMs) &&
    input.sentQpcMs.length === input.eventCount && input.eventCount >= 2 &&
    input.sentQpcMs.every((n, i) => Number.isFinite(n) && (i === 0 || n > input.sentQpcMs[i - 1])) &&
    Number.isFinite(input.endQpcMs) && input.endQpcMs > input.sentQpcMs.at(-1),
  'A completed wheel receipt with monotonic QPC milliseconds is required')
  return [input.sentQpcMs[0], input.endQpcMs]
}

function inventory(rows, receipt) {
  const [from, until] = validateInput(receipt)
  const chains = new Map()
  for (const r of rows) {
    const presentedInWindow = r.startMs >= from && r.startMs <= until
    const displayedInWindow = r.displayed !== null && r.displayed >= from && r.displayed <= until
    if (!presentedInWindow && !displayedInWindow) continue
    const id = `${r.pid}:${r.chain}`
    if (!chains.has(id)) chains.set(id, { pid: r.pid, chain: r.chain, presented: 0, dropped: 0, displayedQpcMs: [], modes: {} })
    const s = chains.get(id)
    if (presentedInWindow) {
      s.presented++
      if (r.displayed === null) s.dropped++
    }
    if (displayedInWindow) {
      s.displayedQpcMs.push(r.displayed)
      s.modes[r.mode] = (s.modes[r.mode] ?? 0) + 1
    }
  }
  return Array.from(chains.values(), ({ displayedQpcMs, ...chain }) => ({
    ...chain, displayedQpcMs: [...new Set(displayedQpcMs)].sort((a, b) => a - b)
  })).sort((a, b) => b.displayedQpcMs.length - a.displayedQpcMs.length)
}

const percentile = (sorted, q) => sorted[Math.ceil(q * sorted.length) - 1]

function measure(rows, receipt, pid, chain) {
  const [from, until] = validateInput(receipt)
  assert(Number.isSafeInteger(pid) && pid > 0 && chain, 'Select the verified content PID and swap chain from inventory')
  const selected = inventory(rows, receipt).find(s => s.pid === pid && s.chain === chain.toLowerCase())
  assert(selected?.displayedQpcMs.length >= 2, 'Fewer than two displayed frames on the selected chain during the wheel interval; p95 is not available')
  const { displayedQpcMs: times, ...counts } = selected
  const between = times.slice(1).map((t, i) => t - times[i]).sort((a, b) => a - b)
  const inputBetween = receipt.sentQpcMs.slice(1).map((t, i) => t - receipt.sentQpcMs[i]).sort((a, b) => a - b)
  return {
    capture: 'PresentMon 2.3.0 displayed frames',
    ...counts,
    displayFrameCount: times.length,
    intervalCount: between.length,
    elapsedMs: until - from,
    intervalMs: { p50: percentile(between, 0.5), p95: percentile(between, 0.95), p99: percentile(between, 0.99), max: between.at(-1) },
    edgeGapsMs: { fromFirstInput: times[0] - from, toWindowEnd: until - times.at(-1) },
    input: { events: receipt.eventCount, wheelDelta: receipt.wheelDelta, targetCadenceMs: receipt.intervalMs,
      actualIntervalP95Ms: percentile(inputBetween, 0.95), maxActualIntervalMs: inputBetween.at(-1) }
  }
}

module.exports = { parseCsv, inventory, measure }
if (require.main === module) {
  const [command, csv, input, pid, chain] = process.argv.slice(2)
  const usage = 'node scripts/gpui-perf-presentmon.cjs inventory <presentmon.csv> <wheel.json>\n' +
    'node scripts/gpui-perf-presentmon.cjs measure <presentmon.csv> <wheel.json> <presenting-pid> <SwapChainAddress>'
  if (command === '--help') console.log(usage)
  else if (!csv || !input || !['inventory', 'measure'].includes(command)) throw Error(usage)
  else {
    const bytes = fs.readFileSync(csv)
    const text = bytes[0] === 0xff && bytes[1] === 0xfe ? bytes.toString('utf16le') : bytes.toString('utf8')
    const rows = parseCsv(text), receipt = JSON.parse(fs.readFileSync(input, 'utf8').replace(/^\uFEFF/, ''))
    const report = command === 'measure' ? measure(rows, receipt, Number(pid), chain) :
      inventory(rows, receipt).map(({ displayedQpcMs, ...rest }) => ({ ...rest, displayed: displayedQpcMs.length,
        firstDisplayedQpcMs: displayedQpcMs[0], lastDisplayedQpcMs: displayedQpcMs.at(-1) }))
    console.log(JSON.stringify(report, null, 2))
  }
}
