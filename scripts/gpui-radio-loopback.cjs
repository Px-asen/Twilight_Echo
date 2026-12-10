'use strict'
// Both reference clients get the same wire directory and recordings. No DNS, device or credential.
const http = require('node:http'),
  fs = require('node:fs'),
  path = require('node:path'),
  { spawn } = require('node:child_process')
const [dir, cmd, ...args] = process.argv.slice(2)
if (!cmd) throw Error('expected trace folder and child command')
fs.mkdirSync(dir, { recursive: true })
function wav(hz) {
  const sampleRate = 48000,
    frames = sampleRate * 24,
    bytes = Buffer.alloc(44 + frames * 2)
  bytes.write('RIFF')
  bytes.writeUInt32LE(bytes.length - 8, 4)
  bytes.write('WAVEfmt ', 8)
  bytes.writeUInt32LE(16, 16)
  bytes.writeUInt16LE(1, 20)
  bytes.writeUInt16LE(1, 22)
  bytes.writeUInt32LE(sampleRate, 24)
  bytes.writeUInt32LE(sampleRate * 2, 28)
  bytes.writeUInt16LE(2, 32)
  bytes.writeUInt16LE(16, 34)
  bytes.write('data', 36)
  bytes.writeUInt32LE(frames * 2, 40)
  for (let i = 0; i < frames; i++)
    bytes.writeInt16LE(
      Math.round(10000 * Math.sin((i * 2 * Math.PI * hz) / sampleRate)),
      44 + i * 2
    )
  return bytes
}
const a = wav(330),
  b = wav(660)
const server = http.createServer(async (q, r) => {
  const base = 'http://127.0.0.1:' + server.address().port,
    url = new URL(q.url, base)
  fs.appendFileSync(
    path.join(dir, 'requests.ndjson'),
    JSON.stringify({
      method: q.method,
      path: url.pathname,
      query: Object.fromEntries(url.searchParams),
      range: q.headers.range
    }) + '\n'
  )
  if (url.pathname.startsWith('/json/stations/byname/')) {
    const term = decodeURIComponent(url.pathname.split('/').pop())
    if (url.searchParams.get('limit') !== '20') {
      r.writeHead(400)
      return r.end()
    }
    if (term.startsWith('slow')) await new Promise((f) => setTimeout(f, 3200))
    const rows =
      term === 'empty'
        ? []
        : [
            {
              name: term === 'coast' ? '同名海岸 FM' : '迟到的旧结果',
              stationuuid: term === 'coast' ? 'north' : 'expired',
              url_resolved: base + '/Coast.wav',
              country: 'China',
              countrycode: 'CN',
              codec: 'PCM',
              bitrate: 768,
              homepage: base + '/north',
              tags: 'coast,jazz',
              votes: 120
            },
            { name: '无效', stationuuid: 'bad', url: 'file:///not-a-station' }
          ]
    fs.appendFileSync(
      path.join(dir, 'responses.ndjson'),
      JSON.stringify({ term, count: rows.length }) + '\n'
    )
    r.setHeader('content-type', 'application/json; charset=utf-8')
    return r.end(JSON.stringify(rows))
  }
  const data = {
    '/Coast.wav': a,
    '/coast.wav': b,
    '/spare.wav': a,
    '/broken.wav': Buffer.from('not an audio stream')
  }[url.pathname]
  if (!data) {
    r.writeHead(404)
    return r.end()
  }
  const range = /^bytes=(\d+)-(\d*)$/.exec(q.headers.range || ''),
    lo = range ? Number(range[1]) : 0,
    hi = range && range[2] ? Math.min(+range[2], data.length - 1) : data.length - 1
  if (lo > hi) {
    r.writeHead(416)
    return r.end()
  }
  const hdr = {
    'content-type': 'audio/wav',
    'content-length': hi - lo + 1,
    'accept-ranges': 'bytes'
  }
  if (range) hdr['content-range'] = 'bytes ' + lo + '-' + hi + '/' + data.length
  r.writeHead(range ? 206 : 200, hdr)
  r.end(data.subarray(lo, hi + 1))
})
server.listen(0, '127.0.0.1', async () => {
  const opts = {
    windowsHide: true,
    stdio: 'inherit',
    env: {
      ...process.env,
      TWILIGHT_TEST_RADIO_BASE: 'http://127.0.0.1:' + server.address().port,
      NO_PROXY: 'localhost,127.0.0.1'
    }
  }
  const both = args.at(-1) === '--cold-reopen'
  if (both) args.pop()
  const run = (a) =>
    new Promise((resolve, reject) => {
      const child = spawn(cmd, a, opts)
      child.once('error', reject)
      child.once('exit', (code) => resolve(code ?? 1))
    })
  try {
    let code = await run(args)
    if (code === 0 && both) code = await run([...args, '--reopen'])
    process.exitCode = code
  } catch (e) {
    console.error(e)
    process.exitCode = 1
  } finally {
    server.close()
  }
})
