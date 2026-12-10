// One native pull is outstanding at a time. Cloned readers share chunks
// until each branch consumes them; an ordinary reader retains no history.
class RemoteBody {
  constructor(id, finish) {
    this.id = id
    this.finish = finish
    this.branches = new Set()
    this.pending = null
    this.closed = false
    this.error = null
  }
  branch(from) {
    const b = {
      queue: from ? from.queue.slice() : [],
      used: false,
      locked: false,
      cancelled: false
    }
    this.branches.add(b)
    return b
  }
  close(error) {
    if (this.closed) return
    this.closed = true
    this.error = error
    for (const b of this.branches) {
      if (error) b.queue.length = 0
      this.wake(b)
    }
    this.finish()
  }
  cancel(b) {
    b.cancelled = true
    b.used = true
    b.queue.length = 0
    this.wake(b)
    this.branches.delete(b)
    if (!this.branches.size && !this.closed) {
      global.__twilight_native_fetch_abort(this.id)
      this.close(null)
    }
  }
  wake(b) {
    if (!b.waiting) return
    const resume = b.waiting
    b.waiting = null
    resume()
  }
  async read(b) {
    b.used = true
    for (;;) {
      if (b.cancelled) return { done: true }
      if (this.error) throw this.error
      if (b.queue.length) {
        const bytes = b.queue.shift()
        return { done: false, value: this.branches.size > 1 ? bytes.slice() : bytes }
      }
      if (this.closed) {
        this.branches.delete(b)
        return { done: true }
      }
      // Cancellation settles the pending read on this branch immediately.
      // The socket stays live if another branch still needs it.
      const demand = new Promise(resume => {
        b.waiting = resume
      })
      if (!this.pending)
        this.pending = this.pull().finally(() => {
          this.pending = null
          for (const branch of this.branches) this.wake(branch)
        })
      await demand
    }
  }
  async pull() {
    try {
      const r = JSON.parse(await global.__twilight_native_fetch_read(this.id))
      if (this.closed) return
      if (r.__twilightError) throw new Error(r.message)
      if (r.done) {
        this.close(null)
        return
      }
      const bytes = global.__twilight_bytes_decode(r.data, 'base64')
      for (const b of this.branches) b.queue.push(bytes)
    } catch (e) {
      this.close(e)
    }
  }
}
function bodyHandle(r) {
  const b = r._branch
  return {
    get locked() {
      return b.locked
    },
    getReader() {
      if (b.locked) throw new TypeError('Response body is locked')
      b.locked = true
      let released = false,
        reading = 0,
        chain = Promise.resolve()
      return {
        read() {
          if (released) return Promise.reject(new TypeError('Reader was released'))
          ++reading
          b.used = true
          const result = chain.then(() => r._read())
          chain = result.catch(() => {})
          return result.finally(() => {
            --reading
          })
        },
        async cancel() {
          if (released) throw new TypeError('Reader was released')
          r._cancel()
        },
        releaseLock() {
          if (reading) throw new TypeError('Reader has pending reads')
          released = true
          b.locked = false
        }
      }
    },
    async cancel() {
      if (b.locked) throw new TypeError('Response body is locked')
      r._cancel()
    }
  }
}
class Response {
  constructor(bytes, init = {}) {
    this._bytes = bytes instanceof Uint8Array ? bytes : new Uint8Array()
    this._remote = null
    this._branch = { used: false, locked: false, cancelled: false }
    this.status = init.status || 200
    this.statusText = init.statusText || ''
    this.ok = this.status >= 200 && this.status < 300
    this.url = init.url || ''
    this.headers = new Headers(init.headers || [])
  }
  get bodyUsed() {
    return this._branch.used
  }
  get body() {
    return bodyHandle(this)
  }
  _attachRemote(id, finish) {
    this._remote = new RemoteBody(id, finish)
    this._branch = this._remote.branch()
    return this._remote
  }
  _cancel() {
    const b = this._branch
    b.cancelled = true
    b.used = true
    if (this._remote) this._remote.cancel(b)
  }
  async _read() {
    if (this._remote) return this._remote.read(this._branch)
    if (this._branch.cancelled || this._branch.ended) return { done: true }
    this._branch.ended = true
    return { done: false, value: this._bytes.slice() }
  }
  clone() {
    if (this.bodyUsed || this._branch.locked) throw new TypeError('Body is consumed')
    const copy = new Response(this._bytes, {
      status: this.status,
      statusText: this.statusText,
      url: this.url,
      headers: this.headers
    })
    if (this._remote) {
      copy._remote = this._remote
      copy._branch = this._remote.branch(this._branch)
    }
    return copy
  }
  async bytes() {
    if (this.bodyUsed || this._branch.locked) throw new TypeError('Body is consumed')
    const reader = this.body.getReader()
    const chunks = []
    let length = 0
    try {
      for (;;) {
        const r = await reader.read()
        if (r.done) break
        chunks.push(r.value)
        length += r.value.length
      }
      if (chunks.length === 1) return chunks[0]
      const buf = new Uint8Array(length)
      let offset = 0
      for (const c of chunks) {
        buf.set(c, offset)
        offset += c.length
      }
      return buf
    } finally {
      reader.releaseLock()
    }
  }
  async arrayBuffer() {
    return (await this.bytes()).buffer
  }
  async text() {
    return global.__twilight_utf8_decode(await this.bytes())
  }
  async json() {
    return JSON.parse(await this.text())
  }
}
global.Response = Response
