'use strict'
// A 24-bit / 48 kHz mono FLAC with one constant-sample frame, shared by both hosts.
function flac() {
  const stream = Buffer.alloc(34)
  stream.writeUInt16BE(4096)
  stream.writeUInt16BE(4096, 2)
  stream.writeBigUInt64BE((48000n << 44n) | (23n << 36n) | 4096n, 10)
  const crc = (bytes, poly, bits) => {
    let value = 0
    for (const b of bytes) {
      value ^= b << (bits - 8)
      for (let i = 0; i < 8; i++)
        value = ((value << 1) ^ (value & (1 << (bits - 1)) ? poly : 0)) & ((1 << bits) - 1)
    }
    return value
  }
  const head = Buffer.from([0xff, 0xf8, 0xca, 0x0c, 0])
  const frame = Buffer.concat([head, Buffer.from([crc(head, 7, 8), 0, 0, 0, 16])])
  const end = Buffer.alloc(2)
  end.writeUInt16BE(crc(frame, 0x8005, 16))
  return Buffer.concat([Buffer.from('fLaC'), Buffer.from([128, 0, 0, 34]), stream, frame, end])
}
const lyrics = {
  lyrics: '[00:01.00]月光',
  translatedLyrics: '[00:01.00]Moonlight',
  wordLyrics: '[1000,500](1000,500,0)光'
}
// Opaque red 1×1 PNG (RGB), independently decodable by both tag readers.
function cover() {
  const chunk = (name, b) => {
    const type = Buffer.from(name),
      len = Buffer.alloc(4),
      sum = Buffer.alloc(4)
    len.writeUInt32BE(b.length)
    let crc = 0xffffffff
    for (const v of Buffer.concat([type, b])) {
      crc ^= v
      for (let n = 0; n < 8; n++) crc = (crc >>> 1) ^ (crc & 1 ? 0xedb88320 : 0)
    }
    sum.writeUInt32BE(~crc >>> 0)
    return Buffer.concat([len, type, b, sum])
  }
  const ihdr = Buffer.alloc(13)
  ihdr.writeUInt32BE(1)
  ihdr.writeUInt32BE(1, 4)
  ihdr[8] = 8
  ihdr[9] = 2
  return Buffer.concat([
    Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]),
    chunk('IHDR', ihdr),
    chunk('IDAT', require('node:zlib').deflateSync(Buffer.from([0, 235, 26, 57]))),
    chunk('IEND', Buffer.alloc(0))
  ])
}
module.exports = { flac, lyrics, cover }
