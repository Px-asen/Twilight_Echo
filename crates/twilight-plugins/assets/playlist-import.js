// Generated first-party playlist reader; build with node scripts/build-gpui-playlist-reader.cjs.
// Prepended to dist/portable-core/music-core.js. Embedded engines (QuickJS,
// JavaScriptCore) start without the Web/Node globals the Core relies on.
//
// When the host sets `globalThis.__TWILIGHT_HOST_EVENT_LOOP__ = true` before
// evaluating the bundle, Promise jobs and timers run on a JS-owned loop that
// the host pumps through `globalThis.__TWILIGHT_EVENT_LOOP__`. Engines such as
// Cash QuickJS never run their native pending-job queue, so native promises
// would otherwise stall forever. The bundle is built with async functions
// lowered to generators, so every await goes through the global Promise.
;(function (g) {
  'use strict'

  function define(target, name, value) {
    Object.defineProperty(target, name, {
      value: value,
      writable: true,
      configurable: true,
      enumerable: false
    })
  }

  // ---------------------------------------------------------------------------
  // Host-pumped event loop
  // ---------------------------------------------------------------------------
  if (g.__TWILIGHT_HOST_EVENT_LOOP__ === true && !g.__TWILIGHT_EVENT_LOOP__) {
    var microtasks = []
    var microtaskHead = 0
    var loopErrors = []
    var MAX_LOOP_ERRORS = 64

    var recordLoopError = function (prefix, error) {
      var message
      try {
        message =
          error && typeof error === 'object' && typeof error.message === 'string'
            ? (error.name ? error.name + ': ' : '') + error.message
            : String(error)
      } catch (_) {
        message = 'Unprintable error'
      }
      if (loopErrors.length < MAX_LOOP_ERRORS) loopErrors.push(prefix + message)
    }

    var enqueueMicrotask = function (job) {
      microtasks.push(job)
    }

    var pendingMicrotasks = function () {
      return microtasks.length - microtaskHead
    }

    var unhandled = []

    var runMicrotasks = function () {
      var ran = 0
      while (microtaskHead < microtasks.length) {
        var job = microtasks[microtaskHead]
        microtasks[microtaskHead] = undefined
        microtaskHead++
        ran++
        try {
          job()
        } catch (error) {
          recordLoopError('Uncaught microtask error: ', error)
        }
        if (ran > 5000000) {
          microtasks = []
          microtaskHead = 0
          throw new Error('Portable Core microtask queue did not settle')
        }
      }
      microtasks = []
      microtaskHead = 0
      if (unhandled.length > 0) {
        var rejected = unhandled
        unhandled = []
        for (var i = 0; i < rejected.length; i++) {
          if (!rejected[i]._handled) recordLoopError('Unhandled rejection: ', rejected[i]._value)
        }
      }
      return ran
    }

    // Promises/A+ with ES2021 statics. Reactions run on the host microtask
    // queue in FIFO order, which matches native job ordering for one realm.
    var PENDING = 0
    var FULFILLED = 1
    var REJECTED = 2

    var HostPromise = function Promise(executor) {
      if (!(this instanceof HostPromise)) throw new TypeError("Promise constructor cannot be invoked without 'new'")
      if (typeof executor !== 'function') throw new TypeError('Promise resolver is not a function')
      this._state = PENDING
      this._value = undefined
      this._reactions = []
      this._handled = false
      var fns = resolvingFunctions(this)
      try {
        executor(fns.resolve, fns.reject)
      } catch (error) {
        fns.reject(error)
      }
    }

    var settlePromise = function (promise, state, value) {
      if (promise._state !== PENDING) return
      promise._state = state
      promise._value = value
      var reactions = promise._reactions
      promise._reactions = null
      for (var i = 0; i < reactions.length; i++) scheduleReaction(promise, reactions[i])
      if (state === REJECTED && !promise._handled) unhandled.push(promise)
    }

    var resolvePromise = function (promise, value) {
      if (value === promise) {
        settlePromise(promise, REJECTED, new TypeError('Chaining cycle detected for promise'))
        return
      }
      if (value !== null && (typeof value === 'object' || typeof value === 'function')) {
        var then
        try {
          then = value.then
        } catch (error) {
          settlePromise(promise, REJECTED, error)
          return
        }
        if (typeof then === 'function') {
          var fns = resolvingFunctions(promise)
          enqueueMicrotask(function () {
            try {
              then.call(value, fns.resolve, fns.reject)
            } catch (error) {
              fns.reject(error)
            }
          })
          return
        }
      }
      settlePromise(promise, FULFILLED, value)
    }

    var resolvingFunctions = function (promise) {
      var done = false
      return {
        resolve: function (value) {
          if (done) return
          done = true
          resolvePromise(promise, value)
        },
        reject: function (reason) {
          if (done) return
          done = true
          settlePromise(promise, REJECTED, reason)
        }
      }
    }

    var scheduleReaction = function (promise, reaction) {
      enqueueMicrotask(function () {
        var fulfilled = promise._state === FULFILLED
        var handler = fulfilled ? reaction.onFulfilled : reaction.onRejected
        if (typeof handler !== 'function') {
          if (fulfilled) reaction.resolve(promise._value)
          else reaction.reject(promise._value)
          return
        }
        var result
        try {
          result = handler(promise._value)
        } catch (error) {
          reaction.reject(error)
          return
        }
        reaction.resolve(result)
      })
    }

    var newCapability = function () {
      var capability = {}
      capability.promise = new HostPromise(function (resolve, reject) {
        capability.resolve = resolve
        capability.reject = reject
      })
      return capability
    }

    define(HostPromise.prototype, 'then', function then(onFulfilled, onRejected) {
      var capability = newCapability()
      var reaction = {
        onFulfilled: onFulfilled,
        onRejected: onRejected,
        resolve: capability.resolve,
        reject: capability.reject
      }
      this._handled = true
      if (this._state === PENDING) this._reactions.push(reaction)
      else scheduleReaction(this, reaction)
      return capability.promise
    })
    define(HostPromise.prototype, 'catch', function (onRejected) {
      return this.then(undefined, onRejected)
    })
    define(HostPromise.prototype, 'finally', function (onFinally) {
      if (typeof onFinally !== 'function') return this.then(onFinally, onFinally)
      return this.then(
        function (value) {
          return HostPromise.resolve(onFinally()).then(function () {
            return value
          })
        },
        function (reason) {
          return HostPromise.resolve(onFinally()).then(function () {
            throw reason
          })
        }
      )
    })
    if (typeof Symbol === 'function' && Symbol.toStringTag) {
      Object.defineProperty(HostPromise.prototype, Symbol.toStringTag, {
        value: 'Promise',
        configurable: true
      })
    }

    define(HostPromise, 'resolve', function resolve(value) {
      if (value instanceof HostPromise) return value
      return new HostPromise(function (resolveValue) {
        resolveValue(value)
      })
    })
    define(HostPromise, 'reject', function reject(reason) {
      return new HostPromise(function (_resolve, rejectValue) {
        rejectValue(reason)
      })
    })
    define(HostPromise, 'all', function all(iterable) {
      return new HostPromise(function (resolve, reject) {
        var items = Array.from(iterable)
        var results = new Array(items.length)
        var remaining = items.length
        if (remaining === 0) {
          resolve(results)
          return
        }
        items.forEach(function (item, index) {
          HostPromise.resolve(item).then(function (value) {
            results[index] = value
            remaining--
            if (remaining === 0) resolve(results)
          }, reject)
        })
      })
    })
    define(HostPromise, 'allSettled', function allSettled(iterable) {
      return new HostPromise(function (resolve) {
        var items = Array.from(iterable)
        var results = new Array(items.length)
        var remaining = items.length
        if (remaining === 0) {
          resolve(results)
          return
        }
        items.forEach(function (item, index) {
          HostPromise.resolve(item).then(
            function (value) {
              results[index] = { status: 'fulfilled', value: value }
              remaining--
              if (remaining === 0) resolve(results)
            },
            function (reason) {
              results[index] = { status: 'rejected', reason: reason }
              remaining--
              if (remaining === 0) resolve(results)
            }
          )
        })
      })
    })
    define(HostPromise, 'race', function race(iterable) {
      return new HostPromise(function (resolve, reject) {
        Array.from(iterable).forEach(function (item) {
          HostPromise.resolve(item).then(resolve, reject)
        })
      })
    })
    define(HostPromise, 'any', function any(iterable) {
      return new HostPromise(function (resolve, reject) {
        var items = Array.from(iterable)
        var errors = new Array(items.length)
        var remaining = items.length
        var fail = function () {
          var Aggregate = g.AggregateError
          reject(
            typeof Aggregate === 'function'
              ? new Aggregate(errors, 'All promises were rejected')
              : new Error('All promises were rejected')
          )
        }
        if (remaining === 0) {
          fail()
          return
        }
        items.forEach(function (item, index) {
          HostPromise.resolve(item).then(resolve, function (reason) {
            errors[index] = reason
            remaining--
            if (remaining === 0) fail()
          })
        })
      })
    })

    // Timers: due time, then creation order. Callbacks scheduled while a pass
    // runs wait for the next pass, so a zero-delay re-arm cannot spin forever.
    var timers = []
    var activeTimers = {}
    var nextTimerId = 1
    var timerSequence = 0

    var insertTimer = function (timer) {
      var low = 0
      var high = timers.length
      while (low < high) {
        var mid = (low + high) >>> 1
        var other = timers[mid]
        if (other.due < timer.due || (other.due === timer.due && other.seq < timer.seq)) low = mid + 1
        else high = mid
      }
      timers.splice(low, 0, timer)
    }

    var addTimer = function (callback, delay, args, repeat) {
      if (typeof callback !== 'function') throw new TypeError('Timer callback must be a function')
      var ms = Number(delay)
      ms = isFinite(ms) && ms > 0 ? Math.floor(ms) : 0
      var timer = {
        id: nextTimerId++,
        seq: timerSequence++,
        due: Date.now() + ms,
        interval: repeat ? Math.max(1, ms) : 0,
        callback: callback,
        args: args
      }
      activeTimers[timer.id] = timer
      insertTimer(timer)
      return timer.id
    }

    var cancelTimer = function (id) {
      var key = typeof id === 'object' && id !== null && typeof id.id === 'number' ? id.id : id
      if (activeTimers[key]) delete activeTimers[key]
    }

    var runDueTimers = function (now) {
      var at = typeof now === 'number' ? now : Date.now()
      var passLimit = timerSequence
      var ran = 0
      while (timers.length > 0) {
        var timer = timers[0]
        if (activeTimers[timer.id] !== timer) {
          timers.shift()
          continue
        }
        if (timer.due > at || timer.seq >= passLimit) break
        timers.shift()
        if (timer.interval > 0) {
          timer.due = Math.max(at, timer.due + timer.interval)
          timer.seq = timerSequence++
          insertTimer(timer)
        } else {
          delete activeTimers[timer.id]
        }
        ran++
        try {
          timer.callback.apply(undefined, timer.args)
        } catch (error) {
          recordLoopError('Uncaught timer error: ', error)
        }
        runMicrotasks()
      }
      return ran
    }

    var nextTimerDelay = function (now) {
      var at = typeof now === 'number' ? now : Date.now()
      while (timers.length > 0 && activeTimers[timers[0].id] !== timers[0]) timers.shift()
      if (timers.length === 0) return -1
      return Math.max(0, timers[0].due - at)
    }

    g.Promise = HostPromise
    g.queueMicrotask = function queueMicrotask(callback) {
      if (typeof callback !== 'function') throw new TypeError('queueMicrotask expects a function')
      enqueueMicrotask(function () {
        callback()
      })
    }
    g.setTimeout = function setTimeout(callback, delay) {
      return addTimer(callback, delay, Array.prototype.slice.call(arguments, 2), false)
    }
    g.setInterval = function setInterval(callback, delay) {
      return addTimer(callback, delay, Array.prototype.slice.call(arguments, 2), true)
    }
    g.clearTimeout = cancelTimer
    g.clearInterval = cancelTimer

    var logs = []
    var pushLog = function (level) {
      return function () {
        var parts = []
        for (var i = 0; i < arguments.length; i++) {
          var part = arguments[i]
          try {
            parts.push(
              typeof part === 'string'
                ? part
                : part instanceof Error
                  ? part.name + ': ' + part.message
                  : JSON.stringify(part)
            )
          } catch (_) {
            parts.push(String(part))
          }
        }
        if (logs.length < 256) logs.push({ level: level, message: parts.join(' ').slice(0, 4096) })
      }
    }
    if (typeof g.console !== 'object' || g.console === null) {
      g.console = {
        log: pushLog('info'),
        info: pushLog('info'),
        debug: pushLog('debug'),
        warn: pushLog('warn'),
        error: pushLog('error')
      }
    }

    g.__TWILIGHT_EVENT_LOOP__ = {
      runMicrotasks: runMicrotasks,
      runDueTimers: runDueTimers,
      nextTimerDelay: nextTimerDelay,
      pendingMicrotasks: pendingMicrotasks,
      takeErrors: function () {
        var out = loopErrors
        loopErrors = []
        return out
      },
      takeLogs: function () {
        var out = logs
        logs = []
        return out
      }
    }
  }

  // ---------------------------------------------------------------------------
  // ES2021-ES2023 built-ins missing from older embedded engines
  // ---------------------------------------------------------------------------
  if (typeof Object.hasOwn !== 'function') {
    define(Object, 'hasOwn', function hasOwn(object, key) {
      if (object === null || object === undefined) throw new TypeError('Cannot convert undefined or null to object')
      return Object.prototype.hasOwnProperty.call(object, key)
    })
  }

  var typedArrayPrototype =
    typeof Uint8Array === 'function' ? Object.getPrototypeOf(Uint8Array.prototype) : null
  var indexedPrototypes = [Array.prototype, String.prototype]
  if (typedArrayPrototype) indexedPrototypes.push(typedArrayPrototype)
  var listPrototypes = [Array.prototype]
  if (typedArrayPrototype) listPrototypes.push(typedArrayPrototype)

  indexedPrototypes.forEach(function (proto) {
    if (typeof proto.at === 'function') return
    define(proto, 'at', function at(index) {
      var length = this.length >>> 0
      var relative = Math.trunc(Number(index)) || 0
      var k = relative >= 0 ? relative : length + relative
      return k < 0 || k >= length ? undefined : this[k]
    })
  })
  listPrototypes.forEach(function (proto) {
    if (typeof proto.findLast !== 'function') {
      define(proto, 'findLast', function findLast(predicate, thisArg) {
        for (var i = (this.length >>> 0) - 1; i >= 0; i--) {
          if (predicate.call(thisArg, this[i], i, this)) return this[i]
        }
        return undefined
      })
    }
    if (typeof proto.findLastIndex !== 'function') {
      define(proto, 'findLastIndex', function findLastIndex(predicate, thisArg) {
        for (var i = (this.length >>> 0) - 1; i >= 0; i--) {
          if (predicate.call(thisArg, this[i], i, this)) return i
        }
        return -1
      })
    }
  })

  if (typeof String.prototype.replaceAll !== 'function') {
    define(String.prototype, 'replaceAll', function replaceAll(search, replacement) {
      if (search instanceof RegExp) {
        if (!search.global) throw new TypeError('replaceAll must be called with a global RegExp')
        return String(this).replace(search, replacement)
      }
      var pattern = new RegExp(String(search).replace(/[.*+?^${}()|[\]\\]/g, '\\$&'), 'g')
      return String(this).replace(pattern, replacement)
    })
  }

  if (typeof g.AggregateError !== 'function') {
    var PortableAggregateError = function AggregateError(errors, message) {
      var error = new Error(message === undefined ? '' : String(message))
      Object.setPrototypeOf(error, PortableAggregateError.prototype)
      define(error, 'errors', Array.from(errors || []))
      return error
    }
    PortableAggregateError.prototype = Object.create(Error.prototype)
    define(PortableAggregateError.prototype, 'constructor', PortableAggregateError)
    define(PortableAggregateError.prototype, 'name', 'AggregateError')
    g.AggregateError = PortableAggregateError
  }

  var BASE64 = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/'
  if (typeof g.btoa !== 'function') {
    g.btoa = function btoa(input) {
      var text = String(input)
      var out = ''
      for (var i = 0; i < text.length; i += 3) {
        var a = text.charCodeAt(i)
        var b = text.charCodeAt(i + 1)
        var c = text.charCodeAt(i + 2)
        if (a > 255 || b > 255 || c > 255) throw new Error('btoa: character out of Latin1 range')
        var bits = (a << 16) | ((b || 0) << 8) | (c || 0)
        out += BASE64.charAt((bits >> 18) & 63) + BASE64.charAt((bits >> 12) & 63)
        out += i + 1 < text.length ? BASE64.charAt((bits >> 6) & 63) : '='
        out += i + 2 < text.length ? BASE64.charAt(bits & 63) : '='
      }
      return out
    }
  }
  if (typeof g.atob !== 'function') {
    g.atob = function atob(input) {
      var text = String(input).replace(/[\t\n\f\r ]+/g, '')
      if (text.length % 4 === 0) text = text.replace(/==?$/, '')
      if (text.length % 4 === 1 || /[^A-Za-z0-9+/]/.test(text)) throw new Error('atob: invalid base64 input')
      var out = ''
      var buffer = 0
      var bitCount = 0
      for (var i = 0; i < text.length; i++) {
        buffer = (buffer << 6) | BASE64.indexOf(text.charAt(i))
        bitCount += 6
        if (bitCount >= 8) {
          bitCount -= 8
          out += String.fromCharCode((buffer >> bitCount) & 255)
        }
      }
      return out
    }
  }

  // ---------------------------------------------------------------------------
  // Web platform subset
  // ---------------------------------------------------------------------------
  if (!g.crypto || typeof g.crypto.randomUUID !== 'function') {
    var cryptoObject = g.crypto && typeof g.crypto === 'object' ? g.crypto : {}
    try {
      cryptoObject.randomUUID = function randomUUID() {
        return 'xxxxxxxx-xxxx-4xxx-yxxx-xxxxxxxxxxxx'.replace(/[xy]/g, function (slot) {
          var nibble = Math.floor(Math.random() * 16)
          return (slot === 'x' ? nibble : (nibble & 3) | 8).toString(16)
        })
      }
      g.crypto = cryptoObject
    } catch (_) {
      // A frozen host crypto object keeps its own implementation.
    }
  }

  if (typeof g.structuredClone !== 'function') {
    g.structuredClone = function structuredClone(value) {
      var seen = typeof Map === 'function' ? new Map() : null
      var clone = function (input) {
        if (input === null || typeof input !== 'object') return input
        if (seen && seen.has(input)) return seen.get(input)
        var out
        if (input instanceof Date) out = new Date(input.getTime())
        else if (input instanceof RegExp) out = new RegExp(input.source, input.flags)
        else if (typeof ArrayBuffer === 'function' && input instanceof ArrayBuffer) out = input.slice(0)
        else if (typeof ArrayBuffer === 'function' && ArrayBuffer.isView(input)) {
          out = input instanceof DataView
            ? new DataView(input.buffer.slice(0), input.byteOffset, input.byteLength)
            : new input.constructor(input)
        } else if (input instanceof Map) {
          out = new Map()
          if (seen) seen.set(input, out)
          input.forEach(function (entry, key) {
            out.set(clone(key), clone(entry))
          })
          return out
        } else if (input instanceof Set) {
          out = new Set()
          if (seen) seen.set(input, out)
          input.forEach(function (entry) {
            out.add(clone(entry))
          })
          return out
        } else if (Array.isArray(input)) {
          out = new Array(input.length)
          if (seen) seen.set(input, out)
          for (var i = 0; i < input.length; i++) out[i] = clone(input[i])
          return out
        } else if (input instanceof Error) {
          out = new Error(input.message)
          out.name = input.name
        } else {
          out = {}
          if (seen) seen.set(input, out)
          var keys = Object.keys(input)
          for (var k = 0; k < keys.length; k++) out[keys[k]] = clone(input[keys[k]])
          return out
        }
        if (seen) seen.set(input, out)
        return out
      }
      return clone(value)
    }
  }

  if (typeof g.Intl !== 'object' || g.Intl === null) g.Intl = {}
  if (typeof g.Intl.Collator !== 'function') {
    // Approximates the ICU collator for sorting: base sensitivity folds case,
    // and numeric collation compares digit runs by value.
    var PortableCollator = function Collator(locales, options) {
      if (!(this instanceof PortableCollator)) return new PortableCollator(locales, options)
      var settings = options || {}
      var locale = Array.isArray(locales) ? String(locales[0] || 'en') : String(locales || 'en')
      var foldCase = settings.sensitivity === 'base' || settings.sensitivity === 'accent'
      var numeric = settings.numeric === true
      this.resolvedOptions = function () {
        return {
          locale: locale,
          usage: settings.usage || 'sort',
          sensitivity: settings.sensitivity || 'variant',
          numeric: numeric
        }
      }
      this.compare = function (left, right) {
        var a = String(left === undefined || left === null ? '' : left)
        var b = String(right === undefined || right === null ? '' : right)
        if (foldCase) {
          a = a.toLowerCase()
          b = b.toLowerCase()
        }
        if (numeric) {
          var chunk = /(\d+|\D+)/g
          var aa = a.match(chunk) || []
          var bb = b.match(chunk) || []
          for (var i = 0; i < Math.min(aa.length, bb.length); i++) {
            var x = aa[i]
            var y = bb[i]
            if (x === y) continue
            var xn = /^\d/.test(x)
            var yn = /^\d/.test(y)
            if (xn && yn) {
              var diff = Number(x) - Number(y)
              if (diff !== 0) return diff < 0 ? -1 : 1
              return x.length < y.length ? -1 : 1
            }
            return x < y ? -1 : 1
          }
          if (aa.length !== bb.length) return aa.length < bb.length ? -1 : 1
          return 0
        }
        if (a === b) return 0
        return a < b ? -1 : 1
      }
    }
    g.Intl.Collator = PortableCollator
  }

  if (typeof g.TextEncoder !== 'function') {
    g.TextEncoder = function TextEncoder() {
      this.encoding = 'utf-8'
      this.encode = function (input) {
        var text = String(input === undefined ? '' : input)
        var bytes = []
        for (var i = 0; i < text.length; i++) {
          var cp = text.charCodeAt(i)
          if (cp >= 0xd800 && cp <= 0xdbff && i + 1 < text.length) {
            var next = text.charCodeAt(i + 1)
            if (next >= 0xdc00 && next <= 0xdfff) {
              cp = ((cp - 0xd800) << 10) + (next - 0xdc00) + 0x10000
              i++
            }
          }
          if (cp >= 0xd800 && cp <= 0xdfff) cp = 0xfffd
          if (cp <= 0x7f) bytes.push(cp)
          else if (cp <= 0x7ff) bytes.push(0xc0 | (cp >> 6), 0x80 | (cp & 0x3f))
          else if (cp <= 0xffff) bytes.push(0xe0 | (cp >> 12), 0x80 | ((cp >> 6) & 0x3f), 0x80 | (cp & 0x3f))
          else
            bytes.push(
              0xf0 | (cp >> 18),
              0x80 | ((cp >> 12) & 0x3f),
              0x80 | ((cp >> 6) & 0x3f),
              0x80 | (cp & 0x3f)
            )
        }
        return new Uint8Array(bytes)
      }
    }
  }
  if (typeof g.TextDecoder !== 'function') {
    g.TextDecoder = function TextDecoder() {
      this.encoding = 'utf-8'
      this.decode = function (input) {
        if (!input) return ''
        var bytes =
          input instanceof Uint8Array
            ? input
            : ArrayBuffer.isView(input)
              ? new Uint8Array(input.buffer, input.byteOffset, input.byteLength)
              : new Uint8Array(input)
        var out = ''
        var i = 0
        while (i < bytes.length) {
          var b0 = bytes[i]
          var cp = 0xfffd
          var need = 0
          if (b0 < 0x80) cp = b0
          else if (b0 >= 0xc2 && b0 <= 0xdf) {
            need = 1
            cp = b0 & 0x1f
          } else if (b0 >= 0xe0 && b0 <= 0xef) {
            need = 2
            cp = b0 & 0x0f
          } else if (b0 >= 0xf0 && b0 <= 0xf4) {
            need = 3
            cp = b0 & 0x07
          }
          i++
          var valid = true
          for (var k = 0; k < need; k++) {
            var bk = bytes[i]
            if (bk === undefined || (bk & 0xc0) !== 0x80) {
              valid = false
              break
            }
            cp = (cp << 6) | (bk & 0x3f)
            i++
          }
          if (!valid || (need === 2 && cp < 0x800) || (need === 3 && (cp < 0x10000 || cp > 0x10ffff)) || (cp >= 0xd800 && cp <= 0xdfff)) {
            cp = 0xfffd
          }
          if (cp > 0xffff) {
            cp -= 0x10000
            out += String.fromCharCode(0xd800 + (cp >> 10), 0xdc00 + (cp & 0x3ff))
          } else {
            out += String.fromCharCode(cp)
          }
        }
        return out
      }
    }
  }

  if (typeof g.DOMException !== 'function') {
    var PortableDOMException = function DOMException(message, name) {
      var error = new Error(message === undefined ? '' : String(message))
      Object.setPrototypeOf(error, PortableDOMException.prototype)
      define(error, 'name', name === undefined ? 'Error' : String(name))
      define(error, 'code', 0)
      return error
    }
    PortableDOMException.prototype = Object.create(Error.prototype)
    define(PortableDOMException.prototype, 'constructor', PortableDOMException)
    g.DOMException = PortableDOMException
  }
  var makeAbortError = function (name, message) {
    return new g.DOMException(message, name)
  }
  if (typeof g.AbortController !== 'function') {
    var PortableAbortSignal = function AbortSignal() {
      this.aborted = false
      this.reason = undefined
      this.onabort = null
      this._listeners = []
    }
    PortableAbortSignal.prototype.addEventListener = function (type, listener) {
      if (type !== 'abort' || typeof listener !== 'function') return
      if (this._listeners.indexOf(listener) < 0) this._listeners.push(listener)
    }
    PortableAbortSignal.prototype.removeEventListener = function (type, listener) {
      var index = this._listeners.indexOf(listener)
      if (index >= 0) this._listeners.splice(index, 1)
    }
    PortableAbortSignal.prototype.throwIfAborted = function () {
      if (this.aborted) throw this.reason
    }
    PortableAbortSignal.prototype._trigger = function (reason) {
      if (this.aborted) return
      this.aborted = true
      this.reason = reason === undefined ? makeAbortError('AbortError', 'This operation was aborted') : reason
      var event = { type: 'abort', target: this }
      var listeners = this._listeners.slice()
      this._listeners.length = 0
      if (typeof this.onabort === 'function') {
        try {
          this.onabort(event)
        } catch (_) {
          // Listener failures never stop the abort fan-out.
        }
      }
      for (var i = 0; i < listeners.length; i++) {
        try {
          listeners[i].call(this, event)
        } catch (_) {
          // Listener failures never stop the abort fan-out.
        }
      }
    }
    PortableAbortSignal.abort = function (reason) {
      var signal = new PortableAbortSignal()
      signal._trigger(reason)
      return signal
    }
    g.AbortSignal = PortableAbortSignal
    g.AbortController = function AbortController() {
      var signal = new PortableAbortSignal()
      this.signal = signal
      this.abort = function (reason) {
        signal._trigger(reason)
      }
    }
  }
  if (typeof g.AbortSignal === 'function' && typeof g.AbortSignal.any !== 'function') {
    g.AbortSignal.any = function any(signals) {
      var controller = new g.AbortController()
      var follow = function (signal) {
        if (controller.signal.aborted) return
        if (signal.aborted) {
          controller.abort(signal.reason)
          return
        }
        // One closure per source: the composite reports the signal that fired.
        signal.addEventListener('abort', function () {
          controller.abort(signal.reason)
        })
      }
      Array.from(signals || []).forEach(function (signal) {
        if (signal) follow(signal)
      })
      return controller.signal
    }
  }
  if (typeof g.AbortSignal === 'function' && typeof g.AbortSignal.timeout !== 'function') {
    g.AbortSignal.timeout = function timeout(ms) {
      var controller = new g.AbortController()
      g.setTimeout(function () {
        controller.abort(makeAbortError('TimeoutError', 'The operation timed out'))
      }, ms)
      return controller.signal
    }
  }

  if (typeof g.URL !== 'function') {
    var PortableURL = function URL(url, base) {
      var raw = String(url === undefined ? '' : url).trim()
      if (base !== undefined && !/^[a-zA-Z][a-zA-Z0-9+.-]*:/.test(raw)) {
        var parent = new PortableURL(String(base))
        if (raw.charAt(0) === '/') raw = parent.protocol + '//' + parent.host + raw
        else raw = parent.protocol + '//' + parent.host + parent.pathname.replace(/[^/]*$/, '') + raw
      }
      var match = /^([a-zA-Z][a-zA-Z0-9+.-]*:)\/\/(?:([^:@/]*)(?::([^@/]*))?@)?([^/:?#]*)(?::([0-9]+))?(\/[^?#]*)?(\?[^#]*)?(#.*)?$/.exec(raw)
      if (!match || (!match[4] && match[1].toLowerCase() !== 'file:')) throw new TypeError('Invalid URL: ' + raw)
      this.protocol = match[1].toLowerCase()
      this.username = match[2] || ''
      this.password = match[3] || ''
      this.hostname = match[4].toLowerCase()
      this.port = match[5] || ''
      this.host = this.port ? this.hostname + ':' + this.port : this.hostname
      this.pathname = match[6] || '/'
      this.search = match[7] && match[7] !== '?' ? match[7] : ''
      this.hash = match[8] && match[8] !== '#' ? match[8] : ''
      this.origin = this.hostname ? this.protocol + '//' + this.host : 'null'
      var auth = this.username ? this.username + (this.password ? ':' + this.password : '') + '@' : ''
      this.href = this.protocol + '//' + auth + this.host + this.pathname + this.search + this.hash
    }
    PortableURL.prototype.toString = function () {
      return this.href
    }
    PortableURL.prototype.toJSON = function () {
      return this.href
    }
    g.URL = PortableURL
  }

  if (typeof g.console !== 'object' || g.console === null) {
    var noop = function () {
      // Embedded runtimes without a console intentionally discard diagnostics.
    }
    g.console = { log: noop, info: noop, warn: noop, error: noop, debug: noop }
  }
  if (typeof g.performance !== 'object' || g.performance === null) {
    g.performance = {
      now: function () {
        return Date.now()
      }
    }
  }
  if (typeof g.queueMicrotask !== 'function') {
    g.queueMicrotask = function queueMicrotask(callback) {
      g.Promise.resolve().then(callback)
    }
  }
})(globalThis)
;
(()=>{var wt=Object.defineProperty;var It=(t,e,r)=>e in t?wt(t,e,{enumerable:!0,configurable:!0,writable:!0,value:r}):t[e]=r;var k=(t,e,r)=>It(t,typeof e!="symbol"?e+"":e,r);function U(t,e){if(t.source||e)return(t.source||e).trim().toLowerCase();if(/^[a-zA-Z]:[\\/]/.test(t.id)||/^[\\/]/.test(t.id))return"local";let r=t.id.indexOf(":");return r>0?t.id.slice(0,r).trim().toLowerCase():"local"}var Le={ncm:"\u7F51\u6613\u4E91\u97F3\u4E50",qq:"QQ \u97F3\u4E50",kugou:"\u9177\u72D7\u97F3\u4E50",kuwo:"\u9177\u6211\u97F3\u4E50",qishui:"\u6C7D\u6C34\u97F3\u4E50",bili:"Bilibili",ytm:"YouTube Music",spotify:"Spotify",apple:"Apple Music",tidal:"TIDAL",deezer:"Deezer"},vt={qq:["qqmusic","qq","com.twilightecho.provider.qqmusic"],kugou:["com.twilightecho.provider.kugou"],bili:["bilibili","bili"],ytm:["ytm","youtube-music","ytmusic"]};function O(t,e){return!!e&&(t===e||vt[e]?.includes(t)===!0)}function oe(t){return t.refreshGeneration??t.generation}function Re(t){let r=t.trim().replace(/https\\:\/\//gi,"https://").match(/https?:\/\/[^\s<>"，。]+/i)?.[0];if(!r)return!1;try{return new URL(r).hostname.toLowerCase()==="163cn.tv"}catch{return!1}}function F(t){let r=t.trim().replace(/https\\:\/\//gi,"https://").match(/https?:\/\/[^\s<>"，。]+/i)?.[0];if(!r)throw new Error("\u8BF7\u7C98\u8D34\u5B8C\u6574\u7684\u6B4C\u5355\u5206\u4EAB\u94FE\u63A5");let n=new URL(r),i=n.hostname.toLowerCase(),s=new URL(n.hash.startsWith("#/")?n.origin+n.hash.slice(1):n.href),a,o;if(i==="music.163.com"||i==="y.music.163.com"?(a="ncm",o=s.searchParams.get("id"),/playlist/.test(s.pathname)||(o=null)):i==="y.qq.com"||i==="i.y.qq.com"||i==="i2.y.qq.com"?(a="qq",o=s.searchParams.get("id")||s.searchParams.get("disstid")||s.pathname.match(/playlist\/(\w+)/)?.[1]):i==="www.kugou.com"||i==="m.kugou.com"?(a="kugou",o=s.searchParams.get("specialid")||s.searchParams.get("id")||s.pathname.match(/special\/(\d+)/)?.[1]||s.pathname.match(/songlist\/(gcid_[\w.-]+)/i)?.[1]):i==="www.kuwo.cn"||i==="m.kuwo.cn"?(a="kuwo",o=s.pathname.match(/playlist(?:_detail)?\/(\d+)/)?.[1]||s.searchParams.get("pid")):i==="music.douyin.com"||i==="www.qishui.com"?(a="qishui",o=s.searchParams.get("playlist_id")||s.pathname.match(/playlist\/(\w+)/)?.[1]):i==="www.bilibili.com"||i==="space.bilibili.com"?(a="bili",o=s.searchParams.get("fid")||s.searchParams.get("media_id")||s.searchParams.get("mlid")||s.pathname.match(/\/list\/(?:ml)?(\d+)/)?.[1]):i==="music.youtube.com"||i==="www.youtube.com"?(a="ytm",o=s.searchParams.get("list")):i==="open.spotify.com"?(a="spotify",o=s.pathname.match(/playlist\/([\w]+)/)?.[1]):i==="music.apple.com"?(a="apple",o=s.pathname.match(/playlist\/(?:[^/]+\/)?([^/?]+)/)?.[1]):i==="tidal.com"||i==="listen.tidal.com"?(a="tidal",o=s.pathname.match(/playlist\/([\w-]+)/)?.[1]):(i==="www.deezer.com"||i==="deezer.com")&&(a="deezer",o=s.pathname.match(/playlist\/(\d+)/)?.[1]),!a||!o||!/^[\w.-]{1,200}$/.test(o))throw new Error("\u672A\u8BC6\u522B\u5230\u6B4C\u5355 ID\uFF0C\u8BF7\u5728\u5E73\u53F0\u4E2D\u5C55\u5F00\u5206\u4EAB\u94FE\u63A5\uFF0C\u6216\u6539\u7528\u6587\u4EF6\u5BFC\u5165");return{platform:a,id:o,url:n.href}}function $(t){return t.platform&&t.platformId?`${t.platform}:${t.platformId}`:JSON.stringify([t.locations??[],t.title??"",t.artist??"",t.album??"",t.duration??null])}function _(t,e,r){let n=new Map;for(let i of t){let s=$(i.original),a=n.get(s)??{entries:[],cursor:0};a.entries.push(i),n.set(s,a)}return e.map((i,s)=>{let a=n.get($(i)),o=a?.entries[a.cursor++];return o?{...o,original:i,position:s}:{entryId:r(),original:i,position:s,revision:0,resolution:{state:"pending"}}})}var Tr=new Intl.Collator("zh",{numeric:!0,sensitivity:"base"}).compare;function R(t){let e=U(t);return{id:t.id,...t.isrc?{isrc:t.isrc}:{},...t.queueEntryId!==void 0?{queueEntryId:t.queueEntryId}:{},title:t.title,artist:t.artist,...t.artists!==void 0?{artists:t.artists.map(r=>({...r}))}:{},album:t.album,...t.releaseDate!==void 0?{releaseDate:t.releaseDate}:{},...t.genre!==void 0?{genre:t.genre}:{},...t.albumArtist!==void 0?{albumArtist:t.albumArtist}:{},...t.albumId!==void 0?{albumId:t.albumId}:{},...t.discNumber!==void 0?{discNumber:t.discNumber}:{},...t.trackNumber!==void 0?{trackNumber:t.trackNumber}:{},filePath:t.filePath,fileName:t.fileName,...t.dir!==void 0?{dir:t.dir}:{},...t.subTrack!==void 0?{subTrack:t.subTrack}:{},...t.cueRange!==void 0?{cueRange:{...t.cueRange}}:{},...t.cueSheetPath!==void 0?{cueSheetPath:t.cueSheetPath}:{},...t.cueEncoding!==void 0?{cueEncoding:t.cueEncoding}:{},duration:t.duration,size:t.size,cover:t.cover,...t.coverSmall!==void 0?{coverSmall:t.coverSmall}:{},...t.coverSmallSource!==void 0?{coverSmallSource:t.coverSmallSource}:{},...t.coverSource!==void 0?{coverSource:t.coverSource}:{},lyrics:null,...t.source!==void 0?{source:t.source}:{},...t.ncmSongId!==void 0?{ncmSongId:t.ncmSongId}:{},...t.networkSource!==void 0?{networkSource:t.networkSource}:{},...t.audioFingerprint!==void 0?{audioFingerprint:{...t.audioFingerprint}}:{},...e==="local"&&t.streamUrl!==void 0?{streamUrl:t.streamUrl}:{},...t.streamQuality!==void 0?{streamQuality:t.streamQuality}:{},...t.format!==void 0?{format:t.format}:{},...t.sampleRate!==void 0?{sampleRate:t.sampleRate}:{},...t.bitrate!==void 0?{bitrate:t.bitrate}:{},...t.bitDepth!==void 0?{bitDepth:t.bitDepth}:{},...t.bpm!==void 0?{bpm:t.bpm}:{},...t.addedAt!==void 0?{addedAt:t.addedAt}:{},...t.replayGainTrackGainDb!==void 0?{replayGainTrackGainDb:t.replayGainTrackGainDb}:{},...t.replayGainAlbumGainDb!==void 0?{replayGainAlbumGainDb:t.replayGainAlbumGainDb}:{},...t.replayGainTrackPeak!==void 0?{replayGainTrackPeak:t.replayGainTrackPeak}:{},...t.replayGainAlbumPeak!==void 0?{replayGainAlbumPeak:t.replayGainAlbumPeak}:{},...t.r128TrackGainDb!==void 0?{r128TrackGainDb:t.r128TrackGainDb}:{},...t.r128AlbumGainDb!==void 0?{r128AlbumGainDb:t.r128AlbumGainDb}:{}}}function xt(t){let e={title:["title","name","trackname","songname","track","song","\u6B4C\u540D","\u6B4C\u66F2\u540D\u79F0","\u6B4C\u66F2"],artist:["artist","artists","artistname","\u6B4C\u624B","\u827A\u672F\u5BB6"],album:["album","albumname","\u4E13\u8F91"],duration:["duration","durationms","trackdurationms","durationseconds","totaltime","time","\u65F6\u957F"],isrc:["isrc"],location:["location","path","filepath","url","trackuri","trackurl","\u6587\u4EF6\u8DEF\u5F84","\u8DEF\u5F84"]},r={};for(let[n,i]of Object.entries(e)){let s=t.findIndex(a=>i.includes(a.toLowerCase().replace(/[\s_()-]/g,"")));s>=0&&(r[n]=s)}return r}function De(t,e=xt(t.columns)){if(e.title===void 0&&e.location===void 0)throw new Error("\u672A\u8BC6\u522B\u6B4C\u540D\u6216\u8DEF\u5F84\u5217\uFF0C\u8BF7\u4F7F\u7528\u542B Title / Artist / Album \u8868\u5934\u7684\u6587\u4EF6");if(t.rows.length>2e4)throw new Error("\u6B4C\u5355\u8D85\u8FC7 20,000 \u6761\u4E0A\u9650");return t.rows.map(r=>{let n=d=>e[d]===void 0?void 0:r[e[d]]||void 0,i=n("duration"),s=i?.split(":").reduce((d,m)=>d*60+Number(m),0),a=s&&Number.isFinite(s)?s/(/durationms|totaltime/i.test(t.columns[e.duration].replace(/[\s_()-]/g,""))?1e3:1):void 0,o=n("location"),l=o&&t.basePath?At(o,t.basePath):o,u=l?.match(/(?:spotify:track:|https:\/\/open\.spotify\.com\/track\/)([\w]+)/)?.[1];return{title:n("title"),artist:n("artist"),album:n("album"),isrc:n("isrc"),duration:a,locations:l?[l]:[],...u?{platform:"spotify",platformId:u}:{}}})}function At(t,e){if(/^[a-z][\w+.-]*:/i.test(t)&&!/^file:/i.test(t)&&!/^[a-z]:[\\/]/i.test(t)||/^[a-z]:[\\/]|^\\\\|^\//i.test(t))return t;try{let r=/^[a-z]:[\\/]/i.test(e),n=r?`file:///${e.replaceAll("\\","/")}`:`file://${e}`,i=new URL(t.replaceAll("\\","/"),n),s=decodeURIComponent(i.pathname);return r?s.replace(/^\//,"").replaceAll("/","\\"):s}catch{return t}}var Mr=new Intl.Collator("zh-Hans-CN-u-co-pinyin");var le=t=>typeof t=="string"&&/^[1-9]\d{0,15}$/.test(t),ue=t=>typeof t=="string"&&!!t.trim()&&t.length<=2048&&!t.includes("\0");function Ue(t){if(!t||typeof t!="object"||Array.isArray(t))return;let e=t;if(!(!le(e.recordingId)||!le(e.releaseId)||!ue(e.title)||!ue(e.album)||typeof e.durationSeconds!="number"||!Number.isFinite(e.durationSeconds)||e.durationSeconds<=0||!Array.isArray(e.artists)||!e.artists.length||e.artists.length>64||!e.artists.every(r=>r&&le(r.id)&&ue(r.name))||JSON.stringify(e).length>16384))return{recordingId:e.recordingId,releaseId:e.releaseId,title:e.title,album:e.album,durationSeconds:e.durationSeconds,artists:e.artists.map(r=>({id:r.id,name:r.name}))}}function Be(t){if(t=Ct(t),!t||t.scope!=="audio_file")return[];let e=t.ncm?.artists.map(r=>r.name)??(t.artists?.origin==="audio_tag"?t.artists.value:[]);return[...new Set(e.map(r=>r.trim()).filter(Boolean))].map(r=>({name:r}))}function Ct(t){if(!t||typeof t!="object"||Array.isArray(t))return;let e=t;if(e.version!==1||!["audio_file","cue_track"].includes(String(e.scope)))return;let r={version:1,scope:e.scope},n=Ue(e.ncm);n&&(r.ncm=n);let i=16384,s=o=>{if(typeof o!="string"||!o.trim())return;let l=Math.min(2048,i);o.length>l&&(r.truncated=!0);let u=o.trim().slice(0,l);return i-=u.length,u||void 0},a=o=>Array.isArray(o)?(o.length>64&&(r.truncated=!0),o.slice(0,64).flatMap(l=>{let u=s(l);return u?[u]:[]})):[];for(let o of["title","artist","artists","album","albumArtist","albumArtists","genres","durationSeconds","trackNumber","trackTotal","discNumber","discTotal"]){let l=e[o];if(!(!l||!["audio_tag","cue","filename","manual","legacy"].includes(l.origin)))if(["artists","albumArtists","genres"].includes(o)){let u=a(l.value);u.length&&Object.assign(r,{[o]:{value:u,origin:l.origin}})}else if(["title","artist","album","albumArtist"].includes(o)){let u=s(l.value);u&&Object.assign(r,{[o]:{value:u,origin:l.origin}})}else typeof l.value=="number"&&Number.isFinite(l.value)&&l.value>0&&(o==="durationSeconds"||Number.isSafeInteger(l.value))&&Object.assign(r,{[o]:{value:l.value,origin:l.origin}})}if(e.musicbrainz&&typeof e.musicbrainz=="object"){let o=e.musicbrainz;r.musicbrainz={artistIds:a(o.artistIds),albumArtistIds:a(o.albumArtistIds)};for(let l of["recordingId","releaseTrackId","releaseId","releaseGroupId"])r.musicbrainz[l]=s(o[l])}return r.isrcs=a(e.isrcs),r.barcode=s(e.barcode),r.catalogNumbers=a(e.catalogNumbers),e.truncated===!0&&(r.truncated=!0),r}function Oe(t){let e=Array.isArray(t.artists)?t.artists.filter(s=>s&&typeof s.name=="string"&&s.name.trim()):void 0;if(e?.length&&(e.length>1||e[0].id!==void 0))return[...e];let r=Be(t.identityTags),n=e?.length===1&&r.length===1&&e[0].name.trim()===r[0].name;if(e?.length&&!n)return[...e];if(r.length>1||t.identityTags?.ncm?.artists?.length)return r;let i=typeof t.artist=="string"?t.artist:"";return Mt(r[0]?.name??i).map(s=>({name:s}))}function Mt(t){let e=[];for(let r of t.split(/\s+[&＆]\s+/u)){let n=r.split(/[/／]/u).map(i=>i.trim()).filter(Boolean);for(let i=0;i<n.length;i++){let s=/^ac$/i.test(n[i])&&/^dc$/i.test(n[i+1]??"")?`${n[i]}/${n[++i]}`:n[i];e.push(s)}}return[...new Set(e)]}function ce(t){let e=typeof t.fileName=="string"?t.fileName:(typeof t.filePath=="string"?t.filePath:"").split(/[\\/]/).pop()||t.id,{queueEntryId:r,...n}=t,i=Oe(t);return{...n,...i.length?{artists:i}:{},source:typeof t.source=="string"?U({id:t.id,source:t.source}):"local",title:typeof t.title=="string"?t.title:e,artist:typeof t.artist=="string"?t.artist:"\u672A\u77E5\u827A\u672F\u5BB6",album:typeof t.album=="string"?t.album:"\u672A\u77E5\u4E13\u8F91",filePath:typeof t.filePath=="string"?t.filePath:"",fileName:e,duration:typeof t.duration=="number"&&Number.isFinite(t.duration)?t.duration:0,size:typeof t.size=="number"&&Number.isFinite(t.size)?t.size:0,cover:typeof t.cover=="string"?t.cover:null,lyrics:typeof t.lyrics=="string"?t.lyrics:null}}var Vr=2*1024*1024;function _e(t){if(!t||typeof t!="object"||Array.isArray(t))return null;let e=t,r=e.startSeconds,n=e.endSeconds,i=e.pregapSeconds===void 0?0:e.pregapSeconds,s=e.virtualPregapSeconds===void 0?0:e.virtualPregapSeconds,a=e.sourcePregapSeconds===void 0?0:e.sourcePregapSeconds;return typeof r!="number"||typeof n!="number"||typeof i!="number"||typeof s!="number"||typeof a!="number"||!Number.isFinite(r)||!Number.isFinite(n)||!Number.isFinite(i)||!Number.isFinite(s)||!Number.isFinite(a)||r<0||n<=r||i<0||s<0||a<0||a>r||n>Number.MAX_SAFE_INTEGER?null:{startSeconds:r,endSeconds:n,pregapSeconds:i,virtualPregapSeconds:s,sourcePregapSeconds:a}}function $e(t){return(typeof t=="string"?t:String(t)).replace(/(MUSIC_U=)[^;\s]+/gi,"$1[REDACTED]").replace(/(__csrf=)[^;\s]+/gi,"$1[REDACTED]").replace(/(Authorization\s*:\s*Bearer\s+)[^\s,;]+/gi,"$1[REDACTED]").replace(/((?:X-Api-Key|X-Signature)\s*:\s*)[^\s,;]+/gi,"$1[REDACTED]").replace(/([?&](?:password|captcha|token|cookie|csrf|secret|api[-_]?key|apikey|signature)=)[^&\s]+/gi,"$1[REDACTED]").replace(/((?:password|token|cookie|secret|credential|api[-_.:]?key|apikey|bearer|signing[-_.:]?key|client[-_.:]?secret)\s*[:=]\s*)[^\s,;]+/gi,"$1[REDACTED]")}var B=t=>typeof t=="string"?t.slice(0,32768):void 0,x=t=>typeof t=="number"&&Number.isFinite(t)?t:void 0,Lt=t=>_e(t)??void 0;function Rt(t){if(!(!t||x(t.bpm)===void 0||x(t.confidence)===void 0||x(t.algorithmVersion)===void 0||typeof t.analyzedAt!="string"))return{bpm:t.bpm,confidence:t.confidence,source:"analyzed",analyzedAt:t.analyzedAt.slice(0,128),algorithmVersion:t.algorithmVersion,variableTempo:typeof t.variableTempo=="boolean"?t.variableTempo:void 0,bpmRange:Array.isArray(t.bpmRange)&&x(t.bpmRange[0])!==void 0&&x(t.bpmRange[1])!==void 0?[t.bpmRange[0],t.bpmRange[1]]:void 0}}function de(t){let e=t instanceof Error?t.message:String(t);return $e(e.replace(/\b(?:https?|smb|sftp|ftp):\/\/[^\s"'<>]+/gi,"<media-url>")).slice(0,4096)}function Fe(t,e){let r=ce({...t});return{id:r.id,queueEntryId:e??(typeof t.queueEntryId=="string"?t.queueEntryId:void 0),title:r.title.slice(0,32768),artist:r.artist.slice(0,32768),album:r.album.slice(0,32768),albumId:B(r.albumId),artists:Array.isArray(r.artists)?r.artists.slice(0,128).filter(n=>n&&typeof n.name=="string").map(n=>({id:typeof n.id=="number"?x(n.id):B(n.id),name:n.name.slice(0,32768)})):void 0,source:B(r.source),ncmSongId:x(r.ncmSongId),mvId:typeof r.mvId=="string"&&r.mvId.trim()?r.mvId.trim().slice(0,128):void 0,duration:r.duration,size:r.size,format:B(r.format),sampleRate:x(r.sampleRate),bitrate:x(r.bitrate),bitDepth:x(r.bitDepth),discNumber:x(r.discNumber),trackNumber:x(r.trackNumber),releaseDate:B(r.releaseDate),subTrack:B(r.subTrack),genre:r.genre===null?null:B(r.genre),albumArtist:B(r.albumArtist),addedAt:x(r.addedAt),bpm:x(r.bpm),bpmAnalysis:Rt(r.bpmAnalysis),isrc:B(r.isrc),cueRange:Lt(r.cueRange),mediaPart:r.mediaPart&&typeof r.mediaPart.groupId=="string"&&typeof r.mediaPart.groupTitle=="string"&&typeof r.mediaPart.title=="string"&&x(r.mediaPart.index)!==void 0&&x(r.mediaPart.count)!==void 0?{groupId:r.mediaPart.groupId.slice(0,32768),groupTitle:r.mediaPart.groupTitle.slice(0,32768),title:r.mediaPart.title.slice(0,32768),index:r.mediaPart.index,count:r.mediaPart.count}:void 0}}var W=class{constructor(e){k(this,"options");k(this,"previews",new Map);k(this,"reads",new Map);k(this,"stopped",!1);this.options=e}ids(){return[...this.previews.keys()]}read(e){return this.previews.get(e)?.playlist.imported}has(e){return this.previews.has(e)}get(e,r){let n=this.previews.get(e);if(!n)throw new Error("\u6682\u5B58\u6B4C\u5355\u5DF2\u4E0D\u5B58\u5728");if(r!==void 0&&r!==n.revision)throw Object.assign(new Error("\u6682\u5B58\u6B4C\u5355\u5DF2\u66F4\u65B0\uFF0C\u8BF7\u91CD\u65B0\u8BFB\u53D6"),{code:"STALE_REVISION"});return n}changed(e,r=!1){e.revision++,r||(e.lastEditRevision=e.revision),this.options.changed()}create(e){if(this.stopped)throw new Error("Playlist previews are shutting down");let r=new Date(this.options.now()).toISOString(),n={playlist:{id:`pl_${this.options.newId()}`,name:e.name,trackIds:[],transient:!0,createdAt:r,imported:{version:1,source:e.source,entries:_([],e.songs,this.options.newId),complete:e.complete,expectedTotal:e.total,importedAt:r,generation:this.options.newId(),membershipRevision:0}},document:e,configuration:{},lastEditRevision:0,revision:0,reading:!1,saving:!1,error:null};return this.previews.set(n.playlist.id,n),n}list(e=0,r=200){return{total:this.previews.size,items:this.ids().slice(e,e+r).map(n=>this.status(n))}}configuration(e){return structuredClone(this.get(e).configuration)}status(e){let r=this.get(e),n=r.playlist.imported;return structuredClone({id:e,revision:r.revision,name:r.playlist.name,source:n.source,reading:r.reading,saving:r.saving,complete:n.complete,count:n.entries.length,total:n.expectedTotal??null,error:r.error,page:r.page,retrying:r.retrying,plugin:r.plugin,failedAt:r.failedAt,firstError:r.firstError,warnings:r.document.warnings,columnCount:r.document.columns?.length??0,playlistCount:r.document.playlists?.length??0})}choices(e,r,n,i=0,s=200){let a=this.get(e,r),o=a.document.playlists??[],l=a.document.columns??[];return{revision:r,offset:i,total:n==="columns"?l.length:o.length,items:n==="columns"?l.slice(i,i+s).map((u,d)=>({index:i+d,name:u})):o.slice(i,i+s).map((u,d)=>({index:i+d,name:u.name,count:u.songs.length}))}}page(e,r,n=0,i=200){let s=this.get(e,r),a=s.playlist.imported.entries;return structuredClone({revision:r,offset:n,total:a.length,items:a.slice(n,n+i).map(o=>{let{locations:l,...u}=o.original;return{id:o.entryId,original:u,state:o.resolution.state,...o.resolution.message?{message:de(o.resolution.message)}:{},track:o.resolution.track?Fe(o.resolution.track,o.entryId):null}})})}start(e,r,epoch){
  if(this.reads.size) throw Error("已有歌单正在读取，请先取消");
  const prev=Q && this.previews.get(Q.id);
  const retry=prev?.interrupted && prev.epoch===epoch && prev.playlist.imported.source.url===e;
  const resume=retry ? {songs:prev.playlist.imported.entries.map(x=>x.original),
    total:prev.playlist.imported.expectedTotal,plugin:prev.plugin} : null;
  let n=retry ? prev : this.create({name:"\u8BFB\u53D6\u4E2D\u7684\u6B4C\u5355",songs:[],source:{kind:"platform",label:"\u5E73\u53F0\u6B4C\u5355"},complete:!1,warnings:[]});n.reading=true;
  n.epoch=epoch;
  n.interrupted=false;
  n.retrying=!!retry;
  n.error=null;
  n.failedAt=null;
  delete n.playlist.imported.readError;
  n.page=retry ? n.page : 1;
  this.changed(n);
  let i=n.playlist.id,s=new AbortController,a=this.options.reader(e,{
    signal:s.signal,credentials:r,resume,
    onRequest:plugin=>{n.plugin=plugin;this.changed(n)},
    onInterrupted:()=>{n.interrupted=true},
    onLink:o=>{n.playlist.imported.source={kind:"platform",label:o.platform,platform:o.platform,playlistId:o.id,url:o.url},this.changed(n)},onPage:o=>{let l=n.playlist.imported,u=l.entries.length;l.entries.push(..._([],o.songs,this.options.newId).map(d=>({...d,position:d.position+u}))),l.membershipRevision++,l.expectedTotal=o.total,n.playlist.name=o.name||n.playlist.name,n.retrying=false,o.hasMore&&n.page++,this.changed(n),this.options.reconcile()}}).then(o=>{n.document=o,n.playlist.name=o.name,n.playlist.imported.complete=true;n.firstError=null}).catch(o=>{
    n.failedAt=Date.now();
    n.retrying=false;
    n.error=s.signal.aborted?"\u8BFB\u53D6\u5DF2\u53D6\u6D88\uFF0C\u5DF2\u8BFB\u6761\u76EE\u4FDD\u7559\u4E3A\u201C\u4E0D\u5B8C\u6574\u201D\uFF0C\u53EF\u91CD\u65B0\u8BFB\u53D6":de(o);
    if(!s.signal.aborted) n.firstError??=n.error;
    n.playlist.imported.readError=n.error}).finally(()=>{n.reading=!1,this.reads.delete(i),this.changed(n),this.options.reconcile()});return this.reads.set(i,{controller:s,work:a}),this.options.changed(),this.status(i)}async file(e){let r=await this.options.chooseFile(e);if(e.throwIfAborted(),!r)return null;let n=await this.options.readFile(r,e);e.throwIfAborted();let i=this.create(n);return this.changed(i),this.options.reconcile(),this.status(i.playlist.id)}withFileMatchingProgress(e){let r=this.get(e.id);return r.document.source.kind==="file"&&e.revision>=r.lastEditRevision&&e.revision<r.revision?{...e,revision:r.revision}:e}configure(e){let r=this.get(e.id,e.revision);if(r.reading||r.saving)throw Object.assign(new Error("\u8BF7\u7B49\u5F85\u8BFB\u53D6\u6216\u4FDD\u5B58\u5B8C\u6210"),{code:"BUSY"});let n=r.playlist.imported.entries.map(a=>a.original),i=r.playlist.name;if(e.playlistIndex!==void 0){let a=r.document.playlists?.[e.playlistIndex];if(!a)throw new Error("\u6587\u4EF6\u4E2D\u4E0D\u5B58\u5728\u6B64\u6B4C\u5355");n=a.songs,i=a.name}if(e.columns){if(!r.document.table)throw new Error("\u6B64\u6587\u4EF6\u6CA1\u6709\u53EF\u6620\u5C04\u7684\u5217");for(let a of Object.values(e.columns))if(a!==void 0&&a>=r.document.table.columns.length)throw new Error("\u5217\u7F16\u53F7\u8D85\u51FA\u6587\u4EF6\u8303\u56F4");n=De(r.document.table,e.columns)}let s=r.playlist.imported;return(e.columns||e.playlistIndex!==void 0)&&(s.entries=_(s.entries,n,this.options.newId),s.expectedTotal=n.length,s.generation=this.options.newId(),s.membershipRevision++),e.columns&&(r.configuration.columns={...e.columns}),e.playlistIndex!==void 0&&(r.configuration.playlistIndex=e.playlistIndex),r.playlist.name=e.name?.trim()||i,this.changed(r),this.options.reconcile(e.columns||e.playlistIndex!==void 0?e.id:void 0),this.status(e.id)}bind(e,r,n,i){let s=this.get(e,r);if(s.saving)throw Object.assign(new Error("\u6B4C\u5355\u6B63\u5728\u4FDD\u5B58"),{code:"BUSY"});let a=s.playlist.imported.entries.find(o=>o.entryId===n);if(!a)throw new Error("\u6682\u5B58\u6761\u76EE\u5DF2\u4E0D\u5B58\u5728");return a.manualBinding=i?R(i):void 0,a.resolution={state:"pending"},a.revision++,this.changed(s),this.options.reconcile(e),this.status(e)}apply(e,r,n){let i=this.previews.get(e);if(!i||i.playlist.imported.generation!==r)return Promise.resolve();let s=new Map(n.map(o=>[o.entryId,o])),a=!1;for(let o of i.playlist.imported.entries){let l=s.get(o.entryId);l?.revision===o.revision&&(o.resolution={...structuredClone(l.resolution),...l.resolution.track?{track:R(l.resolution.track)}:{}},a=!0)}return a&&this.changed(i,!0),Promise.resolve()}async cancel(e){let r=this.reads.get(e);r?.controller.abort(),await r?.work}async discard(e,r){if(this.get(e,r).saving)throw Object.assign(new Error("\u6B4C\u5355\u6B63\u5728\u4FDD\u5B58"),{code:"BUSY"});this.previews.delete(e),this.options.reconcile(),this.options.changed(),await this.cancel(e)}async save(e,r){let n=this.get(e.id,e.revision);if(n.reading||!n.playlist.imported.complete)throw new Error("\u6B4C\u5355\u5C1A\u672A\u5B8C\u6574\u8BFB\u53D6\uFF0C\u5B8C\u6210\u540E\u624D\u80FD\u4FDD\u5B58");if(n.saving)throw Object.assign(new Error("\u6B4C\u5355\u6B63\u5728\u4FDD\u5B58"),{code:"BUSY"});n.saving=!0,this.changed(n);try{let i=await this.options.save(structuredClone(n.playlist),e,r);return this.previews.delete(e.id),this.options.reconcile(),i}finally{n.saving=!1,this.changed(n)}}async shutdown(){this.stopped=!0;for(let e of this.reads.values())e.controller.abort();await Promise.all([...this.reads.values()].map(e=>e.work))}};function Qe(t){return t.replace(/^\uFEFF/,"").trim()}function ze(t){return t.trim().replace(/\//g,"\\").replace(/\\+/g,"\\").toLocaleLowerCase("en-US")}function qe(t){let e=t.replace(/\\/g,"/");return e.slice(e.lastIndexOf("/")+1).toLocaleLowerCase("en-US")}function Nt(t){if(new TextEncoder().encode(t).byteLength>8388608)throw new Error("\u6B4C\u5355\u6587\u4EF6\u8D85\u8FC7 8 MiB \u5BFC\u5165\u4E0A\u9650")}function Ve(t,e,r){if(!r.path||r.path.includes("\0")){e.push("\u5DF2\u8DF3\u8FC7\u7A7A\u8DEF\u5F84\u6216\u5305\u542B NUL \u5B57\u7B26\u7684\u6761\u76EE");return}if(t.length>=2e4)throw new Error(`\u6B4C\u5355\u6761\u76EE\u8D85\u8FC7 ${2e4.toLocaleString()} \u9996\u4E0A\u9650`);t.push(r)}function Dt(t){let e=/^#EXTINF:([+-]?\d+(?:\.\d+)?)\s*,\s*(.*)$/i.exec(t);if(!e)return{};let r=Number(e[1]);return{...Number.isFinite(r)&&r>=0?{durationSeconds:r}:{},...e[2]?{title:e[2].trim()}:{}}}function je(t,e){let r=[],n=[],i={};for(let s of t.split(/\r?\n/)){let a=Qe(s);if(a){if(/^#EXTINF:/i.test(a)){i=Dt(a);continue}a.startsWith("#")||(Ve(r,n,{path:a,...i}),i={})}}return{format:e,entries:r,warnings:n}}function Ut(t){let e=new Map,r=[],n=!1;for(let s of t.split(/\r?\n/)){let a=Qe(s);if(!a||a.startsWith(";")||a.startsWith("#"))continue;if(/^\[playlist\]$/i.test(a)){n=!0;continue}if(!n)continue;let o=a.indexOf("=");if(o<=0)continue;let l=a.slice(0,o).trim(),u=a.slice(o+1).trim(),d=/^(file|title|length)(\d+)$/i.exec(l);if(!d)continue;let m=Number(d[2]);if(!Number.isSafeInteger(m)||m<1||m>2e4){r.push(`\u5DF2\u8DF3\u8FC7\u975E\u6CD5 PLS \u6761\u76EE\u5E8F\u53F7: ${l}`);continue}let c=e.get(m)??{};if(d[1].toLocaleLowerCase()==="file"&&(c.path=u),d[1].toLocaleLowerCase()==="title"&&(c.title=u),d[1].toLocaleLowerCase()==="length"){let g=Number(u);Number.isFinite(g)&&g>=0&&(c.durationSeconds=g)}e.set(m,c)}let i=[];for(let[,s]of[...e.entries()].sort(([a],[o])=>a-o)){if(!s.path){r.push("\u5DF2\u8DF3\u8FC7\u6CA1\u6709 FileN \u7684 PLS \u6761\u76EE");continue}Ve(i,r,s)}return{format:"pls",entries:i,warnings:r}}function Je(t,e){Nt(t);let r=e.trim().split(".").pop()?.toLocaleLowerCase("en-US");if(r==="pls")return Ut(t);if(r==="m3u8")return je(t,"m3u8");if(r==="m3u")return je(t,"m3u");throw new Error("\u4EC5\u652F\u6301 M3U\u3001M3U8 \u548C PLS \u6B4C\u5355\u6587\u4EF6")}function Ge(t){return t.replace(/\\/g,"/")}function Xe(t){let e=[t==="pls"?"[playlist]":"#EXTM3U"],r=0;return{append(n){let i=++r,s=n.artist?`${n.artist} - ${n.title}`:n.title,a=Math.max(0,Math.round(n.duration||0));t==="pls"?e.push(`File${i}=${Ge(n.filePath)}`,`Title${i}=${s}`,`Length${i}=${a}`):e.push(`#EXTINF:${a},${s}`,Ge(n.filePath))},finish(){let n=t==="pls"?[`NumberOfEntries=${r}`,"Version=2"]:[];return`${[...e,...n].join(`\r
`)}\r
`}}}function Ke(t,e){let r=[],n=[],i=[],s=new Set,a=new Map(e.map(o=>[ze(o.filePath),o]));for(let o of t){if(a.has(ze(o.filePath)))continue;let l=qe(o.filePath||o.fileName),u=e.filter(c=>!s.has(c.id)&&qe(c.filePath)===l),d=e.filter(c=>s.has(c.id)?!1:c.title.trim().toLocaleLowerCase()===o.title.trim().toLocaleLowerCase()&&c.artist.trim().toLocaleLowerCase()===o.artist.trim().toLocaleLowerCase()&&Math.abs((c.duration||0)-(o.duration||0))<=2),m=u.length===1?u:d;m.length===1?(s.add(m[0].id),r.push({trackId:o.id,fromPath:o.filePath,toTrack:m[0]})):m.length>1||u.length>1?i.push(o.id):n.push(o.id)}return{relocations:r,unresolvedTrackIds:n,ambiguousTrackIds:i}}function z(t){return(t??"").normalize("NFKC").trim().toLowerCase().replace(/\s+/g," ")}function me(t){return(t.title+" "+t.album).match(/\blive\b|现场|\bremaster(?:ed)?\b|重制|\bacoustic\b|\bunplugged\b|不插电|\binstrumental\b|伴奏/gi)?.map(e=>e.toLowerCase()).sort().join(":")??""}var j=t=>!!t&&!/^(?:未知(?:歌手|艺术家|专辑|歌曲)?|unknown(?: artist| album| title)?)$/i.test(t.trim());function Ye(t){return(t||"").normalize("NFKC").toLowerCase().match(/\blive\b|现场|演唱会|\bremaster(?:ed)?\b|重制|\bacoustic\b|\bunplugged\b|不插电|\binstrumental\b|伴奏|\bcover\b|翻唱|\bdemo\b|\bkaraoke\b|卡拉ok|\bremix\b|混音|\bradio edit\b|\bexplicit\b|\bclean\b|\bmono\b|\bstereo\b|\bsped up\b|\bslowed(?:\s*\+?\s*reverb)?\b/gi)?.sort().join(":")||""}function fe(t,e){return t.platform&&t.platformId&&O(U(e),t.platform)&&(e.id===`${U(e)}:${t.platformId}`||t.platform==="ncm"&&String(e.ncmSongId)===t.platformId)||t.isrc&&e.isrc&&t.isrc.replace(/-/g,"").toUpperCase()===e.isrc.replace(/-/g,"").toUpperCase()?!0:!j(t.title)||!j(t.artist)||!j(e.title)||!j(e.artist)||z(t.title)!==z(e.title)||z(t.artist)!==z(e.artist)||me({id:"import",title:t.title,artist:t.artist,album:t.album})!==me(e)||Ye(`${t.title} ${t.album}`)!==Ye(`${e.title} ${e.album||""}`)?!1:t.duration&&e.duration?Math.abs(t.duration-e.duration)<=3:j(t.album)&&j(e.album)&&z(t.album)===z(e.album)}function pe(t,e){let r=[...new Map(e.filter(n=>fe(t,n)).map(n=>[`${U(n)}:${n.id}`,n])).values()];return{track:r.length===1?r[0]:void 0,ambiguous:r.length>1}}function he(t){let e=t instanceof Error?t.message:String(t);return{state:/429|RATE_LIMIT|限流|too many/i.test(e)?"rate-limit":/LOGIN|401|403|登录|权限|会员|地域|地区|版权/i.test(e)?"login":"network",message:e}}function We(t){function e(n,i){return!!(i.getPlaybackUrl&&n.id&&n.source)}async function r(n,i){let s=g=>({...g,checkedAt:new Date((t.now??Date.now)()).toISOString()});if(n.manualBinding){let g=n.manualBinding;if(!g.source||g.source==="local")return s(await t.authorizeLocal(g)?{state:"local",track:g,message:"\u624B\u52A8\u7ED1\u5B9A"}:{state:"missing",message:"\u624B\u52A8\u7ED1\u5B9A\u7684\u672C\u5730\u6587\u4EF6\u5DF2\u5931\u6548\uFF0C\u8BF7\u91CD\u65B0\u9009\u6E90"});let f=t.providers.get(g.source);return!f||f.isEnabled&&!await f.isEnabled()?s({state:"login",message:"\u624B\u52A8\u7ED1\u5B9A\u7684\u97F3\u6E90\u672A\u542F\u7528"}):s(e(g,f)?{state:"streaming",track:g,message:"\u624B\u52A8\u7ED1\u5B9A"}:{state:"missing",message:"\u624B\u52A8\u7ED1\u5B9A\u97F3\u6E90\u5F53\u524D\u4E0D\u53EF\u7528\uFF0C\u8BF7\u91CD\u65B0\u9009\u6E90"})}let a=n.original,o=await t.localCandidates(a,i);i.throwIfAborted();let l=[];if(o.exactPath&&await t.authorizeLocal(o.exactPath))return s({state:"local",track:o.exactPath});for(let g of o.candidates)await t.authorizeLocal(g)&&l.push(g);let u=pe(a,l);if(u.track)return s({state:"local",track:u.track});let d=u.ambiguous||!!o.ambiguous,m=[],c=t.providers.list().filter(g=>g.getPlaybackUrl).sort((g,f)=>Number(O(f.id,a.platform))-Number(O(g.id,a.platform)));for(let g of c)if(i.throwIfAborted(),!(g.isEnabled&&!await g.isEnabled()))try{if(O(g.id,a.platform)&&a.platformId&&!a.unavailableReason){let h={id:`${g.id}:${a.platformId}`,source:g.id,title:a.title||"\u4FE1\u606F\u7F3A\u5931",artist:a.artist||"",album:a.album||"",duration:a.duration||0,filePath:`${g.id}:${a.platformId}`,fileName:a.title||"\u4FE1\u606F\u7F3A\u5931",size:0,cover:a.cover??null,coverSource:a.coverSource??a.cover??null,coverSmall:a.coverSmall??null,coverSmallSource:a.coverSmallSource??a.coverSource??a.cover??null,lyrics:null,...g.id==="ncm"?{ncmSongId:Number(a.platformId)}:{}};if(e(h,g))return s({state:"streaming",track:h})}if(!g.searchSongs||!a.title||!a.artist)continue;let f=[],b=0;for(;;){let h=await t.schedule(g.id,()=>g.searchSongs(`${a.title} ${a.artist}`,100,b,{signal:i}),i);if(!h||!Array.isArray(h.items)||!Number.isFinite(h.total))throw new Error("\u97F3\u6E90\u8FD4\u56DE\u4E86\u65E0\u6548\u641C\u7D22\u7ED3\u679C");if(f.push(...h.items),b+=h.items.length,b>=h.total)break;if(!h.items.length||b>=1e3){d=!0;break}}let p=pe(a,f);if(d||(d=p.ambiguous),p.track&&b>=f.length&&b<1e3&&e(p.track,g))return s({state:"streaming",track:p.track})}catch(f){i.throwIfAborted(),m.push(he(f))}return d?s({state:"ambiguous",message:"\u5B58\u5728\u591A\u4E2A\u5019\u9009\u6216\u7248\u672C\u4E0D\u786E\u5B9A\uFF0C\u8BF7\u624B\u52A8\u9009\u6E90"}):m.length?s(m.find(g=>g.state==="rate-limit")??m[0]):s({state:"missing",message:a.unavailableReason||"\u6CA1\u6709\u627E\u5230\u51C6\u786E\u4E14\u53EF\u64AD\u653E\u7684\u97F3\u6E90"})}return{resolve:r}}var H=class{constructor(e){k(this,"options");k(this,"resolver");k(this,"jobs",new Map);k(this,"tails",new Map);k(this,"progress",new Map);k(this,"paused",new Set);k(this,"active",!1);k(this,"rematchController");k(this,"rematchWork");this.options=e,this.resolver=We({...e,schedule:(r,n,i)=>this.schedule(r,n,i)})}async schedule(e,r,n){let i=(this.tails.get(e)??Promise.resolve()).catch(()=>{}).then(async()=>{n.throwIfAborted();try{return await r()}finally{await this.options.delay(300,n)}});this.tails.set(e,i);try{return await i}finally{this.tails.get(e)===i&&this.tails.delete(e)}}status(e){return structuredClone(this.progress.get(e)??null)}activate(){this.active=!0,this.reconcile()}rematch(){if(!this.active)return;this.rematchController?.abort();let e=new AbortController;this.rematchController=e,this.rematchWork=this.options.delay(800,e.signal).then(()=>{if(this.active)for(let r of this.options.ids())this.start(r,!0)}).catch(r=>{e.signal.aborted||this.options.failed(r)})}reconcile(){if(!this.active)return;let e=new Set(this.options.ids());for(let[r,n]of this.jobs)(!e.has(r)||this.options.read(r)?.generation!==n.generation)&&n.controller.abort();for(let r of this.progress.keys())e.has(r)||this.progress.delete(r);for(let r of e)!this.paused.has(r)&&!this.jobs.has(r)&&this.options.read(r)?.entries.some(n=>n.resolution.state==="pending")&&this.start(r)}start(e,r=!1,n){if(!this.active)throw new Error("Playlist matching is not active");this.paused.delete(e),this.jobs.get(e)?.controller.abort();let i=this.options.read(e);if(!i)throw new Error("\u5916\u90E8\u6B4C\u5355\u5DF2\u4E0D\u5B58\u5728");let s=new AbortController,a=this.jobs.get(e)?.work,o=n?new Set(n):null,l=structuredClone(i.entries.filter(c=>o?o.has(c.entryId):r||c.resolution.state==="pending")),u={id:e,generation:i.generation,done:0,total:l.length,running:!0,error:null};this.progress.set(e,u);let d={generation:i.generation,controller:s,work:Promise.resolve()};this.jobs.set(e,d);let m=()=>this.jobs.get(e)===d&&this.options.read(e)?.generation===i.generation;return d.work=(async()=>{await a;let c=s.signal,g=new Map,f=[],b=!1,p=async()=>{if(!m()||!f.length)return;let h=f;f=[],await this.options.apply(e,i.generation,h)};try{for(let h of l){if(c.throwIfAborted(),!m())break;let y=h.manualBinding?h.entryId:$(h.original),w=g.get(y);w||(w=this.resolver.resolve(h,c).catch(v=>(c.throwIfAborted(),he(v))),g.set(y,w));let I=await w;c.throwIfAborted(),f.push({entryId:h.entryId,revision:h.revision,resolution:I}),u.done++,(f.length>=50||u.done===l.length)&&(await p(),this.options.changed(),await this.options.delay(0,c))}}catch(h){if(!c.aborted)throw b=!0,h}finally{if(this.jobs.get(e)===d){try{m()&&await p()}finally{this.jobs.delete(e),u.running=!1,this.options.changed()}b||this.reconcile()}}})().catch(c=>{this.paused.add(e),this.jobs.get(e)===d&&this.jobs.delete(e),u.running=!1,u.error=c instanceof Error?c.message:String(c),this.options.failed(c),this.options.changed()}),this.options.changed(),structuredClone(u)}async stop(e){this.paused.add(e);let r=this.jobs.get(e);r?.controller.abort(),await r?.work;let n=this.options.read(e);n&&await this.options.apply(e,n.generation,n.entries.filter(s=>s.resolution.state==="pending").map(s=>({entryId:s.entryId,revision:s.revision,resolution:{state:"cancelled",message:"\u8865\u5168\u5DF2\u53D6\u6D88\uFF0C\u53EF\u91CD\u65B0\u5339\u914D"}})));let i=this.progress.get(e);i&&(i.running=!1,this.options.changed())}async shutdown(){this.active=!1,this.rematchController?.abort(),await this.rematchWork;for(let e of this.jobs.values())e.controller.abort();await Promise.all([...this.jobs.values()].map(e=>e.work)),await Promise.allSettled(this.tails.values())}};function He(t){return async(e,r)=>{let{signal:n}=r;n.throwIfAborted();let i=Re(e)?await t.resolveShortLink(e,n):F(e);n.throwIfAborted(),r.onLink?.(i);let s=(await t.providers()).find(c=>O(c.id,i.platform));if(s?.isEnabled&&!await s.isEnabled())throw new Error("\u5BF9\u5E94\u97F3\u6E90\u5C1A\u672A\u542F\u7528\uFF0C\u8BF7\u542F\u7528\u540E\u91CD\u8BD5\uFF0C\u6216\u9009\u62E9\u6587\u4EF6\u5BFC\u5165");let a=r.resume?.songs??[],o=a.length,l,u,d=`${i.platform} \u6B4C\u5355`,m=r.resume?.total;
if(r.resume && (!s?.readPlaylistImportPage || s.pluginId!==r.resume.plugin)) throw Error("音源已变化，请重新读取");
for(;;){
  n.throwIfAborted();
  r.onRequest(s?.readPlaylistImportPage ? s.pluginId : null);
  let c;
  try {
    c=s?.readPlaylistImportPage ? await s.readPlaylistImportPage(i.id,o,100,{signal:n})
      : await t.readPage({link:i.url,offset:o,cursor:l,credentials:r.credentials},n);
  } catch (error) {
    if(s?.readPlaylistImportPage && !n.aborted) r.onInterrupted();
    throw error;
  }
if(n.throwIfAborted(),!c||!Array.isArray(c.songs)||!Number.isSafeInteger(c.total)||c.total<0||c.total>2e4||!Number.isSafeInteger(c.nextOffset)||c.nextOffset!==o+c.songs.length||typeof c.hasMore!="boolean")throw new Error("\u5E73\u53F0\u8FD4\u56DE\u4E86\u65E0\u6548\u6216\u8D85\u9650\u7684\u5206\u9875\uFF0C\u672A\u6807\u8BB0\u4E3A\u5B8C\u6574\u6B4C\u5355");if(c.hasMore&&(!c.songs.length||c.nextOffset<=o))throw new Error("\u5E73\u53F0\u5206\u9875\u6CA1\u6709\u524D\u8FDB\uFF0C\u8BF7\u91CD\u8BD5");if(s?.readPlaylistImportPage&&(m??(m=c.total),m!==c.total))throw new Error("\u6B4C\u5355\u5728\u8BFB\u53D6\u671F\u95F4\u53D1\u751F\u53D8\u5316\uFF0C\u8BF7\u91CD\u65B0\u8BFB\u53D6");let g=c.songs.map(f=>({...f,platform:f.platform??i.platform}));if(a.push(...g),a.length>2e4||!c.hasMore&&a.length!==c.total)throw new Error("\u6B4C\u5355\u6761\u76EE\u4E0D\u5B8C\u6574\uFF0C\u8BF7\u91CD\u8BD5\u6216\u4F7F\u7528\u6587\u4EF6\u5BFC\u5165");if(u=c.total,d=c.name||d,r.onPage?.({...c,songs:g}),!c.hasMore)break;o=c.nextOffset,l=c.nextCursor}return{name:d,songs:a,source:{kind:"platform",platform:i.platform,playlistId:i.id,url:i.url,label:i.platform},warnings:[],complete:!0,total:u}}}var Bt=new TextEncoder,Ot=new TextDecoder("utf-8",{fatal:!1}),N="ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/",X=new Uint8Array(256);X.fill(255);for(let t=0;t<N.length;t+=1)X[N.charCodeAt(t)]=t;X[45]=62;X[95]=63;function Ze(t){return Bt.encode(t)}function et(t){return Ot.decode(t)}function _t(t){let e="";for(let r=0;r<t.length;r+=1)e+=t[r].toString(16).padStart(2,"0");return e}function $t(t){let e=t.trim(),r=Math.floor(e.length/2),n=new Uint8Array(r),i=0;for(let s=0;s<r*2;s+=2){let a=Number.parseInt(e.slice(s,s+2),16);if(Number.isNaN(a))break;n[i]=a,i+=1}return i===r?n:n.subarray(0,i)}function Ft(t){let e="";for(let n=0;n<t.length;n+=16384){let i=t.subarray(n,Math.min(n+16384,t.length));e+=String.fromCharCode(...i)}return e}function zt(t){let e="";for(let r=0;r<t.length;r+=1)e+=String.fromCharCode(t[r]&127);return e}function qt(t){let e=new Uint8Array(t.length);for(let r=0;r<t.length;r+=1)e[r]=t.charCodeAt(r)&255;return e}function jt(t){let e=new Uint8Array(t.length*2);for(let r=0;r<t.length;r+=1){let n=t.charCodeAt(r);e[r*2]=n&255,e[r*2+1]=n>>>8&255}return e}function Gt(t){let e="",r=t.length-t.length%2;for(let n=0;n<r;n+=2)e+=String.fromCharCode(t[n]|t[n+1]<<8);return e}function tt(t,e=!1){let r="",n=t.length,i=0;for(;i+2<n;){let a=t[i]<<16|t[i+1]<<8|t[i+2];r+=N[a>>>18&63]+N[a>>>12&63]+N[a>>>6&63]+N[a&63],i+=3}let s=n-i;if(s===1){let a=t[i];r+=N[a>>>2&63]+N[(a&3)<<4]+(e?"":"==")}else if(s===2){let a=t[i]<<8|t[i+1];r+=N[a>>>10&63]+N[a>>>4&63]+N[(a&15)<<2]+(e?"":"=")}return e?r.replace(/\+/g,"-").replace(/\//g,"_"):r}function Qt(t){let e=[];for(let o=0;o<t.length;o+=1){let l=t.charCodeAt(o);if(l===61)break;let u=l<256?X[l]:255;u!==255&&e.push(u)}let r=Math.floor(e.length*3/4),n=new Uint8Array(r),i=0,s=0;for(;s+3<e.length;){let o=e[s]<<18|e[s+1]<<12|e[s+2]<<6|e[s+3];n[i++]=o>>>16&255,n[i++]=o>>>8&255,n[i++]=o&255,s+=4}let a=e.length-s;if(a===2){let o=e[s]<<12|e[s+1]<<6;n[i++]=o>>>10&255}else if(a===3){let o=e[s]<<18|e[s+1]<<12|e[s+2]<<6;n[i++]=o>>>16&255,n[i++]=o>>>8&255}return i===n.length?n:n.subarray(0,i)}function J(t,e="utf8"){switch(e.toLowerCase()){case"utf8":case"utf-8":return Ze(t);case"hex":return $t(t);case"base64":case"base64url":return Qt(t);case"latin1":case"binary":case"ascii":return qt(t);case"utf16le":case"ucs2":case"ucs-2":return jt(t);default:return Ze(t)}}function Vt(t,e="utf8"){switch(e.toLowerCase()){case"utf8":case"utf-8":return et(t);case"hex":return _t(t);case"base64":return tt(t,!1);case"base64url":return tt(t,!0);case"latin1":case"binary":return Ft(t);case"ascii":return zt(t);case"utf16le":case"ucs2":case"ucs-2":return Gt(t);default:return et(t)}}var Z=class t extends Uint8Array{static from(e,r,n){if(typeof r=="function"){let o=Uint8Array.from(e,r,n);return new t(o.buffer,o.byteOffset,o.byteLength)}let i=r,s=typeof n=="number"?n:void 0;if(typeof e=="string"){let l=J(e,typeof i=="string"?i:"utf8");return new t(l.buffer,l.byteOffset,l.byteLength)}if(e instanceof t){let o=new t(e.byteLength);return o.set(e),o}if(ArrayBuffer.isView(e)){let o=new Uint8Array(e.buffer,e.byteOffset,e.byteLength),l=new t(o.byteLength);return l.set(o),l}if(e instanceof ArrayBuffer||typeof SharedArrayBuffer<"u"&&e instanceof SharedArrayBuffer){let o=typeof i=="number"?i:0,l=typeof s=="number"?s:Math.max(0,e.byteLength-o);return new t(e,o,l)}let a=Uint8Array.from(e);return new t(a.buffer,a.byteOffset,a.byteLength)}static wrap(e){return e instanceof t?e:new t(e.buffer,e.byteOffset,e.byteLength)}static alloc(e,r,n){let i=new t(e);if(r!==void 0&&e>0)if(typeof r=="number")i.fill(r&255);else{let s=typeof r=="string"?J(r,n):r;if(s.length>0)for(let a=0;a<e;a+=1)i[a]=s[a%s.length]}return i}static allocUnsafe(e){return new t(e)}static concat(e,r){let n=typeof r=="number"?r:e.reduce((a,o)=>a+o.byteLength,0),i=new t(n),s=0;for(let a of e){if(s>=n)break;let o=Math.min(a.byteLength,n-s);i.set(a.subarray(0,o),s),s+=o}return i}static isBuffer(e){return e instanceof t||e instanceof Uint8Array}static byteLength(e,r="utf8"){return typeof e=="string"?J(e,r).byteLength:e.byteLength}static compare(e,r){let n=Math.min(e.length,r.length);for(let i=0;i<n;i+=1)if(e[i]!==r[i])return e[i]<r[i]?-1:1;return e.length===r.length?0:e.length<r.length?-1:1}toString(e="utf8",r=0,n=this.length){let i=Math.max(0,Math.min(this.length,r)),s=Math.max(i,Math.min(this.length,n)),a=new Uint8Array(this.buffer,this.byteOffset+i,s-i);return Vt(a,e)}subarray(e=0,r=this.length){let n=super.subarray(e,r);return new t(n.buffer,n.byteOffset,n.byteLength)}slice(e=0,r=this.length){let n=super.subarray(e,r),i=new t(n.byteLength);return i.set(n),i}indexOf(e,r=0,n="utf8"){if(typeof e=="number")return super.indexOf(e&255,r);let i=typeof e=="string"?J(e,n):e,s=r<0?Math.max(0,this.length+r):r;if(i.length===0)return Math.min(s,this.length);if(i.length>this.length-s)return-1;let a=this.length-i.length;e:for(;s<=a;s+=1){for(let o=0;o<i.length;o+=1)if(this[s+o]!==i[o])continue e;return s}return-1}includes(e,r=0,n="utf8"){return this.indexOf(e,r,n)!==-1}equals(e){if(this.byteLength!==e.byteLength)return!1;for(let r=0;r<this.byteLength;r+=1)if(this[r]!==e[r])return!1;return!0}compare(e,r=0,n=e.length,i=0,s=this.length){return t.compare(this.subarray(i,s),e.subarray(r,n))}copy(e,r=0,n=0,i=this.length){let s=this.subarray(n,i),a=Math.max(0,Math.min(s.length,e.length-r));return a>0&&e.set(s.subarray(0,a),r),a}write(e,r,n,i){let s=0,a=this.length,o="utf8";typeof r=="string"?o=r:typeof r=="number"&&(s=r,a=this.length-s,typeof n=="string"?o=n:typeof n=="number"&&(a=Math.min(a,n),i&&(o=i)));let l=J(e,o),u=Math.max(0,Math.min(l.length,a));return u>0&&this.set(l.subarray(0,u),s),u}view(){return new DataView(this.buffer,this.byteOffset,this.byteLength)}readUInt8(e=0){return this.view().getUint8(e)}readInt8(e=0){return this.view().getInt8(e)}readUInt16LE(e=0){return this.view().getUint16(e,!0)}readUInt16BE(e=0){return this.view().getUint16(e,!1)}readInt16LE(e=0){return this.view().getInt16(e,!0)}readInt16BE(e=0){return this.view().getInt16(e,!1)}readUInt32LE(e=0){return this.view().getUint32(e,!0)}readUInt32BE(e=0){return this.view().getUint32(e,!1)}readInt32LE(e=0){return this.view().getInt32(e,!0)}readInt32BE(e=0){return this.view().getInt32(e,!1)}readBigUInt64LE(e=0){return this.view().getBigUint64(e,!0)}readBigUInt64BE(e=0){return this.view().getBigUint64(e,!1)}readFloatLE(e=0){return this.view().getFloat32(e,!0)}readFloatBE(e=0){return this.view().getFloat32(e,!1)}readDoubleLE(e=0){return this.view().getFloat64(e,!0)}readDoubleBE(e=0){return this.view().getFloat64(e,!1)}writeUInt8(e,r=0){return this.view().setUint8(r,e),r+1}writeInt8(e,r=0){return this.view().setInt8(r,e),r+1}writeUInt16LE(e,r=0){return this.view().setUint16(r,e,!0),r+2}writeUInt16BE(e,r=0){return this.view().setUint16(r,e,!1),r+2}writeInt16LE(e,r=0){return this.view().setInt16(r,e,!0),r+2}writeInt16BE(e,r=0){return this.view().setInt16(r,e,!1),r+2}writeUInt32LE(e,r=0){return this.view().setUint32(r,e,!0),r+4}writeUInt32BE(e,r=0){return this.view().setUint32(r,e,!1),r+4}writeInt32LE(e,r=0){return this.view().setInt32(r,e,!0),r+4}writeInt32BE(e,r=0){return this.view().setInt32(r,e,!1),r+4}writeBigUInt64LE(e,r=0){return this.view().setBigUint64(r,e,!0),r+8}writeBigUInt64BE(e,r=0){return this.view().setBigUint64(r,e,!1),r+8}toJSON(){return{type:"Buffer",data:Array.from(this)}}};var ge="163cn.tv",rt=new Set(["music.163.com","y.music.163.com"]),nt=5;async function it(t,e=fetch,r){let i=t.trim().replace(/https\\:\/\//gi,"https://").match(/https?:\/\/[^\s<>"，。]+/i)?.[0];if(!i)throw new Error("\u8BF7\u7C98\u8D34\u5B8C\u6574\u7684\u7F51\u6613\u4E91\u5206\u4EAB\u94FE\u63A5");let s=new URL(i);if(s.protocol!=="https:"||s.hostname.toLowerCase()!==ge||s.username||s.password||s.port)throw new Error("\u53EA\u652F\u6301 HTTPS \u7F51\u6613\u4E91\u77ED\u94FE\u63A5\u89E3\u6790");for(let a=0;a<=nt;a++){let o=s.hostname.toLowerCase();if(rt.has(o))return F(s.href);if(o!==ge)throw new Error("\u7F51\u6613\u4E91\u77ED\u94FE\u63A5\u8DF3\u8F6C\u5230\u4E86\u4E0D\u53D7\u652F\u6301\u7684\u57DF\u540D");r?.throwIfAborted();let l=r?AbortSignal.any([r,AbortSignal.timeout(1e4)]):AbortSignal.timeout(1e4),u;try{u=await e(s.href,{method:"HEAD",redirect:"manual",signal:l})}catch{throw r?.aborted&&r.throwIfAborted(),new Error("NETWORK: \u7F51\u6613\u4E91\u77ED\u94FE\u63A5\u89E3\u6790\u5931\u8D25\uFF0C\u8BF7\u68C0\u67E5\u7F51\u7EDC\u6216\u6539\u7528\u6B4C\u5355\u6587\u4EF6\u5BFC\u5165")}let d=u.headers.get("location");if(![301,302,303,307,308].includes(u.status)||!d)throw new Error("NETWORK: \u7F51\u6613\u4E91\u77ED\u94FE\u63A5\u672A\u8FD4\u56DE\u6B4C\u5355\u8DF3\u8F6C\u5730\u5740\uFF0C\u8BF7\u6539\u7528\u5B8C\u6574\u5206\u4EAB\u94FE\u63A5\u6216\u6B4C\u5355\u6587\u4EF6\u5BFC\u5165");if(a===nt)throw new Error("\u7F51\u6613\u4E91\u77ED\u94FE\u63A5\u8DF3\u8F6C\u6B21\u6570\u8FC7\u591A");if(s=new URL(d,s),s.protocol!=="https:"||s.username||s.password||s.port||s.hostname.toLowerCase()!==ge&&!rt.has(s.hostname.toLowerCase()))throw new Error("\u7F51\u6613\u4E91\u77ED\u94FE\u63A5\u8DF3\u8F6C\u5230\u4E86\u4E0D\u53D7\u652F\u6301\u7684\u57DF\u540D")}throw new Error("\u7F51\u6613\u4E91\u77ED\u94FE\u63A5\u8DF3\u8F6C\u6B21\u6570\u8FC7\u591A")}async function st(t,e=fetch,r){let n=F(t.link),i=t.offset,s=t.credentials??{};if(!Number.isSafeInteger(i)||i<0||i>=2e4)throw new Error("\u65E0\u6548\u7684\u6B4C\u5355\u5206\u9875\u4F4D\u7F6E");for(let l of[s.accessToken,s.developerToken,s.userToken])if(l&&(l.length>16384||/[\r\n]/.test(l)))throw new Error("\u65E0\u6548\u7684\u8BA4\u8BC1\u4EE4\u724C");let a=s.country?.trim()||(n.platform==="apple"?new URL(n.url).pathname.split("/")[1]:"US")||"US";if(!/^[a-zA-Z]{2}$/.test(a))throw new Error("\u5730\u533A\u4EE3\u7801\u987B\u4E3A\u4E24\u4E2A\u5B57\u6BCD\uFF0C\u4F8B\u5982 CN \u6216 US");async function o(l,u={}){let d=await e(l,{headers:u,redirect:"error",signal:r?AbortSignal.any([r,AbortSignal.timeout(3e4)]):AbortSignal.timeout(3e4)});if(d.status===401||d.status===403)throw new Error("LOGIN: \u5E73\u53F0\u9700\u8981\u6709\u6548\u767B\u5F55\u3001\u6B4C\u5355\u8BBF\u95EE\u6743\u9650\u6216\u5730\u533A\u6388\u6743\uFF1B\u4E5F\u53EF\u4EE5\u9009\u62E9\u6587\u4EF6\u5BFC\u5165");if(d.status===429)throw new Error("RATE_LIMIT: \u5E73\u53F0\u8BF7\u6C42\u9650\u6D41\uFF0C\u8BF7\u7A0D\u540E\u91CD\u8BD5");if(!d.ok)throw new Error(`NETWORK: \u5E73\u53F0\u8BFB\u53D6\u5931\u8D25\uFF08HTTP ${d.status}\uFF09\uFF0C\u8BF7\u91CD\u8BD5\u6216\u4F7F\u7528\u6587\u4EF6\u5BFC\u5165`);let m=await d.text();if(Z.byteLength(m)>8*1024*1024)throw new Error("\u5E73\u53F0\u5355\u9875\u54CD\u5E94\u8D85\u8FC7 8 MiB");return JSON.parse(m)}if(n.platform==="qq"){let l={comm:{ct:24,cv:0},req_0:{module:"music.srfDissInfo.DissInfoServer",method:"CgiGetDiss",param:{disstid:Number(n.id),onlysong:0,song_begin:i,song_num:100}}},u=await o(`https://u.y.qq.com/cgi-bin/musicu.fcg?format=json&data=${encodeURIComponent(JSON.stringify(l))}`,{Referer:"https://y.qq.com/"}),d=u.req_0?.data,m=d?.songlist,c=d?.total_song_num??d?.songnum;if(u.code||u.req_0?.code||!Array.isArray(m)||!Number.isSafeInteger(c))throw new Error("LOGIN: QQ \u97F3\u4E50\u672A\u5F00\u653E\u6B64\u6B4C\u5355\u7684\u5B8C\u6574\u516C\u5F00\u8BFB\u53D6\uFF0C\u8BF7\u901A\u8FC7\u5DF2\u767B\u5F55\u7684\u5B8C\u6574\u8BFB\u53D6\u63D2\u4EF6\u6216\u6587\u4EF6\u5BFC\u5165");return{name:d.dirinfo?.title,songs:m.map(g=>{let f=g.songInfo??g;return{title:f.title??f.name??f.songname,artist:(f.singer??[]).map(b=>b.name).join(" / "),album:f.album?.title??f.albumname,duration:f.interval,platform:"qq",platformId:String(f.mid??f.songmid??f.id??f.songid),unavailableReason:!f.title&&!f.name&&!f.songname?"\u539F\u5E73\u53F0\u7F3A\u5C11\u6B4C\u66F2\u4FE1\u606F":void 0}}),total:c,nextOffset:i+m.length,hasMore:i+m.length<c}}if(n.platform==="kugou"){if(n.id.toLowerCase().startsWith("gcid_"))throw new Error("LOGIN: \u6B64\u9177\u72D7 GCID \u6B4C\u5355\u9700\u8981\u9177\u72D7\u97F3\u6E90\u63D0\u4F9B\u5B8C\u6574\u6B4C\u5355\u8BFB\u53D6\uFF1B\u8BF7\u542F\u7528\u652F\u6301\u6B4C\u5355\u5BFC\u5165\u7684\u9177\u72D7\u97F3\u6E90\uFF0C\u6216\u4F7F\u7528 KGL / M3U8 \u6587\u4EF6\u5BFC\u5165");if(i%100)throw new Error("\u65E0\u6548\u7684\u9177\u72D7\u5206\u9875\u4F4D\u7F6E");let l=await o(`https://mobilecdn.kugou.com/api/v3/special/song?specialid=${encodeURIComponent(n.id)}&page=${i/100+1}&pagesize=100&plat=0`),u=l.data?.info,d=l.data?.total;if(l.status!==1||!Array.isArray(u)||!Number.isSafeInteger(d))throw new Error("LOGIN: \u9177\u72D7\u6B4C\u5355\u8BFB\u53D6\u53D7\u9650\uFF0C\u8BF7\u4F7F\u7528\u5DF2\u767B\u5F55\u7684\u5B8C\u6574\u8BFB\u53D6\u63D2\u4EF6\u6216 KGL / M3U8 \u6587\u4EF6\u5BFC\u5165");return{songs:u.map(m=>{let c=String(m.filename??"").split(" - ");return{title:m.songname??(c.length===2?c[1]:m.filename),artist:m.singername??(c.length===2?c[0]:void 0),album:m.album_name,duration:m.duration??(m.timelength?m.timelength/1e3:void 0),platform:"kugou",platformId:m.hash,unavailableReason:m.hash?void 0:"\u539F\u5E73\u53F0\u7F3A\u5C11\u6B4C\u66F2\u6807\u8BC6"}}),total:d,nextOffset:i+u.length,hasMore:i+u.length<d}}if(n.platform==="kuwo"){if(i%100)throw new Error("\u65E0\u6548\u7684\u9177\u6211\u5206\u9875\u4F4D\u7F6E");let l=await o(`https://www.kuwo.cn/api/www/playlist/playListInfo?pid=${encodeURIComponent(n.id)}&pn=${i/100+1}&rn=100&httpsStatus=1`,{Referer:"https://www.kuwo.cn/"}),u=l.data?.musicList,d=Number(l.data?.total);if(l.code!==200||!Array.isArray(u)||!Number.isSafeInteger(d))throw new Error("LOGIN: \u9177\u6211\u8981\u6C42\u7F51\u9875\u9A8C\u8BC1\u6216\u6388\u6743\uFF0C\u65E0\u6CD5\u5B8C\u6574\u76F4\u8BFB\uFF1B\u8BF7\u4F7F\u7528 M3U8 / CSV \u6587\u4EF6\u5BFC\u5165");return{name:l.data.name,songs:u.map(m=>({title:m.name,artist:m.artist,album:m.album,duration:m.duration,platform:"kuwo",platformId:String(m.rid),unavailableReason:m.name?void 0:"\u539F\u5E73\u53F0\u7F3A\u5C11\u6B4C\u66F2\u4FE1\u606F"})),total:d,nextOffset:i+u.length,hasMore:i+u.length<d}}if(n.platform==="bili"){if(i%20)throw new Error("\u65E0\u6548\u7684\u6536\u85CF\u5939\u5206\u9875\u4F4D\u7F6E");let l=await o(`https://api.bilibili.com/x/v3/fav/resource/list?media_id=${encodeURIComponent(n.id)}&pn=${i/20+1}&ps=20&platform=web`,{Referer:"https://www.bilibili.com/"}),u=l.data,d=u?.medias??(u?.info?.media_count===0?[]:void 0),m=u?.info?.media_count;if(l.code!==0||!Array.isArray(d)||!Number.isSafeInteger(m))throw new Error("LOGIN: \u6536\u85CF\u5939\u4E3A\u79C1\u4EBA\u3001\u5931\u6548\u6216\u9700\u8981\u767B\u5F55\uFF1B\u8BF7\u4F7F\u7528\u5DF2\u767B\u5F55\u7684\u5B8C\u6574\u8BFB\u53D6\u63D2\u4EF6\u6216\u6587\u4EF6\u5BFC\u5165");return{name:u.info.title,songs:d.map(c=>({title:c.title,artist:c.upper?.name,duration:c.duration,platform:"bili",platformId:c.bvid||String(c.id),unavailableReason:c.title==="\u5DF2\u5931\u6548\u89C6\u9891"?"\u539F\u6536\u85CF\u89C6\u9891\u5DF2\u5931\u6548":void 0})),total:m,nextOffset:i+d.length,hasMore:u.has_more===!0}}if(n.platform==="ytm"){if(!s.accessToken)throw new Error("LOGIN: YouTube Music \u6B4C\u5355\u9700\u8981\u5B8C\u6574\u8BFB\u53D6\u63D2\u4EF6\u6216 YouTube Data API OAuth \u4EE4\u724C\uFF0C\u4E5F\u53EF\u4F7F\u7528 CSV / TXT \u5BFC\u5165");let l=t.cursor?`&pageToken=${encodeURIComponent(t.cursor)}`:"",u={Authorization:`Bearer ${s.accessToken}`},d=await o(`https://www.googleapis.com/youtube/v3/playlistItems?part=snippet,contentDetails&maxResults=50&playlistId=${encodeURIComponent(n.id)}${l}`,u);if(!Array.isArray(d.items)||!Number.isSafeInteger(d.pageInfo?.totalResults))throw new Error("YouTube \u8FD4\u56DE\u4E86\u4E0D\u5B8C\u6574\u7684\u6B4C\u5355\u5206\u9875");let m=d.items.map(f=>f.contentDetails?.videoId).filter(Boolean),c=m.length?await o(`https://www.googleapis.com/youtube/v3/videos?part=snippet,contentDetails&id=${m.map(encodeURIComponent).join(",")}`,u):{items:[]},g=new Map((c.items??[]).map(f=>[f.id,f]));return{songs:d.items.map(f=>{let b=f.contentDetails?.videoId,p=g.get(b),h=p?.contentDetails?.duration?.match(/^PT(?:(\d+)H)?(?:(\d+)M)?(?:(\d+)S)?$/);return{title:p?.snippet?.title||f.snippet?.title,artist:p?.snippet?.channelTitle,duration:h?Number(h[1]||0)*3600+Number(h[2]||0)*60+Number(h[3]||0):void 0,platform:"ytm",platformId:b,unavailableReason:p?void 0:"\u539F\u5E73\u53F0\u89C6\u9891\u5DF2\u5220\u9664\u3001\u79C1\u4EBA\u6216\u5730\u533A\u53D7\u9650"}}),total:d.pageInfo.totalResults,nextOffset:i+d.items.length,hasMore:!!d.nextPageToken,nextCursor:d.nextPageToken}}if(n.platform==="spotify"){if(!s.accessToken)throw new Error("LOGIN: Spotify \u9700\u8981 OAuth \u8BBF\u95EE\u4EE4\u724C\uFF0C\u53EA\u80FD\u8BFB\u53D6\u672C\u4EBA\u6216\u53C2\u4E0E\u534F\u4F5C\u7684\u6B4C\u5355\uFF1B\u53D7\u5F00\u53D1\u6A21\u5F0F\u914D\u989D\u9650\u5236\uFF0C\u4E5F\u53EF\u5BFC\u5165 CSV");let l=await o(`https://api.spotify.com/v1/playlists/${encodeURIComponent(n.id)}/items?limit=100&offset=${i}`,{Authorization:`Bearer ${s.accessToken}`}),u=l.items;if(!Array.isArray(u)||!Number.isSafeInteger(l.total))throw new Error("Spotify \u8FD4\u56DE\u4E86\u4E0D\u5B8C\u6574\u7684\u6B4C\u5355\u5206\u9875");return{songs:u.map(d=>{let m=d.item??d.track;return m?{title:m.name,artist:m.artists?.map(c=>c.name).join(" / "),album:m.album?.name,duration:m.duration_ms/1e3,isrc:m.external_ids?.isrc,platform:"spotify",platformId:m.id,unavailableReason:m.is_playable===!1?"\u539F\u5E73\u53F0\u4E0D\u53EF\u64AD\u653E":void 0}:{platform:"spotify",unavailableReason:"\u539F\u5E73\u53F0\u5DF2\u5220\u9664\u6216\u65E0\u6743\u8BBF\u95EE\u7684\u6B4C\u66F2"}}),total:l.total,nextOffset:i+u.length,hasMore:!!l.next}}if(n.platform==="apple"){if(!s.developerToken)throw new Error("LOGIN: Apple Music \u9700\u8981\u5F00\u53D1\u8005\u4EE4\u724C\uFF1B\u79C1\u4EBA\u8D44\u6599\u5E93\u53E6\u9700 Music User Token\uFF0C\u4E5F\u53EF\u5BFC\u5165 XML / \u6587\u672C");let l=n.id.startsWith("p."),u={Authorization:`Bearer ${s.developerToken}`};if(s.userToken&&(u["Music-User-Token"]=s.userToken),l&&!s.userToken)throw new Error("LOGIN: \u79C1\u4EBA Apple Music \u6B4C\u5355\u9700\u8981 Music User Token");let d=l?"me/library":`catalog/${a.toLowerCase()}`,m=await o(`https://api.music.apple.com/v1/${d}/playlists/${encodeURIComponent(n.id)}/tracks?limit=100&offset=${i}`,u);if(!Array.isArray(m.data))throw new Error("Apple Music \u8FD4\u56DE\u4E86\u4E0D\u5B8C\u6574\u7684\u6B4C\u5355\u5206\u9875");let c=m.data.map(b=>({title:b.attributes?.name,artist:b.attributes?.artistName,album:b.attributes?.albumName,duration:b.attributes?.durationInMillis/1e3,isrc:b.attributes?.isrc,platform:"apple",platformId:b.id,unavailableReason:b.attributes?void 0:"\u539F\u5E73\u53F0\u7F3A\u5C11\u6B4C\u66F2\u4FE1\u606F"})),g=!!m.next,f=m.meta?.total??(g?i+c.length+1:i+c.length);return{songs:c,total:f,nextOffset:i+c.length,hasMore:g}}if(n.platform==="deezer"){let l=await o(`https://api.deezer.com/playlist/${encodeURIComponent(n.id)}/tracks?limit=100&index=${i}`);if(l.error)throw new Error(`LOGIN: Deezer \u65E0\u6CD5\u8BFB\u53D6\u6B64\u6B4C\u5355\uFF08${String(l.error.code??"\u53D7\u9650")}\uFF09\uFF0C\u8BF7\u4F7F\u7528\u6587\u4EF6\u5BFC\u5165`);if(!Array.isArray(l.data)||!Number.isSafeInteger(l.total))throw new Error("Deezer \u8FD4\u56DE\u4E86\u4E0D\u5B8C\u6574\u7684\u6B4C\u5355\u5206\u9875");return{songs:l.data.map(u=>({title:u.title,artist:u.artist?.name,album:u.album?.title,duration:u.duration,isrc:u.isrc,platform:"deezer",platformId:String(u.id),unavailableReason:u.readable===!1?"\u539F\u5E73\u53F0\u4E0D\u53EF\u64AD\u653E":void 0})),total:l.total,nextOffset:i+l.data.length,hasMore:!!l.next}}if(n.platform==="tidal"){if(!s.accessToken)throw new Error("LOGIN: TIDAL \u9700\u8981\u5177\u6709\u6B4C\u5355\u8BFB\u53D6\u6743\u9650\u7684 OAuth \u4EE4\u724C\uFF0C\u4E5F\u53EF\u4F7F\u7528 CSV / TXT \u6587\u4EF6\u5BFC\u5165");let l=`https://openapi.tidal.com/v2/playlists/${encodeURIComponent(n.id)}/relationships/items`,u=t.cursor?new URL(t.cursor,l):new URL(`${l}?countryCode=${a.toUpperCase()}&include=items&page%5Bsize%5D=100`);if(u.origin!=="https://openapi.tidal.com"||u.pathname!==new URL(l).pathname)throw new Error("TIDAL \u8FD4\u56DE\u4E86\u65E0\u6548\u7684\u5206\u9875\u5730\u5740");let d=await o(u.href,{Authorization:`Bearer ${s.accessToken}`});if(!Array.isArray(d.data))throw new Error("TIDAL \u8FD4\u56DE\u4E86\u4E0D\u5B8C\u6574\u7684\u6B4C\u5355\u5206\u9875");let m=new Map((d.included??[]).map(f=>[`${f.type}:${f.id}`,f])),c=d.data.map(f=>{let b=m.get(`${f.type}:${f.id}`)??f,p=b.attributes??{},h=(b.relationships?.artists?.data??[]).map(y=>m.get(`${y.type}:${y.id}`)?.attributes?.name).filter(Boolean);return{platform:"tidal",platformId:f.id,title:p.title,artist:h.join(" / ")||p.artistName,album:p.albumTitle,isrc:p.isrc,duration:typeof p.duration=="number"?p.duration:void 0,unavailableReason:p.title?void 0:"\u539F\u5E73\u53F0\u672A\u63D0\u4F9B\u6B4C\u66F2\u5143\u6570\u636E\uFF0C\u8BF7\u5BFC\u51FA CSV \u8865\u5145"}}),g=typeof d.links?.next=="string"?d.links.next:d.links?.next?.href;return{songs:c,total:d.meta?.total??i+c.length+(g?1:0),nextOffset:i+c.length,hasMore:!!g,nextCursor:g}}throw new Error("LOGIN: \u6C7D\u6C34\u5206\u4EAB\u6B4C\u5355\u9700\u8981\u5DF2\u767B\u5F55\u97F3\u6E90\u63D0\u4F9B\u201C\u5B8C\u6574\u6B4C\u5355\u8BFB\u53D6\u201D\u80FD\u529B\uFF1B\u8BF7\u5B89\u88C5 / \u66F4\u65B0\u5BF9\u5E94\u63D2\u4EF6\uFF0C\u6216\u9009\u62E9 CSV / TXT / M3U8 \u6587\u4EF6\u5BFC\u5165")}function at(t,e){if(e.length>2e4)throw new Error("\u6B4C\u5355\u8D85\u8FC7 20,000 \u6761\u4E0A\u9650");return{...t,entries:e.map((r,n)=>({...r,position:n})),refreshGeneration:oe(t),generation:crypto.randomUUID(),membershipRevision:t.membershipRevision+1,locallyEdited:!0}}function ot(t){let{runtime:e}=t,r=e.newId;function n(p,h){let y=t.playlists.value.find(I=>I.id===p);if(!y?.imported)return!1;let w=t.clonePlaylistSnapshot();return h(y)?(y.transient?e.notify():t.queuePlaylistPersistence(w),!0):!1}function i(p){let h=p.trim().slice(0,70)||"\u5BFC\u5165\u7684\u6B4C\u5355",y=h,w=2;for(;t.playlists.value.some(I=>!I.kind&&I.name===y);)y=`${h} (${w++})`;return y}function s(p,h=!1){if(p.songs.length>2e4)throw new Error("\u6B4C\u5355\u8D85\u8FC7 20,000 \u6761\u4E0A\u9650");let y=t.clonePlaylistSnapshot(),w=`pl_${r()}`,I=new Date(e.now()).toISOString();return t.playlists.value=[...t.playlists.value,{id:w,name:i(p.name),trackIds:[],createdAt:I,...h?{transient:!0}:{},imported:{version:1,source:p.source,entries:_([],p.songs,r),complete:p.complete,expectedTotal:p.total,importedAt:I,generation:r(),membershipRevision:0}}],h?e.notify():t.queuePlaylistPersistence(y),w}function a(p){if(!p.imported?.complete)throw new Error("\u6B4C\u5355\u5C1A\u672A\u5B8C\u6574\u8BFB\u53D6\uFF0C\u5B8C\u6210\u540E\u624D\u80FD\u4FDD\u5B58");if(t.playlists.value.some(w=>w.id===p.id))throw new Error("\u6B4C\u5355\u5DF2\u7ECF\u4FDD\u5B58");let h=t.clonePlaylistSnapshot(),y=structuredClone(p);return delete y.transient,y.name=i(y.name),t.playlists.value=[...t.playlists.value,y],t.queuePlaylistPersistence(h),y.id}function o(p){let h=t.playlists.value.find(w=>w.id===p&&w.imported);if(!h)throw new Error("\u6B4C\u5355\u5DF2\u88AB\u5220\u9664");if(!h.transient)return p;if(!h.imported.complete)throw new Error("\u6B4C\u5355\u5C1A\u672A\u5B8C\u6574\u8BFB\u53D6\uFF0C\u5B8C\u6210\u540E\u624D\u80FD\u4FDD\u5B58");let y=t.clonePlaylistSnapshot();return delete h.transient,t.queuePlaylistPersistence(y),p}function l(p){let h=t.playlists.value.find(y=>y.id===p&&y.transient);return h?(t.playlists.value=t.playlists.value.filter(y=>y!==h),e.notify(),!0):!1}function u(p,h,y,w,I){return n(p,v=>{let A=v.imported;if(A.generation!==h||A.complete)return!1;if(A.entries.length+y.length>2e4)throw new Error("\u6B4C\u5355\u8D85\u8FC7 20,000 \u6761\u4E0A\u9650");let E=A.entries.length;return A.entries=[...A.entries,..._([],y,r).map(q=>({...q,position:q.position+E}))],A.membershipRevision++,A.expectedTotal=w,A.complete=I,delete A.readError,!0})}function d(p,h,y){return n(p,w=>w.imported.generation!==h?!1:(w.imported.readError=y,!0))}function m(p,h,y,w,I){return c(p,h,[{entryId:y,revision:w,resolution:I}])}function c(p,h,y){return n(p,w=>{let I=w.imported;if(I.generation!==h)return!1;let v=new Map(y.map(E=>[E.entryId,E])),A=!1;return I.entries=I.entries.map(E=>{let q=v.get(E.entryId);if(!q||E.revision!==q.revision)return E;let ae=q.resolution;return A=!0,{...E,resolution:{...ae,...ae.track?{track:R(ae.track)}:{}}}}),A})}function g(p,h,y){return n(p,w=>{let I=w.imported,v=I.entries.find(E=>E.entryId===h);if(!v)return!1;let A=y?R(y):void 0;return I.entries=I.entries.map(E=>E===v?{...E,revision:E.revision+1,manualBinding:A,resolution:{state:"pending"}}:E),!0})}function f(p,h,y=!1){let w=t.playlists.value.find(I=>I.id===p);if(!w?.imported)throw new Error("\u6B4C\u5355\u5DF2\u88AB\u5220\u9664");if(!h.complete)throw new Error("\u5C1A\u672A\u5B8C\u6574\u8BFB\u53D6\uFF0C\u4E0D\u80FD\u66F4\u65B0\u6B4C\u5355");if(h.songs.length>2e4)throw new Error("\u6B4C\u5355\u8D85\u8FC7 20,000 \u6761\u4E0A\u9650");return w.imported.locallyEdited&&!y?s(h):(n(p,I=>{let v=I.imported;return v.entries=_(v.entries,h.songs,r),v.source=h.source,v.generation=r(),v.refreshGeneration=v.generation,v.membershipRevision++,v.complete=!0,v.importedAt=new Date(e.now()).toISOString(),v.expectedTotal=h.songs.length,delete v.readError,delete v.locallyEdited,!0}),p)}function b(p,h){return n(p,y=>{let w=y.imported,I=new Set(h);return y.imported=at(w,w.entries.filter(v=>!I.has(v.entryId))),!0})}return{createExternalPlaylist:s,adoptExternalPlaylist:a,saveExternalPlaylist:o,discardExternalPlaylist:l,appendExternalPlaylistPage:u,setExternalPlaylistReadError:d,applyExternalResolution:m,applyExternalResolutions:c,bindExternalEntry:g,refreshExternalPlaylist:f,removeExternalEntries:b}}var Jt=new Set(["unknown","unknown artist","unknown album","\u672A\u77E5","\u672A\u77E5\u827A\u672F\u5BB6","\u672A\u77E5\u6B4C\u624B","\u672A\u77E5\u4E13\u8F91"]);function D(t){let e=G(t??"");return!e||Jt.has(e)}function ee(t){let e=t.title.normalize("NFKC").trim().replace(/\s+/g," ");if(!e)return[];let r=be(t.artist),n=[[e,...r].join(" "),[e,r[0]].filter(Boolean).join(" "),e],i=new Set;return n.filter(s=>{let a=G(s);return i.has(a)?!1:(i.add(a),!0)})}function we(t,e){return e.map((r,n)=>{if(ye(r)==="local")return null;let i=Kt(t,r);if(!i)return null;let s=ye(r);return{...i,providerId:s,sourceLabel:s||"unknown",fills:{cover:!Ie(t)&&(C(r.cover)||C(r.coverSource)),lyrics:!C(t.lyrics)&&C(r.lyrics),translatedLyrics:!C(t.translatedLyrics)&&C(r.translatedLyrics),metadata:D(t.artist)&&!D(r.artist)||D(t.album)&&!D(r.album)},index:n}}).filter(r=>r!==null).sort((r,n)=>n.score-r.score||r.index-n.index).map(({index:r,...n})=>n)}function Ie(t){return C(t.coverSource)?!0:typeof t.cover!="string"||!C(t.cover)?!1:!t.cover.trim().startsWith("twilight-media://")}function ve(t,e,r=Xt){if(!e)return t;let n=e.track,i=r.cover&&!Ie(t)&&(C(n.cover)||C(n.coverSource)),s=r.lyrics?t.lyrics??n.lyrics??null:t.lyrics,a=r.lyrics?t.translatedLyrics??n.translatedLyrics??null:t.translatedLyrics,o={...t,artist:r.metadata&&D(t.artist)&&!D(n.artist)?n.artist:t.artist,album:r.metadata&&D(t.album)&&!D(n.album)?n.album:t.album,genre:r.metadata?t.genre||n.genre||null:t.genre,cover:i?n.cover??n.coverSource??null:t.cover,...i&&C(n.coverSource)?{coverSource:n.coverSource}:{},lyrics:s,translatedLyrics:a,lyricsSource:lt(t.lyrics,t.lyricsSource,n.lyrics,s,r.lyrics),translatedLyricsSource:lt(t.translatedLyrics,t.translatedLyricsSource,n.translatedLyrics,a,r.lyrics),metadataMatch:{providerId:ye(n),trackId:n.id,confidence:e.confidence,score:e.score}};return delete o.streamUrl,o}var Xt={cover:!0,lyrics:!0,metadata:!0};function lt(t,e,r,n,i){return!i||t!=null&&t!==""?e:r!=null&&r!==""&&n===r?"provider":e??null}function ye(t){if(t.source&&t.source!=="local")return t.source;let e=t.id.indexOf(":");return e>0?t.id.slice(0,e):t.source??""}function Kt(t,e){let r=G(t.title),n=G(e.title);if(!r||!n)return null;let i=r===n,s=ut(r);if(!i&&(!s||s!==ut(n)))return null;let a=new Set(be(t.artist).map(G)),o=new Set(be(e.artist).map(G));if(o.size===0)return null;let l=[...a].every(g=>o.has(g)),u=[...o].every(g=>a.has(g));if(!l&&!u)return null;let d=l&&u,m=Yt(t,e);if(m!=null&&m>20||!d&&(m==null||m>8))return null;let c=70;return i||(c-=4),d||(c-=12),m==null?c+=5:m<=8?c+=20:c+=8,C(e.cover)&&(c+=3),C(e.lyrics)&&(c+=2),C(e.translatedLyrics)&&(c+=1),{track:e,confidence:d&&c>=90?"high":"medium",score:c}}function Yt(t,e){return!Number.isFinite(t.duration)||t.duration<=0||!Number.isFinite(e.duration)||e.duration<=0?null:Math.abs(t.duration-e.duration)}function be(t){return D(t)?[]:(t??"").normalize("NFKC").split(/[/,&、;]+|\s+(?:feat\.?|ft\.?|featuring)\s+/i).map(e=>e.trim().replace(/\s+/g," ")).filter(e=>!D(e))}function ut(t){return t.replace(/\p{P}/gu,"").replace(/\s+/g," ").trim()}function C(t){return typeof t=="string"&&t.trim().length>0}function G(t){return(t??"").normalize("NFKC").trim().toLowerCase().replace(/\s+/g," ")}var ct=["artist","album","genre","cover","coverSource","lyrics","translatedLyrics","lyricsSource","translatedLyricsSource","metadataMatch"];var Wn=5*6e4;function dt(t){let e=t instanceof Error?t.message:typeof t=="string"?t:String(t??"");return/\b(?:405|429)\b|操作频繁|请求频繁|高频|风控|限流|rate.?limit|too many requests|NCM_METADATA_RATE_LIMITED/i.test(e)}function mt(t,e){if(t==="track-rate-limited")return dt(e);if(t==="track-metadata-queries")return ee(e);let r=we(e.source,e.candidates)[0];if(!r)return null;if(t==="track-best-match")return r.track;let n=ve(e.source,r,e.policy);return{title:r.track.title,patch:Object.fromEntries(ct.flatMap(i=>n[i]===void 0?[]:[[i,n[i]]]))}}var te=new Map,Wt=0,V=[],re=null,S,P,gt=null,M=new Map,ft=Promise.resolve();function Ee(t){let e=ft.then(t,t);return ft=e.catch(()=>{}),e}var se=()=>globalThis.__importNewId();globalThis.crypto.randomUUID=se;async function T(t,e={},r){r?.throwIfAborted();let n=++Wt,i=globalThis.__importCall(n,t,JSON.stringify(e)),s=()=>globalThis.__importAbort(n);r?.addEventListener("abort",s,{once:!0});try{let a=JSON.parse(await i);if(r?.throwIfAborted(),a.error)throw Error(a.error);return a.result}finally{r?.removeEventListener("abort",s)}}function xe(t){return{id:t.id,pluginId:t.pluginId,isEnabled:async()=>V.some(e=>e.id===t.id&&e.pluginId===t.pluginId),getPlaybackUrl:t.methods.includes("getPlaybackUrl")||void 0,searchSongs:t.methods.includes("searchSongs")?async(e,r,n,{signal:i})=>T("provider",{provider:t.id,plugin:t.pluginId,method:"searchSongs",args:[e,r,n]},i):void 0,readPlaylistImportPage:t.methods.includes("readPlaylistImportPage")?async(e,r,n,{signal:i})=>T("provider",{provider:t.id,plugin:t.pluginId,method:"readPlaylistImportPage",args:[e,r,n]},i):void 0}}var ne=async()=>{V=await T("sources")};async function pt(t,e){let r=await T("http",{url:String(t),method:e.method||"GET",headers:e.headers||{},redirect:e.redirect},e.signal);return{ok:r.status>=200&&r.status<300,status:r.status,headers:{get:n=>n.toLowerCase()==="location"?r.location:null},text:async()=>r.body}}var Ht=He({providers:async()=>(await ne(),V.map(xe)),resolveShortLink:(t,e)=>it(t,pt,e),readPage:(t,e)=>st(t,pt,e)}),yt=t=>ot({runtime:{now:Date.now,newId:se,notify:()=>{}},playlists:t,clonePlaylistSnapshot:()=>[],queuePlaylistPersistence:()=>{}}),Zt=t=>P.read(t)??M.get(t)?.imported,Pe=async t=>{let e=await T("document",{id:t});if(!e)throw Error("\u5916\u90E8\u6B4C\u5355\u5DF2\u88AB\u5220\u9664");return M.set(t,e),e};async function er(t,e,r){let n=await T("context",{id:e.target?.id},r);if(e.playlistsRevision!==n.revision)throw Error("\u6B4C\u5355\u5E93\u5DF2\u66F4\u65B0\uFF0C\u8BF7\u91CD\u65B0\u786E\u8BA4");let i={value:n.descriptors.map(u=>n.target?.id===u.id?n.target:u)},s=yt(i),a;if(e.target){let u=n.target;if(u?.imported?.generation!==e.target.generation)throw Error("\u6B4C\u5355\u5728\u9884\u89C8\u671F\u95F4\u88AB\u4FEE\u6539\uFF0C\u8BF7\u91CD\u65B0\u8BFB\u53D6\u540E\u66F4\u65B0");let d=t.imported;a=s.refreshExternalPlaylist(u.id,{name:t.name,source:d.source,songs:d.entries.map(f=>f.original),warnings:[],complete:d.complete,total:d.expectedTotal},e.target.overwrite);let m=i.value.find(f=>f.id===a).imported,c=new Map;for(let f of d.entries){let b=$(f.original),p=c.get(b);p||c.set(b,p={items:[],i:0}),p.items.push(f)}let g=[];for(let f of m.entries){let b=c.get($(f.original)),p=b?.items[b.i++];p?.manualBinding&&s.bindExternalEntry(a,f.entryId,p.manualBinding),p&&(p.manualBinding||f.resolution.state==="pending")&&g.push({entryId:f.entryId,revision:f.revision+(p.manualBinding?1:0),resolution:p.resolution})}g.length&&s.applyExternalResolutions(a,m.generation,g)}else a=s.adoptExternalPlaylist(t);let o=i.value.find(u=>u.id===a),l=await T("commit",{doc:o,expected:n.revision,target:e.target?.id===a?e.target.id:null},r);return M.set(a,o),l}P=new W({now:Date.now,newId:se,reader:Ht,chooseFile:async()=>re,readFile:(t,e)=>T("file",{key:t},e),save:er,changed:()=>{},reconcile:()=>S.reconcile()});var tr={list:()=>V.map(xe),get:t=>V.map(xe).find(e=>e.id===t)},rr=(t,e)=>new Promise((r,n)=>{e?.throwIfAborted();let i=()=>{clearTimeout(s),n(Error("\u5DF2\u53D6\u6D88"))},s=setTimeout(()=>{e?.removeEventListener("abort",i),r()},t);e?.addEventListener("abort",i,{once:!0})});S=new H({read:Zt,ids:()=>[...new Set([...P.ids(),...M.keys()])],providers:tr,delay:rr,now:Date.now,changed:()=>{Promise.resolve().then(Me).catch(()=>{})},failed:()=>{},authorizeLocal:t=>T("authorize",{id:t.id,path:t.filePath}),localCandidates:async(t,e)=>{let r=await T("paths",{paths:(t.locations??[]).filter(s=>!/^https?:/i.test(s)).slice(0,200)},e);if(r.track)return{exactPath:r.track,candidates:[]};let n=0,i=[];if(t.title)for(;;){let s=await T("local",{query:t.title,revision:r.revision,offset:n,limit:200},e);for(let a of s.items)if(fe(t,a)&&await T("authorize",{id:a.id,path:a.filePath},e)&&(i.push(a),i.length>1))return{candidates:i,ambiguous:!0};if(n+=s.items.length,n>=s.total)break;if(!s.items.length)throw Error("\u672C\u5730\u66F2\u5E93\u5339\u914D\u5206\u9875\u4E2D\u65AD")}return{candidates:i}},apply:async(t,e,r)=>P.has(t)?P.apply(t,e,r):Ee(async()=>{let n=M.get(t);if(!n||n.imported.generation!==e)return;if(r=r.map(a=>a.resolution.track?{...a,resolution:{...a.resolution,track:R(a.resolution.track)}}:a),!await T("apply",{id:t,generation:e,updates:r})){M.delete(t);return}let s=new Map(r.map(a=>[a.entryId,a]));for(let a of n.imported.entries){let o=s.get(a.entryId);o?.revision===a.revision&&(a.resolution={...o.resolution,...o.resolution.track?{track:R(o.resolution.track)}:{}})}})});var Q=null,ie=0;function Te(t,e){return e!==ie||(Q=t?{id:t,lease:se()}:null),K(t)}function Ae(t){if(t.editLease!==void 0&&(!Q||Q.id!==t.id||Q.lease!==t.editLease))throw Error("\u6682\u5B58\u6B4C\u5355\u5DF2\u66FF\u6362\uFF0C\u8BF7\u91CD\u65B0\u6253\u5F00\u5F53\u524D\u9884\u89C8")}function ke(t){return Ae(t),t.editLease===void 0?t:P.withFileMatchingProgress(t)}var K=t=>{if(!t||!P.has(t))return null;let e=P.status(t);return{preview:e,configuration:P.configuration(t),editLease:Q?.id===t?Q.lease:null,rows:P.page(t,e.revision,0,8).items,columns:P.choices(t,e.revision,"columns",0,200).items,lists:P.choices(t,e.revision,"playlists",0,200).items}},Y=[],Se=!1,bt=!1,Ce=!1;async function Me(){if(!(Se||bt)){Se=!0;try{for(let[t]of M)t!==gt&&!S.status(t)?.running&&!M.get(t)?.imported.entries.some(e=>e.resolution.state==="pending")&&M.delete(t);for(;![...M.keys()].some(t=>S.status(t)?.running)&&Y.length;){let t=Y.shift(),e=await T("document",{id:t});e&&(M.set(t,e),Ce?S.start(t,!0):S.reconcile())}}finally{Se=!1}}}function nr(t){let e=String(t||"").trim().replace(/https\\:\/\//gi,"https://").match(/https?:\/\/[^\s<>"，。]+/i);if(e){let r=new URL(e[0]);if(r.username||r.password||["access_token","developer_token","user_token","password"].some(n=>r.searchParams.has(n)))throw Error("\u8BF7\u5728\u672C\u6B21\u8BFB\u53D6\u6388\u6743\u4E2D\u8F93\u5165\u4EE4\u724C\uFF0C\u4E0D\u8981\u628A\u51ED\u636E\u653E\u8FDB\u5206\u4EAB\u94FE\u63A5")}return t}async function ir(t,e){switch(t){case"boot":return await ne(),S.activate(),Ce=!1,Y=await T("pendingIds"),await Me(),!0;case"recognize":try{return F(e.link).platform}catch{return null}case"track-snapshot":return R(e);case"track-metadata-queries":case"track-rate-limited":case"track-best-match":case"track-metadata-patch":return mt(t,e);case"manual-read":return Je(e.text,e.name);case"manual-relocate":return Ke(e.missing,e.candidates);case"manual-export-begin":return te.set(e.key,Xe(e.format)),!0;case"manual-export-rows":for(let r of e.rows)te.get(e.key).append(r);return!0;case"manual-export-end":{let r=te.get(e.key);return te.delete(e.key),e.cancel?null:r.finish()}case"enter":{let r=++ie,n=e.target?await Pe(e.target):null;return{stage:Te(e.target?null:([...P.reads.keys()][0]??P.ids().at(-1)),r),target:n?{id:n.id,name:n.name,generation:n.imported.generation,source:n.imported.source,locallyEdited:!!n.imported.locallyEdited}:null}}case"status":{
  const current=P.has(e.id)&&P.status(e.id);
  return current&&current.revision===e.since ? {unchanged:true,plugin:current.reading&&current.plugin} : K(e.id)
}case"file":if(re)throw Error("\u6B63\u5728\u8BFB\u53D6\u6587\u4EF6");re=e.key;try{let r=++ie,n=await P.file(new AbortController().signal);return n?Te(n.id,r):null}finally{re=null}case"link":{let r=nr(e.link),n=P.start(r,e.credentials,e.epoch);return Te(n.id,++ie)}case"cancel":return Ae(e),await P.cancel(e.id),K(e.id);case"discard":{let r=ke(e);return await P.discard(r.id,r.revision),null}case"configure":return K(P.configure(ke(e)).id);case"save":return Ee(async()=>{Ae(e);let r=await T("revision"),n=await P.save({...ke(e),playlistsRevision:r});return S.reconcile(),n});case"detail":return gt=e.id,await Pe(e.id),S.reconcile(),ht(e);case"rows":return e.since!=null&&await T("revision")===e.since?{unchanged:!0,progress:S.status(e.id)}:ht(e);case"bind":case"remove":return Ee(async()=>{let r=await T("context",{id:e.id}),n=r.target,i=n?.imported?.entries.find(o=>o.entryId===e.entryId);if(!i||i.revision!==e.entryRevision||n.imported.generation!==e.generation)throw Error("\u6761\u76EE\u5DF2\u53D8\u5316\uFF0C\u8BF7\u91CD\u65B0\u9009\u62E9");let s={value:[n]},a=yt(s);return t==="remove"?a.removeExternalEntries(e.id,[e.entryId]):a.bindExternalEntry(e.id,e.entryId,e.track),await T("commit",{doc:s.value[0],target:e.id,expected:r.revision}),M.set(e.id,s.value[0]),t==="bind"?S.start(e.id,!0,[e.entryId]):S.reconcile(),!0});case"match":return await ne(),M.has(e.id)||await Pe(e.id),S.start(e.id,!0,e.entries);case"pause":return await S.stop(e.id),!0;case"provider-change":await ne();for(let r of P.ids())S.start(r,!0);return Ce=!0,Y=await T("importedIds"),await Me(),!0;case"stop":return bt=!0,Y=[],await S.shutdown(),await P.shutdown(),M.clear(),!0;default:throw Error("\u4E0D\u652F\u6301\u7684\u5916\u90E8\u6B4C\u5355\u64CD\u4F5C")}}async function ht(t){let e=await T("detail",t);for(let r of e.rows){let n=r.resolution.track?.source;n&&(r.sourceName=V.find(i=>i.id===n)?.name||Le[n]||n)}return{...e,progress:S.status(t.id)}}globalThis.__importAct=async(t,e)=>{try{return JSON.stringify({result:await ir(t,JSON.parse(e))})}catch(r){return JSON.stringify({error:String(r?.message??r)})}};})();
