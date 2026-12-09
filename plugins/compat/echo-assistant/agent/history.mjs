/** GPUI adaptation of Pxasen's Echo 0.2.0 history module (Apache-2.0).
 * Sessions share one atomically replaced private value: listing the newest 60
 * and retaining older sessions by ID do not require host filesystem access.
 */
const KEY = 'echo.sessions.v1'
const MAX_SESSIONS = 60
const MAX_MESSAGES_PER_SESSION = 400
const TITLE_MAX = 60
const validId = id => typeof id === 'string' && /^[a-zA-Z0-9_-]{1,64}$/.test(id)

export function createHistory({ storage }) {
  let pending = Promise.resolve()

  async function readRows() {
    const rows = await storage.get(KEY)
    if (rows == null) return []
    if (!Array.isArray(rows)) throw new Error('会话存储格式不正确，未覆盖现有数据')
    return rows
  }
  function change(fn) {
    const next = pending.catch(() => {}).then(async () => {
      const rows = await readRows()
      const value = fn(rows)
      await storage.set(KEY, rows)
      return value
    })
    pending = next
    return next
  }
  async function read() {
    await pending.catch(() => {})
    return readRows()
  }
  async function createSession() {
    return change(rows => {
      const now = new Date().toISOString()
      const session = { id: 's_' + Date.now().toString(36) + '_' + Math.random().toString(36).slice(2, 8),
        title: '新对话', createdAt: now, updatedAt: now, messages: [] }
      rows.push(session)
      return session
    })
  }
  async function loadSession(id) {
    if (!validId(id)) return null
    return (await read()).find(s => s.id === id) ?? null
  }
  async function listSessions() {
    return (await read()).map(s => ({ id: s.id, title: s.title || '对话', updatedAt: s.updatedAt,
      messageCount: s.messages.length })).sort((a,b) => String(b.updatedAt).localeCompare(a.updatedAt)).slice(0, MAX_SESSIONS)
  }
  async function saveSession(session) {
    if (!validId(session.id)) throw new Error('无效的会话 id')
    session.updatedAt = new Date().toISOString()
    const snapshot = JSON.parse(JSON.stringify({ ...session, messages: trimMessages(session.messages ?? []) }))
    return change(rows => {
      const index = rows.findIndex(s => s.id === session.id)
      if (index < 0) rows.push(snapshot)
      else rows[index] = snapshot
      return session
    })
  }
  async function deleteSession(id) {
    if (!validId(id)) throw new Error('无效的会话 id')
    await change(rows => {
      const index = rows.findIndex(s => s.id === id)
      if (index !== -1) rows.splice(index, 1)
    })
  }
  return { createSession, loadSession, listSessions, saveSession, deleteSession }
}

export function trimMessages(messages) {
  const bounded = messages.slice(-MAX_MESSAGES_PER_SESSION)
  return bounded.map((message) => {
    if (!Array.isArray(message.content)) return message
    let hasImage = false
    const content = message.content.map((block) => {
      if (block.type === 'image') {
        hasImage = true
        return { type: 'text', text: '[图片已省略]' }
      }
      return block
    })
    return { ...message, content, hadImage: hasImage || message.hadImage }
  })
}

export function deriveTitle(text) {
  const clean = String(text ?? '')
    .replace(/\s+/g, ' ')
    .trim()
  if (!clean) return null
  return clean.length > TITLE_MAX ? `${clean.slice(0, TITLE_MAX)}…` : clean
}
