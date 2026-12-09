import { DOMParser } from '@xmldom/xmldom'

export const coreText = {
  DOMParser,
  iconv: {
    decode: (bytes, label) => globalThis.__importDecode(bytes, String(label), false),
    encodingExists: (label) => globalThis.__importEncoding(String(label))
  }
}
