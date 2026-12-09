// Installed only in a disposable strict worker by the Rust HTTP-stream test.
// Host supplies bytes at a reserved HTTPS fixture origin after normal checks.
export async function activate(c) {
  const get = (path, options) => fetch('https://stream-test.invalid/' + path, options)
  let split, sibling
  c.twilight.experience.onRequest(async ({ action }) => {
    if (action === 'split-headers') {
      const r = await get('split')
      split = { r, reader: r.body.getReader(), decoder: new TextDecoder() }
      return { status: r.status }
    }
    if (action === 'split-first') {
      const { r, reader, decoder } = split
      const first = await reader.read()
      split.first = decoder.decode(first.value, { stream: true })
      return { a: split.first, used: r.bodyUsed, locked: r.body.locked }
    }
    if (action === 'split-finish') {
      const { r, reader, decoder, first } = split
      const second = await reader.read()
      const b = decoder.decode(second.value, { stream: true })
      const eof = await reader.read()
      reader.releaseLock()
      return {
        text: first + b + decoder.decode(),
        done: eof.done,
        locked: r.body.locked,
        used: r.bodyUsed
      }
    }
    if (action === 'clone') {
      const r = await get('json'),
        copy = r.clone(),
        third = copy.clone()
      const [one, two, buf] = await Promise.all([r.text(), copy.json(), third.arrayBuffer()])
      let reused = false
      try {
        await r.bytes()
      } catch {
        reused = true
      }
      return { one, two, buffer: new TextDecoder().decode(buf), reused }
    }
    if (action === 'legacy-reply') {
      // Exact old wire reply: a new QuickJS consumer must not issue a pull.
      const original = globalThis.__twilight_native_fetch
      try {
        globalThis.__twilight_native_fetch = async () =>
          JSON.stringify({ status: 200, headers: [], bodyB64: 'bGFyZ2Ug8J+OtQ==' })
        return { text: await (await get('old-host')).text() }
      } finally {
        globalThis.__twilight_native_fetch = original
      }
    }
    if (action === 'cancel-one-clone') {
      const r = await get('clone-cancel')
      sibling = r.clone().body.getReader()
      const reader = r.body.getReader()
      const pending = reader.read()
      setTimeout(() => reader.cancel(), 30)
      const result = await pending
      reader.releaseLock()
      return { done: result.done }
    }
    if (action === 'finish-sibling') {
      const part = await sibling.read()
      await sibling.cancel()
      sibling.releaseLock()
      return { text: new TextDecoder().decode(part.value) }
    }
    if (action === 'abort') {
      const ac = new AbortController(),
        r = await get('abort', { signal: ac.signal }),
        reader = r.body.getReader()
      setTimeout(() => ac.abort(new Error('cancelled by reader')), 30)
      try {
        await reader.read()
        return { aborted: false }
      } catch (e) {
        return { aborted: true, error: String(e.message ?? e) }
      } finally {
        reader.releaseLock()
      }
    }
    if (action === 'cancel') {
      const r = await get('cancel'),
        reader = r.body.getReader()
      const pending = reader.read()
      setTimeout(() => reader.cancel(), 30)
      const result = await pending
      reader.releaseLock()
      return { done: result.done }
    }
    if (action === 'leave-open') {
      await get('leaked')
      return { headers: true }
    }
    if (action === 'size') {
      try {
        const r = await get('size')
        await r.bytes()
        return { error: 'no-limit' }
      } catch (e) {
        return { error: String(e.message ?? e) }
      }
    }
    if (action === 'http') {
      try {
        await fetch('http://127.0.0.1:9/denied')
        return { error: 'not denied' }
      } catch (e) {
        return { error: String(e.message ?? e) }
      }
    }
    if (action === 'seek-denied') {
      try {
        const r = await get('redirect')
        await r.bytes()
        return { error: 'not denied' }
      } catch (e) {
        return { error: String(e.message ?? e) }
      }
    }
    throw Error('unknown action')
  })
}
