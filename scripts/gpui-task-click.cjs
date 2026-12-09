'use strict'
module.exports = ({ state, click, native, candidateWindow }) => {
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
  return async (id) => {
    const key = 'tc-' + id,
      z = candidateWindow.dpi / 96
    let previous, since
    for (let i = 0; i < 75; i++) {
      const frame = state(),
        model = frame?.taskArchive,
        v = frame?.elements?.[key]?.[0]
      if (!v || !model || model.loading || model.writing || model.identity?.busy) {
        previous = null
        await sleep(100)
        continue
      }
      const b = frame.elements?.['tc-viewport']?.[0] ?? [800, 170, 375, 440]
      const inside = ![
          'filter-all',
          'filter-active',
          'filter-attention',
          'clear',
          'close',
          'dnd'
        ].includes(id),
        y = v[1] + v[3] / 2
      if (inside && (y < b[1] + 2 || y > b[1] + b[3] - 2)) {
        native(
          '--scroll',
          candidateWindow.hwnd,
          candidateWindow.pid,
          Math.round((b[0] + b[2] * 0.62) * z),
          Math.round((b[1] + b[3] * 0.55) * z),
          y < b[1] ? 360 : -360
        )
        await sleep(140)
        continue
      }
      const signature = JSON.stringify([v, model.generation])
      if (previous !== signature) {
        since = Date.now()
        previous = signature
      }
      if (Date.now() - since < 260) {
        await sleep(80)
        continue
      }
      await click(key)
      return
    }
    throw Error('Cannot reach ' + key)
  }
}
