'use strict'
const http = require('node:http')
const password = 'only-for-local-nas'
const auth = 'Basic ' + Buffer.from('nas-fixture:' + password).toString('base64')
function wave() {
  const duration = 18,
    rate = 48000,
    bytes = rate * duration * 2,
    b = Buffer.alloc(44 + bytes)
  b.write('RIFF')
  b.writeUInt32LE(36 + bytes, 4)
  b.write('WAVEfmt ', 8)
  b.writeUInt32LE(16, 16)
  b.writeUInt16LE(1, 20)
  b.writeUInt16LE(1, 22)
  b.writeUInt32LE(rate, 24)
  b.writeUInt32LE(rate * 2, 28)
  b.writeUInt16LE(2, 32)
  b.writeUInt16LE(16, 34)
  b.write('data', 36)
  b.writeUInt32LE(bytes, 40)
  for (let n = 0; n < rate * duration; n++)
    b.writeInt16LE(Math.round(7000 * Math.sin((n * 440 * 2 * Math.PI) / rate)), 44 + n * 2)
  return b
}
async function serve() {
  const sample = wave(),
    dirs = new Set(['/', '/Archive', '/Archive/Bonus', '/Other']),
    files = new Set([
      ...Array.from(
        { length: 205 },
        (_, i) => '/Archive/Track_' + String(i + 1).padStart(3, '0') + '.wav'
      ),
      '/Archive/Bonus/Encore.wav',
      '/Other/Other.wav'
    ])
  const methods = {},
    seen = new Set()
  function item(p) {
    const dir = dirs.has(p),
      href = p + (dir && p !== '/' ? '/' : '')
    return `<D:response><D:href>${href}</D:href><D:propstat><D:prop><D:displayname>${p.split('/').pop() || 'root'}</D:displayname><D:resourcetype>${dir ? '<D:collection/>' : ''}</D:resourcetype><D:getcontenttype>${dir ? 'httpd/unix-directory' : 'audio/wav'}</D:getcontenttype><D:getcontentlength>${dir ? 0 : sample.length}</D:getcontentlength><D:getlastmodified>Tue, 17 Nov 2026 08:00:00 GMT</D:getlastmodified></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>`
  }
  const server = http.createServer((req, res) => {
    const p =
      decodeURIComponent(new URL(req.url, 'http://localhost').pathname).replace(/\/+$/, '') || '/'
    methods[req.method] = (methods[req.method] || 0) + 1
    if (req.headers.authorization !== auth) {
      res.writeHead(401, { 'www-authenticate': 'Basic realm="local QA NAS"' }).end()
      return
    }
    if (!dirs.has(p) && !files.has(p)) {
      res.writeHead(404).end()
      return
    }
    if (req.method === 'PROPFIND') {
      req.resume()
      const child = [...dirs, ...files].filter(
        (x) => x !== '/' && x.slice(0, x.lastIndexOf('/')) === (p === '/' ? '' : p)
      )
      const rows = [p, ...(req.headers.depth === '0' ? [] : child)]
      res
        .writeHead(207, { 'content-type': 'application/xml;charset=utf-8', DAV: '1,2' })
        .end(
          '<?xml version="1.0" encoding="UTF-8"?><D:multistatus xmlns:D="DAV:">' +
            rows.map(item).join('') +
            '</D:multistatus>'
        )
      return
    }
    if (req.method === 'OPTIONS') {
      res.writeHead(200, { DAV: '1,2', allow: 'OPTIONS, GET, HEAD, PROPFIND' }).end()
      return
    }
    if ((req.method === 'GET' || req.method === 'HEAD') && files.has(p)) {
      seen.add(p)
      const range = /^bytes=(\d+)-(\d*)$/.exec(String(req.headers.range || ''))
      let start = 0,
        end = sample.length - 1
      if (range) {
        start = Number(range[1])
        end = range[2] ? Math.min(end, Number(range[2])) : end
      }
      if (start > end) {
        res.writeHead(416, { 'content-range': 'bytes */' + sample.length }).end()
        return
      }
      res
        .writeHead(range ? 206 : 200, {
          'content-length': end - start + 1,
          'content-type': 'audio/wav',
          'accept-ranges': 'bytes',
          ...(range ? { 'content-range': `bytes ${start}-${end}/${sample.length}` } : {})
        })
        .end(req.method === 'HEAD' ? undefined : sample.subarray(start, end + 1))
      return
    }
    res.writeHead(405).end()
  })
  await new Promise((r) => server.listen(0, '127.0.0.1', r))
  return {
    port: server.address().port,
    report: () => ({ methods, files: files.size, requestedFiles: [...seen] }),
    close: () => new Promise((r) => server.close(r))
  }
}
module.exports = { serve, password }
