import * as opencc from 'opencc-js'
import { DOMParser } from '@xmldom/xmldom'
export const coreText = { opencc, DOMParser }
// This first-party adapter can access only its installed package's QQ credit cache.
const call = async (op, ...args) => {
  const r = await globalThis.__rhineFile(op, args)
  if (r?.missing) throw Object.assign(Error('Cache not found'), { code: 'ENOENT' })
  return r
}
export const coreFsPromises = Object.fromEntries(
  ['readFile', 'writeFile', 'rename', 'mkdir', 'rm'].map((op) => [
    op,
    (...args) => call(op, ...args)
  ])
)
export const coreFs = { constants: {} }
