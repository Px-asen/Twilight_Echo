// Module-local codecs preserve the original binary/codepage parsers without widening global APIs.
/* eslint-disable @typescript-eslint/no-unused-vars -- These lexical bindings are prepended to and consumed by the generated package program. */
const TextDecoder = class {
  constructor(label = 'utf-8', options = {}) { this.label = label; this.ignoreBOM = !!options.ignoreBOM }
  decode(bytes = new Uint8Array()) { return globalThis.__playlist_bridge_decode(bytes, this.label, this.ignoreBOM) }
}
const Buffer = class extends globalThis.Buffer {
  static from(...args) { const bytes = globalThis.Buffer.from(...args); const value = new Buffer(bytes.length); value.set(bytes); return value }
  _view() { return new DataView(this.buffer, this.byteOffset, this.byteLength) }
  readUInt32LE(offset = 0) { return this._view().getUint32(offset, true) }
  readInt32LE(offset = 0) { return this._view().getInt32(offset, true) }
  readBigUInt64LE(offset = 0) { return this._view().getBigUint64(offset, true) }
  readDoubleLE(offset = 0) { return this._view().getFloat64(offset, true) }
  readFloatLE(offset = 0) { return this._view().getFloat32(offset, true) }
}
