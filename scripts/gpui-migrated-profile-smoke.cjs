'use strict'
// Launch the real app with copies of a frozen Electron source and a previous GPUI database.
const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')
const { DatabaseSync, backup } = require('node:sqlite')
const { spawn, execFileSync } = require('node:child_process')
const root = path.resolve(__dirname, '..')
const legacy = path.resolve(process.argv[2])
const previous = path.resolve(process.argv[3])
const output = path.resolve(process.argv[4])
const profile = path.join(output, 'profile')
const exe =
  process.env.TWILIGHT_GPUI_EXECUTABLE || path.join(root, 'target/release/twilight-echo-gpui.exe')
const helper = path.join(root, 'target/debug/examples/capture_client.exe')
let child, win, db
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
const read = (file) => {
  try {
    return JSON.parse(fs.readFileSync(path.join(profile, file), 'utf8'))
  } catch {
    return null
  }
}
const ui = () => read('audit.json')
const session = () => read('audit.session.json')
const call = (args) =>
  execFileSync(helper, args.map(String), {
    encoding: 'utf8',
    windowsHide: true,
    timeout: 15000,
    env: { ...process.env, TWILIGHT_CAPTURE_KEEP_POINTER: '1' }
  })
async function until(fn, label) {
  const deadline = Date.now() + 60000
  while (Date.now() < deadline) {
    const result = fn()
    if (result) return result
    if (child?.exitCode !== null && child?.exitCode !== undefined) throw Error('Application exited')
    await sleep(100)
  }
  throw Error('Timed out: ' + label)
}
async function click(id) {
  if (id.startsWith('nav-child-')) {
    const page = ui()?.navigationPages?.find((p) => p.id === id.slice(10))
    if (page?.group_id && !ui()?.expandedGroups?.includes(page.group_id))
      await click('nav-group-' + page.group_id)
  }
  const rect = await until(() => ui()?.elements?.[id]?.find((r) => r[2] > 0 && r[3] > 0), id)
  const scale = win.dpi / 96
  call([
    '--client-click',
    win.hwnd,
    child.pid,
    Math.round((rect[0] + rect[2] / 2) * scale),
    Math.round((rect[1] + rect[3] / 2) * scale)
  ])
  await sleep(180)
}
async function launch(name, count) {
  const log = fs.openSync(path.join(output, name + '.log'), 'w')
  child = spawn(exe, [], {
    cwd: path.dirname(exe),
    windowsHide: false,
    stdio: ['ignore', log, log],
    env: {
      ...process.env,
      TWILIGHT_GPUI_PROFILE: profile,
      TWILIGHT_GPUI_TEST_LEGACY_PROFILE: legacy,
      TWILIGHT_GPUI_AUDIT_STATE: path.join(profile, 'audit.json')
    }
  })
  fs.closeSync(log)
  win = await until(
    () =>
      JSON.parse(call(['--list', child.pid])).find((w) => w.visible && w.title === 'Twilight Echo'),
    'main HWND'
  )
  await until(
    () =>
      session()?.pid === child.pid &&
      session()?.ready &&
      ui()?.pid === child.pid &&
      ui()?.libraryCount === count,
    'full real library'
  )
  const initial = await until(() => ui(), 'complete audit read')
  assert(!initial.error, initial.error)
  if (!initial.menuOpen) await click('tb-menu')
  await click('nav-child-allSongs')
  await until(() => ui()?.elements?.['sl-row-0']?.length, 'visible real rows')
}
async function close() {
  call(['--close', win.hwnd, child.pid])
  await until(() => child.exitCode !== null, 'close')
  assert.equal(child.exitCode, 0)
}
async function main() {
  assert(!fs.existsSync(output), 'evidence directory must be new')
  fs.mkdirSync(path.join(profile, 'data'), { recursive: true })
  const source = new DatabaseSync(previous, { readOnly: true })
  const priorSchema = source.prepare('PRAGMA user_version').get().user_version
  const count = source.prepare('SELECT COUNT(*) AS n FROM tracks').get().n
  const queueBefore = source
    .prepare(
      'SELECT queue_id,position,entry_id,track_id FROM queue_entries ORDER BY queue_id,position'
    )
    .all()
  await backup(source, path.join(profile, 'data/twilight.sqlite'))
  source.close()
  fs.writeFileSync(
    path.join(profile, 'data/settings.json'),
    JSON.stringify({
      language: 'zh-CN',
      theme: 'dark',
      homePageMode: 'local',
      startupHomePage: 'local',
      watchLibrary: false,
      libraryFolders: [],
      smtcEnabled: false,
      closeWindowBehavior: 'quit',
      launchAtLogin: false,
      onboardingCompleted: true,
      playbackResumeMode: 'off'
    })
  )
  db = new DatabaseSync(path.join(profile, 'data/twilight.sqlite'))
  try {
    await launch('upgrade', count)
    assert.equal(
      db.prepare('PRAGMA user_version').get().user_version,
      Number(process.env.TWILIGHT_GPUI_EXPECTED_SCHEMA || 6)
    )
    let queueHistory
    const workspaceFile = path.join(legacy, 'queue-workspace.json')
    let workspaceEvidence
    if (fs.existsSync(workspaceFile)) {
      const expected = JSON.parse(fs.readFileSync(workspaceFile, 'utf8'))
      const actual = JSON.parse(
        db.prepare("SELECT payload_json FROM app_kv_domains WHERE domain='queue_workspace'").get()
          .payload_json
      )
      assert.deepEqual(actual, expected)
      workspaceEvidence = {
        revision: actual.revision,
        sessions: actual.data.sessions.length,
        history: actual.data.history.length
      }
    }
    if (db.prepare('PRAGMA user_version').get().user_version >= 5) {
      const sourceQueues = new DatabaseSync(path.join(legacy, 'music-library.sqlite'), {
        readOnly: true
      })
      queueHistory = {
        records: sourceQueues.prepare('SELECT COUNT(*) AS n FROM queue_history').get().n,
        occurrences: sourceQueues.prepare('SELECT COUNT(*) AS n FROM queue_history_entries').get().n
      }
      assert.equal(
        db.prepare('SELECT COUNT(*) AS n FROM queue_history').get().n,
        queueHistory.records
      )
      assert.equal(
        db.prepare('SELECT COUNT(*) AS n FROM queue_history_entries').get().n,
        queueHistory.occurrences
      )
      sourceQueues.close()
    }
    const formats = db.prepare("SELECT COUNT(*) AS n FROM tracks WHERE codec!=''").get().n
    assert.equal(formats, count)
    assert.equal(
      db
        .prepare('SELECT COUNT(*) AS n FROM physical_files WHERE source_identity_json IS NOT NULL')
        .get().n,
      count
    )
    assert.deepEqual(
      db
        .prepare(
          'SELECT queue_id,position,entry_id,track_id FROM queue_entries ORDER BY queue_id,position'
        )
        .all(),
      queueBefore
    )
    // Exercise live database filtering; the nonexistent query must become zero then restore all rows.
    await click('sl-search')
    call(['--text', win.hwnd, child.pid, '__gpui_no_matching_song_179515__'])
    await until(() => ui()?.libraryCount === 0, 'database search')
    call(['--key', win.hwnd, child.pid, 'escape'])
    await until(() => ui()?.libraryCount === count, 'restore full library')
    let identityEvidence
    if (process.env.TWILIGHT_GPUI_IDENTITY === '1') {
      await click('nav-child-artists')
      await click('sl-artist-card-0')
      await click('art-tab-id')
      await until(
        () =>
          ui()?.detailSection === 'artistIdentity' &&
          !ui()?.artistIdentity?.pending &&
          ui()?.artistIdentity?.entries.length,
        'native artist identities'
      )
      const first = ui().artistIdentity.entries[0]
      const link = db
        .prepare(
          'SELECT id,revision,state,target_id FROM metadata_identity_links WHERE entity_id=?'
        )
        .get(first.id)
      assert.equal(first.identity.link?.id, link?.id)
      assert.equal(first.identity.link?.revision, link?.revision)
      await click('identity-entry-' + first.id)
      await until(
        () =>
          !ui()?.artistIdentity?.pending &&
          ui()?.artistIdentity?.selected === first.id &&
          ui()?.artistIdentity?.candidates,
        'candidate list'
      )
      const candidate = db
        .prepare(
          'SELECT id,payload FROM metadata_identity_candidates WHERE entity_id=? ORDER BY id LIMIT 1'
        )
        .get(first.id)
      if (candidate) {
        db.prepare('UPDATE metadata_identity_candidates SET payload=? WHERE id=?').run(
          '{',
          candidate.id
        )
        await click('identity-entry-' + first.id)
        await until(
          () => !ui()?.artistIdentity?.pending && ui()?.artistIdentity?.error,
          'visible read error'
        )
        db.prepare('UPDATE metadata_identity_candidates SET payload=? WHERE id=?').run(
          candidate.payload,
          candidate.id
        )
        await click('identity-entry-' + first.id)
        await until(
          () =>
            !ui()?.artistIdentity?.pending &&
            !ui()?.artistIdentity?.error &&
            ui()?.artistIdentity?.candidates,
          'candidate retry'
        )
      }
      identityEvidence = {
        id: first.id,
        total: ui().artistIdentity.total,
        candidates: ui().artistIdentity.candidates.total,
        readErrorRetried: !!candidate
      }
      if (process.env.TWILIGHT_GPUI_IDENTITY_DETACH === '1') {
        assert.equal(link.state, 'confirmed')
        await click('identity-detach')
        await until(() => ui()?.artistIdentity?.detaching, 'detach review')
        await click('identity-retry')
        await until(
          () =>
            !ui()?.artistIdentity?.pending &&
            !ui()?.artistIdentity?.detaching &&
            ui()?.artistIdentity?.selected === null,
          'refresh withdraws old detach confirmation'
        )
        await click('identity-entry-' + first.id)
        await until(
          () => !ui()?.artistIdentity?.pending && ui()?.artistIdentity?.selected === first.id,
          'select identity after refresh'
        )
        await click('identity-detach')
        await click('identity-detach-cancel')
        assert.equal(
          db.prepare('SELECT state FROM metadata_identity_links WHERE id=?').get(link.id).state,
          'confirmed'
        )
        await click('identity-detach')
        db.exec(
          "CREATE TRIGGER smoke_detach_failure BEFORE INSERT ON metadata_identity_history BEGIN SELECT RAISE(ABORT,'injected identity history failure'); END"
        )
        await click('identity-detach-confirm')
        await until(
          () =>
            !ui()?.artistIdentity?.pending &&
            ui()?.artistIdentity?.error.includes('injected identity history failure'),
          'detach rollback'
        )
        assert.equal(
          db.prepare('SELECT state FROM metadata_identity_links WHERE id=?').get(link.id).state,
          'confirmed'
        )
        db.exec('DROP TRIGGER smoke_detach_failure')
        await click('identity-detach-confirm')
        await until(
          () =>
            !ui()?.artistIdentity?.pending &&
            !ui()?.artistIdentity?.error &&
            ui()?.artistIdentity?.entries[0]?.identity.link.state === 'detached',
          'detach retry'
        )
        assert.equal(
          db.prepare('SELECT revision FROM metadata_identity_links WHERE id=?').get(link.id)
            .revision,
          link.revision + 1
        )
        assert.equal(ui().artistIdentity.history.items[0].state, 'detached')
        identityEvidence.detachedLink = link.id
      }
      if (process.env.TWILIGHT_GPUI_CAPTURE === '1') {
        const captured = JSON.parse(
          call([
            win.hwnd,
            child.pid,
            win.width,
            win.height,
            path.join(output, 'artist-identity.png')
          ])
        )
        fs.writeFileSync(
          path.join(output, 'artist-identity.capture.json'),
          JSON.stringify(captured, null, 2)
        )
      }
      await click('identity-back')
      await until(() => ui()?.detailSection === 'artistDetail', 'return from identity')
    }
    await close()
    await launch('restart', count)
    if (identityEvidence?.detachedLink)
      assert.equal(
        db
          .prepare('SELECT state FROM metadata_identity_links WHERE id=?')
          .get(identityEvidence.detachedLink).state,
        'detached'
      )
    assert.deepEqual(
      db
        .prepare(
          'SELECT queue_id,position,entry_id,track_id FROM queue_entries ORDER BY queue_id,position'
        )
        .all(),
      queueBefore
    )
    await close()
    const result = {
      passed: true,
      exe,
      legacy,
      previous,
      profile,
      priorSchema,
      currentSchema: db.prepare('PRAGMA user_version').get().user_version,
      tracks: count,
      queueOccurrences: queueBefore.length,
      queueHistory,
      workspaceEvidence,
      searchAndRestart: true,
      mouseRepositioned: false,
      captures: process.env.TWILIGHT_GPUI_CAPTURE === '1' ? 1 : 0,
      identityEvidence
    }
    fs.writeFileSync(path.join(output, 'result.json'), JSON.stringify(result, null, 2))
    console.log(JSON.stringify(result))
  } catch (error) {
    fs.writeFileSync(
      path.join(output, 'failure.json'),
      JSON.stringify({ error: String(error), ui: ui(), session: session() }, null, 2)
    )
    if (child?.exitCode === null) child.kill()
    throw error
  } finally {
    db.close()
  }
}
main().catch((error) => {
  console.error(error)
  process.exitCode = 1
})
