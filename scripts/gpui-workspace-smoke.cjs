'use strict'
const assert = require('node:assert/strict')
module.exports = async ({ ui, session, click, until, call, win, pid, db }) => {
  const model = () => ui()?.queueWorkspace
  const key = (name) => call(['--key', win.hwnd, pid, name])
  const name = async (value) => {
    await click('workspace-name')
    key('end')
    for (const _ of model().name) key('backspace')
    call(['--text', win.hwnd, pid, value])
    await until(() => model()?.name === value, 'workspace text input')
  }
  const done = () => !model()?.pending && !model()?.operation_error
  await click('q-sessions-btn')
  await click('queue-sessions-tab')
  await name('夜航')
  await click('workspace-save')
  await until(
    () => done() && model()?.snapshot?.data.sessions.length === 1,
    'save current shared queue'
  )
  const saved = model().snapshot.data.sessions[0]
  assert.equal(saved.libraryQueue.id, session().queueId)
  await click('workspace-save')
  await until(
    () => !model()?.pending && model()?.operation_error?.includes('同名'),
    'duplicate name rejected'
  )
  assert.equal(model().snapshot.data.sessions.length, 1)
  await click('workspace-session-' + saved.id)
  await name('夜间会话')
  const before = db
    .prepare("SELECT payload_json FROM app_kv_domains WHERE domain='queue_workspace'")
    .get().payload_json
  db.exec(
    "CREATE TRIGGER workspace_write_failure BEFORE UPDATE ON app_kv_domains WHEN OLD.domain='queue_workspace' BEGIN SELECT RAISE(ABORT,'injected workspace failure');END"
  )
  await click('workspace-rename')
  await until(
    () => !model()?.pending && model()?.operation_error?.includes('injected workspace failure'),
    'rename failure'
  )
  assert.equal(
    db.prepare("SELECT payload_json FROM app_kv_domains WHERE domain='queue_workspace'").get()
      .payload_json,
    before
  )
  db.exec('DROP TRIGGER workspace_write_failure')
  await click('workspace-rename')
  await until(
    () => done() && model()?.snapshot?.data.sessions[0].name === '夜间会话',
    'rename retry'
  )
  await click('workspace-overwrite')
  await until(() => done() && model()?.message?.includes('覆盖'), 'overwrite')
  assert.equal(model().snapshot.data.sessions[0].createdAt, saved.createdAt)
  await click('workspace-restore')
  await until(() => done() && model()?.restore_result?.restored === 5, 'restore paused')
  assert.equal(session().transport, 'Paused')
  await click('workspace-restore-play')
  await until(() => done() && session()?.transport === 'Playing', 'restore and play')
  await click('workspace-restore')
  await until(() => done() && session()?.transport === 'Paused', 'restore pauses again')
  await name('临时会话')
  await click('workspace-save')
  await until(() => done() && model()?.snapshot?.data.sessions.length === 2, 'second session')
  const temporary = model().snapshot.data.sessions.find((s) => s.name === '临时会话')
  await click('workspace-session-' + temporary.id)
  await click('workspace-delete')
  await until(() => model()?.deleting, 'delete confirmation')
  await click('workspace-delete-cancel')
  assert.equal(model().snapshot.data.sessions.length, 2)
  await click('workspace-delete')
  await click('workspace-delete-confirm')
  await until(() => done() && model()?.snapshot?.data.sessions.length === 1, 'delete accepted')
  assert.equal(model().snapshot.data.sessions[0].id, saved.id)
  await click('queue-history-tab')
  assert(model().snapshot.data.history.length > 0)
  await click('queue-workspace-close')
  return {
    id: saved.id,
    name: '夜间会话',
    writeFailureRetried: true,
    deleteCancelled: true,
    restoredAndPlayed: true
  }
}
