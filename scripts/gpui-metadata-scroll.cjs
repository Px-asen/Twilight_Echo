'use strict'
module.exports = ({ state, native, candidateWindow }) => {
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
  const scrollTo = async (id, targetY = 400, x = 830) => {
    const z = candidateWindow.dpi / 96
    for (let n = 0; n < 55; n++) {
      const r = state().elements?.[id]?.find((a) => a[2] && a[3])
      if (!r) {
        await sleep(110)
        continue
      }
      const y = r[1] + Math.min(r[3] / 2, 15),
        dy = targetY - y
      if (Math.abs(dy) < 40 || (n > 2 && y > 140 && y < 670 && Math.abs(dy) < 75)) return
      native(
        '--scroll',
        candidateWindow.hwnd,
        candidateWindow.pid,
        Math.round(x * z),
        Math.round(480 * z),
        Math.sign(dy) * Math.min(4, Math.max(1, Math.round(Math.abs(dy) / 100))) * 120
      )
      await sleep(145)
    }
    throw Error('Cannot scroll to ' + id)
  }
  return scrollTo
}
