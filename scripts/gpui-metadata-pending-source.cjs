'use strict'
const assert = require('node:assert/strict')
const { execFileSync } = require('node:child_process')
const { join, resolve } = require('node:path')
const { writeFileSync } = require('node:fs')
const { pathToFileURL } = require('node:url')
const { DatabaseSync } = require('node:sqlite')

if (require.main === module) {
  // This is the isolated fixture's source owner, never the user's profile.
  const [original, fixture] = process.argv.slice(2)
  import(pathToFileURL(join(original, 'src/main/library/libraryDatabase.ts')).href)
    .then(({ LibraryDatabase }) => {
      const db = new LibraryDatabase(join(fixture, 'music-library.sqlite'))
      try {
        assert(db.catalogStatus().localPending)
        while (db.catalogStatus().localPending) db.catalogAdvance(200)
      } finally {
        db.close()
      }
    })
    .catch((e) => {
      console.error(e)
      process.exitCode = 1
    })
}
module.exports = async ({
  env,
  readCandidateState: state,
  capture,
  candidateWindow: w,
  captureOne,
  until,
  output
}) => {
  const db = new DatabaseSync(join(output, 'gpui-profile/data/twilight.sqlite'), { readOnly: true })
  try {
    const signal = () => db.prepare('SELECT reason FROM native_metadata_auto_barrier').get().reason
    assert.equal(signal(), 'pending_projection')
    assert(!state()?.metadataConsent?.visible)
    const native = (...args) => execFileSync(capture, args.map(String), { env, windowsHide: true })
    const sleep = (t) => new Promise((r) => setTimeout(r, t))
    const click = async (id, before) => {
      for (let i = 0; i < 22; i++) {
        const b = await until(() => state()?.elements?.[id]?.find((r) => r[2] > 0 && r[3] > 0), id)
        const x = b[0] + b[2] / 2,
          y = b[1] + b[3] / 2,
          z = w.dpi / 96
        if (!id.startsWith('tb-') && (y < 80 || y > 720)) {
          native(
            '--scroll',
            w.hwnd,
            w.pid,
            Math.round(850 * z),
            Math.round(500 * z),
            y < 80 ? 360 : -360
          )
          await sleep(180)
          continue
        }
        before?.()
        native('--client-click', w.hwnd, w.pid, Math.round(x * z), Math.round(y * z))
        await sleep(200)
        return
      }
      throw Error('Cannot reach ' + id)
    }
    await click('tb-settings')
    await until(() => state()?.tool === 'Settings', 'settings opens')
    if (state().settingsSection !== 'library') await click('settings-nav-library')
    await click('music-metadata-toggle')
    await until(
      () => state()?.metadataSettings?.sourceBlocker?.includes('未发布'),
      'explain incomplete source'
    )
    assert.equal(db.prepare('SELECT count(*) n FROM metadata_jobs').get().n, 0)
    const reference = resolve(process.env.TWILIGHT_REFERENCE_ROOT || 'D:/Project/Twilight_Echo')
    execFileSync(
      process.execPath,
      [
        '--experimental-transform-types',
        '--import',
        './scripts/register-renderer-aliases.mjs',
        __filename,
        reference,
        join(output, 'fixture-legacy')
      ],
      { cwd: reference, windowsHide: true }
    )
    await click('metadata-reread-legacy', () => captureOne(w, 'gpui-pending-source'))
    await until(
      () => state()?.metadataConsent?.visible && signal() === '',
      'finished source is imported; consent still required'
    )
    const recordings = db
      .prepare("SELECT count(*) n FROM catalog_entities WHERE kind='recording'")
      .get().n
    assert.equal(recordings, 6)
    writeFileSync(
      join(output, 'recovered-projection.json'),
      JSON.stringify(
        {
          recordings,
          initialBarrier: 'pending_projection',
          finalBarrier: signal(),
          consentStillPending: true
        },
        null,
        2
      )
    )
  } finally {
    db.close()
  }
}
