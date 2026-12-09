'use strict'
// Scroll the actual modal viewport and wait for stationary client coordinates.
module.exports = ({ state, click, native, candidateWindow }) => {
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
  let wheelX = 820,
    wheelY = 460
  const wheel = (delta) => {
    const z = candidateWindow.dpi / 96
    native(
      '--scroll',
      candidateWindow.hwnd,
      candidateWindow.pid,
      Math.round(wheelX * z),
      Math.round(wheelY * z),
      delta
    )
  }
  const act = async (id) => {
    let prev, since
    for (let n = 0; n < 110; n++) {
      const s = state(),
        r = s.elements?.[id]?.find((r) => r[2] > 0 && r[3] > 0),
        bounds = s.elements?.['album-rating-detail-viewport']?.[0]
      if (!r) {
        await sleep(150)
        continue
      }
      const y = r[1] + r[3] / 2,
        inside = id.startsWith('album-rating-detail-'),
        strip = s.elements?.['album-rating-detail-tabs']?.[0],
        chrome = id === 'album-rating-detail-close' || id.includes('-source-tab-'),
        top = inside
          ? !chrome && strip
            ? Math.max(bounds?.[1] ?? 0, strip[1] + strip[3])
            : (bounds?.[1] ?? 128)
          : 48,
        bottom = inside ? (bounds ? bounds[1] + bounds[3] : 741) : 690
      if (bounds && inside) {
        wheelX = bounds[0] + bounds[2] * 0.7
        wheelY = top + bounds[3] * 0.6
      }
      if (y < top + 3 || y > bottom - 3) {
        wheel(y < top + 3 ? 600 : -600)
        await sleep(130)
        continue
      }
      const k = JSON.stringify(r)
      if (prev !== k) {
        prev = k
        since = Date.now()
      }
      if (Date.now() - since < 270) {
        await sleep(100)
        continue
      }
      await click(id)
      return
    }
    throw new Error('Cannot reach ' + id + '; ' + JSON.stringify(state().elements?.[id]))
  }
  return act
}
