// Generated first-party playlist reader; build with node scripts/build-gpui-playlist-reader.cjs.
globalThis.TextDecoder=class {constructor(label='utf-8',options={}){this.label=label;this.fatal=!!options.fatal} decode(bytes){return __importDecode(bytes,this.label,this.fatal)}};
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
(()=>{var Bn=Object.create;var hr=Object.defineProperty;var On=Object.getOwnPropertyDescriptor;var Rn=Object.getOwnPropertyNames;var Mn=Object.getPrototypeOf,Pn=Object.prototype.hasOwnProperty;var me=(e,t)=>()=>(t||e((t={exports:{}}).exports,t),t.exports);var Fn=(e,t,r,n)=>{if(t&&typeof t=="object"||typeof t=="function")for(let u of Rn(t))!Pn.call(e,u)&&u!==r&&hr(e,u,{get:()=>t[u],enumerable:!(n=On(t,u))||n.enumerable});return e};var Un=(e,t,r)=>(r=e!=null?Bn(Mn(e)):{},Fn(t||!e||!e.__esModule?hr(r,"default",{value:e,enumerable:!0}):r,e));var Ne=me(U=>{"use strict";function ou(e,t,r){if(r===void 0&&(r=Array.prototype),e&&typeof r.find=="function")return r.find.call(e,t);for(var n=0;n<e.length;n++)if(ye(e,n)){var u=e[n];if(t.call(void 0,u,n,e))return u}}function Se(e,t){return t===void 0&&(t=Object),t&&typeof t.getOwnPropertyDescriptors=="function"&&(e=t.create(null,t.getOwnPropertyDescriptors(e))),t&&typeof t.freeze=="function"?t.freeze(e):e}function ye(e,t){return Object.prototype.hasOwnProperty.call(e,t)}function su(e,t){if(e===null||typeof e!="object")throw new TypeError("target is not an object");for(var r in t)ye(t,r)&&(e[r]=t[r]);return e}var Cr=Se({allowfullscreen:!0,async:!0,autofocus:!0,autoplay:!0,checked:!0,controls:!0,default:!0,defer:!0,disabled:!0,formnovalidate:!0,hidden:!0,ismap:!0,itemscope:!0,loop:!0,multiple:!0,muted:!0,nomodule:!0,novalidate:!0,open:!0,playsinline:!0,readonly:!0,required:!0,reversed:!0,selected:!0});function lu(e){return ye(Cr,e.toLowerCase())}var Tr=Se({area:!0,base:!0,br:!0,col:!0,embed:!0,hr:!0,img:!0,input:!0,link:!0,meta:!0,param:!0,source:!0,track:!0,wbr:!0});function cu(e){return ye(Tr,e.toLowerCase())}var Ze=Se({script:!1,style:!1,textarea:!0,title:!0});function fu(e){var t=e.toLowerCase();return ye(Ze,t)&&!Ze[t]}function pu(e){var t=e.toLowerCase();return ye(Ze,t)&&Ze[t]}function vr(e){return e===Je.HTML}function mu(e){return vr(e)||e===Je.XML_XHTML_APPLICATION}var Je=Se({HTML:"text/html",XML_APPLICATION:"application/xml",XML_TEXT:"text/xml",XML_XHTML_APPLICATION:"application/xhtml+xml",XML_SVG_IMAGE:"image/svg+xml"}),du=Object.keys(Je).map(function(e){return Je[e]});function hu(e){return du.indexOf(e)>-1}var Eu=Se({HTML:"http://www.w3.org/1999/xhtml",SVG:"http://www.w3.org/2000/svg",XML:"http://www.w3.org/XML/1998/namespace",XMLNS:"http://www.w3.org/2000/xmlns/"});U.assign=su;U.find=ou;U.freeze=Se;U.HTML_BOOLEAN_ATTRIBUTES=Cr;U.HTML_RAW_TEXT_ELEMENTS=Ze;U.HTML_VOID_ELEMENTS=Tr;U.hasDefaultHTMLNamespace=mu;U.hasOwn=ye;U.isHTMLBooleanAttribute=lu;U.isHTMLRawTextElement=fu;U.isHTMLEscapableRawTextElement=pu;U.isHTMLMimeType=vr;U.isHTMLVoidElement=cu;U.isValidMimeType=hu;U.MIME_TYPE=Je;U.NAMESPACE=Eu});var nt=me(rt=>{"use strict";var gu=Ne();function yr(e,t){e.prototype=Object.create(Error.prototype,{constructor:{value:e},name:{value:e.name,enumerable:!0,writable:t}})}var et=gu.freeze({Error:"Error",IndexSizeError:"IndexSizeError",DomstringSizeError:"DomstringSizeError",HierarchyRequestError:"HierarchyRequestError",WrongDocumentError:"WrongDocumentError",InvalidCharacterError:"InvalidCharacterError",NoDataAllowedError:"NoDataAllowedError",NoModificationAllowedError:"NoModificationAllowedError",NotFoundError:"NotFoundError",NotSupportedError:"NotSupportedError",InUseAttributeError:"InUseAttributeError",InvalidStateError:"InvalidStateError",SyntaxError:"SyntaxError",InvalidModificationError:"InvalidModificationError",NamespaceError:"NamespaceError",InvalidAccessError:"InvalidAccessError",ValidationError:"ValidationError",TypeMismatchError:"TypeMismatchError",SecurityError:"SecurityError",NetworkError:"NetworkError",AbortError:"AbortError",URLMismatchError:"URLMismatchError",QuotaExceededError:"QuotaExceededError",TimeoutError:"TimeoutError",InvalidNodeTypeError:"InvalidNodeTypeError",DataCloneError:"DataCloneError",EncodingError:"EncodingError",NotReadableError:"NotReadableError",UnknownError:"UnknownError",ConstraintError:"ConstraintError",DataError:"DataError",TransactionInactiveError:"TransactionInactiveError",ReadOnlyError:"ReadOnlyError",VersionError:"VersionError",OperationError:"OperationError",NotAllowedError:"NotAllowedError",OptOutError:"OptOutError"}),Nr=Object.keys(et);function Ir(e){return typeof e=="number"&&e>=1&&e<=25}function Du(e){return typeof e=="string"&&e.substring(e.length-et.Error.length)===et.Error}function tt(e,t){Ir(e)?(this.name=Nr[e],this.message=t||""):(this.message=e,this.name=Du(t)?t:et.Error),Error.captureStackTrace&&Error.captureStackTrace(this,tt)}yr(tt,!0);Object.defineProperties(tt.prototype,{code:{enumerable:!0,get:function(){var e=Nr.indexOf(this.name);return Ir(e)?e:0}}});var xr={INDEX_SIZE_ERR:1,DOMSTRING_SIZE_ERR:2,HIERARCHY_REQUEST_ERR:3,WRONG_DOCUMENT_ERR:4,INVALID_CHARACTER_ERR:5,NO_DATA_ALLOWED_ERR:6,NO_MODIFICATION_ALLOWED_ERR:7,NOT_FOUND_ERR:8,NOT_SUPPORTED_ERR:9,INUSE_ATTRIBUTE_ERR:10,INVALID_STATE_ERR:11,SYNTAX_ERR:12,INVALID_MODIFICATION_ERR:13,NAMESPACE_ERR:14,INVALID_ACCESS_ERR:15,VALIDATION_ERR:16,TYPE_MISMATCH_ERR:17,SECURITY_ERR:18,NETWORK_ERR:19,ABORT_ERR:20,URL_MISMATCH_ERR:21,QUOTA_EXCEEDED_ERR:22,TIMEOUT_ERR:23,INVALID_NODE_TYPE_ERR:24,DATA_CLONE_ERR:25},Gt=Object.entries(xr);for(Ke=0;Ke<Gt.length;Ke++)wr=Gt[Ke][0],tt[wr]=Gt[Ke][1];var wr,Ke;function Yt(e,t,r){this.message=e,this.locator=t,this.cause=r,Error.captureStackTrace&&Error.captureStackTrace(this,Yt)}yr(Yt);rt.DOMException=tt;rt.DOMExceptionName=et;rt.ExceptionCode=xr;rt.ParseError=Yt});var Kt=me(g=>{"use strict";function Rr(e){try{typeof e!="function"&&(e=RegExp);var t=new e("\u{1D306}","u").exec("\u{1D306}");return!!t&&t[0].length===2}catch{}return!1}var Be=Rr();function de(e){if(e.source[0]!=="[")throw new Error(e+" can not be used with chars");return e.source.slice(1,e.source.lastIndexOf("]"))}function Le(e,t){if(e.source[0]!=="[")throw new Error("/"+e.source+"/ can not be used with chars_without");if(!t||typeof t!="string")throw new Error(JSON.stringify(t)+" is not a valid search");if(e.source.indexOf(t)===-1)throw new Error('"'+t+'" is not is /'+e.source+"/");if(t==="-"&&e.source.indexOf(t)!==1)throw new Error('"'+t+'" is not at the first postion of /'+e.source+"/");return new RegExp(e.source.replace(t,""),Be?"u":"")}function A(e){var t=this;return new RegExp(Array.prototype.slice.call(arguments).map(function(r){var n=typeof r=="string";if(n&&t===void 0&&r==="|")throw new Error("use regg instead of reg to wrap expressions with `|`!");return n?r:r.source}).join(""),Be?"u":"")}function E(e){if(arguments.length===0)throw new Error("no parameters provided");return A.apply(E,["(?:"].concat(Array.prototype.slice.call(arguments),[")"]))}var Au="\uFFFD",he=/[-\x09\x0A\x0D\x20-\x2C\x2E-\uD7FF\uE000-\uFFFD]/;Be&&(he=A("[",de(he),"\\u{10000}-\\u{10FFFF}","]"));var bu=new RegExp("[^"+de(he)+"]",Be?"u":""),bt=/[\x20\x09\x0D\x0A]/,Cu=de(bt),x=A(bt,"+"),L=A(bt,"*"),ut=/[:_a-zA-Z\xC0-\xD6\xD8-\xF6\xF8-\u02FF\u0370-\u1FFF\u200C-\u200D\u2070-\u218F\u2C00-\u2FEF\u3001-\uD7FF\uF900-\uFDCF\uFDF0-\uFFFD]/;Be&&(ut=A("[",de(ut),"\\u{10000}-\\u{10FFFF}","]"));var Tu=de(ut),jt=A("[",Tu,de(/[-.0-9\xB7]/),de(/[\u0300-\u036F\u203F-\u2040]/),"]"),W=A(ut,jt,"*"),vu=A("^",W,"$"),Sr=A(jt,"+"),wu=A("&",W,";"),yu=E(/&#[0-9]+;|&#x[0-9a-fA-F]+;/),it=E(wu,"|",yu),at=A("%",W,";"),Qt=E(A('"',E(/[^%&"]/,"|",at,"|",it),"*",'"'),"|",A("'",E(/[^%&']/,"|",at,"|",it),"*","'")),Nu=E('"',E(/[^<&"]/,"|",it),"*",'"',"|","'",E(/[^<&']/,"|",it),"*","'"),Iu=Le(ut,":"),xu=Le(jt,":"),$t=A(Iu,xu,"*"),Su=A("^",$t,"$"),ot=A($t,E(":",$t),"?"),Lu=A("^",ot,"$"),_u=A("(",ot,")"),_e=E(/"[^"]*"|'[^']*'/),Bu=A(/^<\?/,"(",W,")",E(x,"(?!",bt,")(",he,"*?)"),"?",/\?>/),Lr=/[\x20\x0D\x0Aa-zA-Z0-9-'()+,./:=?;!*#@$_%]/,st=E('"',Lr,'*"',"|","'",Le(Lr,"'"),"*'"),Mr="<!--",Pr="-->",Ou=A(Mr,E(Le(he,"-"),"|",A("-",Le(he,"-"))),"*",Pr),_r="#PCDATA",Ru=E(A(/\(/,L,_r,E(L,/\|/,L,ot),"*",L,/\)\*/),"|",A(/\(/,L,_r,L,/\)/)),Mu=/[?*+]?/,Pu=A(/\([^>]+\)/,Mu),Fu=E("EMPTY","|","ANY","|",Ru,"|",Pu),Uu="<!ELEMENT",qu=A(Uu,x,E(ot,"|",at),x,E(Fu,"|",at),L,">"),ku=A("NOTATION",x,/\(/,L,W,E(L,/\|/,L,W),"*",L,/\)/),Vu=A(/\(/,L,Sr,E(L,/\|/,L,Sr),"*",L,/\)/),Hu=E(ku,"|",Vu),Xu=E(/CDATA|ID|IDREF|IDREFS|ENTITY|ENTITIES|NMTOKEN|NMTOKENS/,"|",Hu),zu=E(/#REQUIRED|#IMPLIED/,"|",E(E("#FIXED",x),"?",Nu)),Gu=E(x,W,x,Xu,x,zu),Yu="<!ATTLIST",$u=A(Yu,x,W,Gu,"*",L,">"),Wt="about:legacy-compat",Wu=E('"'+Wt+'"',"|","'"+Wt+"'"),Zt="SYSTEM",Ct="PUBLIC",Tt=E(E(Zt,x,_e),"|",E(Ct,x,st,x,_e)),ju=A("^",E(E(Zt,x,"(?<SystemLiteralOnly>",_e,")"),"|",E(Ct,x,"(?<PubidLiteral>",st,")",x,"(?<SystemLiteral>",_e,")"))),Qu=A("^",st,"$"),Zu=A("^",_e,"$"),Ju=E(x,"NDATA",x,W),Ku=E(Qt,"|",E(Tt,Ju,"?")),Fr="<!ENTITY",ei=A(Fr,x,W,x,Ku,L,">"),ti=E(Qt,"|",Tt),ri=A(Fr,x,"%",x,W,x,ti,L,">"),ni=E(ei,"|",ri),ui=A(Ct,x,st),ii=A("<!NOTATION",x,W,x,E(Tt,"|",ui),L,">"),Jt=A(L,"=",L),Br=/1[.]\d+/,ai=A(x,"version",Jt,E("'",Br,"'","|",'"',Br,'"')),Or=/[A-Za-z][-A-Za-z0-9._]*/,oi=E(x,"encoding",Jt,E('"',Or,'"',"|","'",Or,"'")),si=E(x,"standalone",Jt,E("'",E("yes","|","no"),"'","|",'"',E("yes","|","no"),'"')),li=A(/^<\?xml/,ai,oi,"?",si,"?",L,/\?>/),ci="<!DOCTYPE",fi="<![CDATA[",pi="]]>",mi=/<!\[CDATA\[/,di=/\]\]>/,hi=A(he,"*?",di),Ei=A(mi,hi);g.chars=de;g.chars_without=Le;g.detectUnicodeSupport=Rr;g.reg=A;g.regg=E;g.ABOUT_LEGACY_COMPAT=Wt;g.ABOUT_LEGACY_COMPAT_SystemLiteral=Wu;g.AttlistDecl=$u;g.CDATA_START=fi;g.CDATA_END=pi;g.CDSect=Ei;g.Char=he;g.Comment=Ou;g.COMMENT_START=Mr;g.COMMENT_END=Pr;g.DOCTYPE_DECL_START=ci;g.elementdecl=qu;g.EntityDecl=ni;g.EntityValue=Qt;g.ExternalID=Tt;g.ExternalID_match=ju;g.Name=W;g.Name_exact=vu;g.NCName_exact=Su;g.NotationDecl=ii;g.Reference=it;g.PEReference=at;g.PI=Bu;g.PUBLIC=Ct;g.PubidLiteral=st;g.PubidLiteral_match=Qu;g.QName=ot;g.QName_exact=Lu;g.QName_group=_u;g.S=x;g.SChar_s=Cu;g.S_OPT=L;g.SYSTEM=Zt;g.SystemLiteral=_e;g.SystemLiteral_match=Zu;g.InvalidChar=bu;g.UNICODE_REPLACEMENT_CHARACTER=Au;g.UNICODE_SUPPORT=Be;g.XMLDecl=li});var lr=me(O=>{"use strict";var Z=Ne(),ie=Z.find,gi=Z.hasDefaultHTMLNamespace,Re=Z.hasOwn,Di=Z.isHTMLMimeType,Ai=Z.isHTMLRawTextElement,bi=Z.isHTMLVoidElement,lt=Z.MIME_TYPE,ae=Z.NAMESPACE,H=Symbol(),zr=nt(),p=zr.DOMException,k=zr.DOMExceptionName,B=Kt();function G(e){if(e!==H)throw new TypeError("Illegal constructor")}function Ci(e){return e!==""}function Ti(e){return e?e.split(/[\t\n\f\r ]+/).filter(Ci):[]}function vi(e,t){return Re(e,t)||(e[t]=!0),e}function Ur(e){if(!e)return[];var t=Ti(e);return Object.keys(t.reduce(vi,{}))}function wi(e){return function(t){return e&&e.indexOf(t)!==-1}}function Gr(e){if(!B.QName_exact.test(e))throw new p(p.INVALID_CHARACTER_ERR,'invalid character in qualified name "'+e+'"')}function tr(e,t){Gr(t),e=e||null;var r=null,n=t;if(t.indexOf(":")>=0){var u=t.split(":");r=u[0],n=u[1]}if(r!==null&&e===null)throw new p(p.NAMESPACE_ERR,"prefix is non-null and namespace is null");if(r==="xml"&&e!==Z.NAMESPACE.XML)throw new p(p.NAMESPACE_ERR,'prefix is "xml" and namespace is not the XML namespace');if((r==="xmlns"||t==="xmlns")&&e!==Z.NAMESPACE.XMLNS)throw new p(p.NAMESPACE_ERR,'either qualifiedName or prefix is "xmlns" and namespace is not the XMLNS namespace');if(e===Z.NAMESPACE.XMLNS&&r!=="xmlns"&&t!=="xmlns")throw new p(p.NAMESPACE_ERR,'namespace is the XMLNS namespace and neither qualifiedName nor prefix is "xmlns"');return[e,r,n]}function Fe(e,t){for(var r in e)Re(e,r)&&(t[r]=e[r])}function Y(e,t){var r=e.prototype;if(!(r instanceof t)){let n=function(){};n.prototype=t.prototype,n=new n,Fe(r,n),e.prototype=r=n}r.constructor!=e&&(typeof e!="function"&&console.error("unknown Class:"+e),r.constructor=e)}var $={},Q=$.ELEMENT_NODE=1,Me=$.ATTRIBUTE_NODE=2,ct=$.TEXT_NODE=3,Yr=$.CDATA_SECTION_NODE=4,$r=$.ENTITY_REFERENCE_NODE=5,yi=$.ENTITY_NODE=6,rr=$.PROCESSING_INSTRUCTION_NODE=7,nr=$.COMMENT_NODE=8,Oe=$.DOCUMENT_NODE=9,Wr=$.DOCUMENT_TYPE_NODE=10,Ee=$.DOCUMENT_FRAGMENT_NODE=11,Ni=$.NOTATION_NODE=12,_=Z.freeze({DOCUMENT_POSITION_DISCONNECTED:1,DOCUMENT_POSITION_PRECEDING:2,DOCUMENT_POSITION_FOLLOWING:4,DOCUMENT_POSITION_CONTAINS:8,DOCUMENT_POSITION_CONTAINED_BY:16,DOCUMENT_POSITION_IMPLEMENTATION_SPECIFIC:32});function jr(e,t){if(t.length<e.length)return jr(t,e);var r=null;for(var n in e){if(e[n]!==t[n])return r;r=e[n]}return r}function qr(e){return e.guid||(e.guid=Math.random()),e.guid}function R(){}R.prototype={length:0,item:function(e){return e>=0&&e<this.length?this[e]:null},toString:function(e){var t;typeof e=="function"?t={requireWellFormed:!1,splitCDATASections:!0,nodeFilter:e}:e?t={requireWellFormed:!!e.requireWellFormed,splitCDATASections:e.splitCDATASections!==!1,nodeFilter:e.nodeFilter||null}:t={requireWellFormed:!1,splitCDATASections:!0,nodeFilter:null};for(var r=[],n=0;n<this.length;n++)sr(this[n],r,null,t);return r.join("")},filter:function(e){return Array.prototype.filter.call(this,e)},indexOf:function(e){return Array.prototype.indexOf.call(this,e)}};R.prototype[Symbol.iterator]=function(){var e=this,t=0;return{next:function(){return t<e.length?{value:e[t++],done:!1}:{done:!0}},return:function(){return{done:!0}}}};function ue(e,t){this._node=e,this._refresh=t,Nt(this)}function Nt(e){var t=e._node._inc||e._node.ownerDocument._inc;if(e._inc!==t){var r=e._refresh(e._node);if(on(e,"length",r.length),!e.$$length||r.length<e.$$length)for(var n=r.length;n in e;n++)Re(e,n)&&delete e[n];Fe(r,e),e._inc=t}}ue.prototype.item=function(e){return Nt(this),this[e]||null};Y(ue,R);function Pe(){this._nsIndex=Object.create(null),this._noNsIndex=Object.create(null)}function Qr(e,t){for(var r=0;r<e.length;){if(e[r]===t)return r;r++}}function ur(e,t,r){if(!t)return e._noNsIndex;var n=e._nsIndex[t];return!n&&r&&(n=e._nsIndex[t]=Object.create(null)),n}function Ii(e,t,r){var n=ur(e,t,!1),u=n&&n[r];return u||null}function xi(e,t){ur(e,t.namespaceURI,!0)[t.localName]=t}function Si(e,t){var r=ur(e,t.namespaceURI,!1);r&&delete r[t.localName]}function Li(e,t,r,n){if(n?t[Qr(t,n)]=r:(t[t.length]=r,t.length++),xi(t,r),e){r.ownerElement=e;var u=e.ownerDocument;u&&(n&&Kr(u,e,n),_i(u,e,r))}}function kr(e,t,r){var n=Qr(t,r);if(n>=0){for(var u=t.length-1;n<=u;)t[n]=t[++n];if(t.length=u,Si(t,r),e){var i=e.ownerDocument;i&&Kr(i,e,r),r.ownerElement=null}}}Pe.prototype={length:0,item:R.prototype.item,getNamedItem:function(e){this._ownerElement&&this._ownerElement._isInHTMLDocumentAndNamespace()&&(e=e.toLowerCase());for(var t=0;t<this.length;){var r=this[t];if(r.nodeName===e)return r;t++}return null},setNamedItem:function(e){var t=e.ownerElement;if(t&&t!==this._ownerElement)throw new p(p.INUSE_ATTRIBUTE_ERR);var r=Ii(this,e.namespaceURI,e.localName);return r===e?e:(Li(this._ownerElement,this,e,r),r)},setNamedItemNS:function(e){return this.setNamedItem(e)},removeNamedItem:function(e){var t=this.getNamedItem(e);if(!t)throw new p(p.NOT_FOUND_ERR,e);return kr(this._ownerElement,this,t),t},removeNamedItemNS:function(e,t){var r=this.getNamedItemNS(e,t);if(!r)throw new p(p.NOT_FOUND_ERR,e?e+" : "+t:t);return kr(this._ownerElement,this,r),r},getNamedItemNS:function(e,t){e||(e=null);for(var r=0;r<this.length;){var n=this[r];if(n.localName===t&&n.namespaceURI===e)return n;r++}return null}};Pe.prototype[Symbol.iterator]=function(){var e=this,t=0;return{next:function(){return t<e.length?{value:e[t++],done:!1}:{done:!0}},return:function(){return{done:!0}}}};function Zr(){}Zr.prototype={hasFeature:function(e,t){return!0},createDocument:function(e,t,r){var n=lt.XML_APPLICATION;e===ae.HTML?n=lt.XML_XHTML_APPLICATION:e===ae.SVG&&(n=lt.XML_SVG_IMAGE);var u=new ce(H,{contentType:n});if(u.implementation=this,u.childNodes=new R,u.doctype=r||null,r&&u.appendChild(r),t){var i=u.createElementNS(e,t);u.appendChild(i)}return u},createDocumentType:function(e,t,r,n){Gr(e);var u=new St(H);return u.name=e,u.nodeName=e,u.publicId=t||"",u.systemId=r||"",u.internalSubset=n||"",u.childNodes=new R,u},createHTMLDocument:function(e){var t=new ce(H,{contentType:lt.HTML});if(t.implementation=this,t.childNodes=new R,e!==!1){t.doctype=this.createDocumentType("html"),t.doctype.ownerDocument=t,t.appendChild(t.doctype);var r=t.createElement("html");t.appendChild(r);var n=t.createElement("head");if(r.appendChild(n),typeof e=="string"){var u=t.createElement("title");u.appendChild(t.createTextNode(e)),n.appendChild(u)}r.appendChild(t.createElement("body"))}return t}};function w(e){G(e)}w.prototype={firstChild:null,lastChild:null,previousSibling:null,nextSibling:null,parentNode:null,get parentElement(){return this.parentNode&&this.parentNode.nodeType===this.ELEMENT_NODE?this.parentNode:null},childNodes:null,ownerDocument:null,nodeValue:null,namespaceURI:null,prefix:null,localName:null,baseURI:"about:blank",get isConnected(){var e=this.getRootNode();return e&&e.nodeType===e.DOCUMENT_NODE},contains:function(e){if(!e)return!1;var t=e;do{if(this===t)return!0;t=t.parentNode}while(t);return!1},getRootNode:function(e){var t=this;do{if(!t.parentNode)return t;t=t.parentNode}while(t)},isEqualNode:function(e){if(!e)return!1;for(var t=[{node:this,other:e}];t.length>0;){var r=t.pop(),n=r.node,u=r.other;if(n.nodeType!==u.nodeType)return!1;switch(n.nodeType){case n.DOCUMENT_TYPE_NODE:if(n.name!==u.name||n.publicId!==u.publicId||n.systemId!==u.systemId)return!1;break;case n.ELEMENT_NODE:if(n.namespaceURI!==u.namespaceURI||n.prefix!==u.prefix||n.localName!==u.localName||n.attributes.length!==u.attributes.length)return!1;for(var i=0;i<n.attributes.length;i++){var a=n.attributes.item(i),s=u.getAttributeNodeNS(a.namespaceURI,a.localName);if(!s)return!1;t.push({node:a,other:s})}break;case n.ATTRIBUTE_NODE:if(n.namespaceURI!==u.namespaceURI||n.localName!==u.localName||n.value!==u.value)return!1;break;case n.PROCESSING_INSTRUCTION_NODE:if(n.target!==u.target||n.data!==u.data)return!1;break;case n.TEXT_NODE:case n.CDATA_SECTION_NODE:case n.COMMENT_NODE:if(n.data!==u.data)return!1;break}if(n.childNodes.length!==u.childNodes.length)return!1;for(var i=n.childNodes.length-1;i>=0;i--)t.push({node:n.childNodes[i],other:u.childNodes[i]})}return!0},isSameNode:function(e){return this===e},insertBefore:function(e,t){return yt(this,e,t)},replaceChild:function(e,t){yt(this,e,t,rn),t&&this.removeChild(t)},removeChild:function(e){return en(this,e)},appendChild:function(e){return this.insertBefore(e,null)},hasChildNodes:function(){return this.firstChild!=null},cloneNode:function(e){return an(this.ownerDocument||this,this,e)},normalize:function(){q(this,null,{enter:function(e){for(var t=e.firstChild;t;){var r=t.nextSibling;if(r!==null&&r.nodeType===ct&&t.nodeType===ct){for(var n=[],u=r;u!==null&&u.nodeType===ct;)n.push(u.data),u=u.nextSibling;for(var i=t.nextSibling;i!==u;){var a=i.nextSibling;i.parentNode=null,i.previousSibling=null,i.nextSibling=null,i=a}t.nextSibling=u,u!==null?u.previousSibling=t:e.lastChild=t,t.appendData(n.join("")),ir(e.ownerDocument,e),t=u}else t=r}return!0}})},isSupported:function(e,t){return this.ownerDocument.implementation.hasFeature(e,t)},lookupPrefix:function(e){for(var t=this;t;){var r=t._nsMap;if(r){for(var n in r)if(Re(r,n)&&r[n]===e)return n}t=t.nodeType==Me?t.ownerDocument:t.parentNode}return null},lookupNamespaceURI:function(e){for(var t=this;t;){var r=t._nsMap;if(r&&Re(r,e))return r[e];t=t.nodeType==Me?t.ownerDocument:t.parentNode}return null},isDefaultNamespace:function(e){var t=this.lookupPrefix(e);return t==null},compareDocumentPosition:function(e){if(this===e)return 0;var t=e,r=this,n=null,u=null;if(t instanceof Ie&&(n=t,t=n.ownerElement),r instanceof Ie&&(u=r,r=u.ownerElement,n&&t&&r===t))for(var i=0,a;a=r.attributes[i];i++){if(a===n)return _.DOCUMENT_POSITION_IMPLEMENTATION_SPECIFIC+_.DOCUMENT_POSITION_PRECEDING;if(a===u)return _.DOCUMENT_POSITION_IMPLEMENTATION_SPECIFIC+_.DOCUMENT_POSITION_FOLLOWING}if(!t||!r||r.ownerDocument!==t.ownerDocument)return _.DOCUMENT_POSITION_DISCONNECTED+_.DOCUMENT_POSITION_IMPLEMENTATION_SPECIFIC+(qr(r.ownerDocument)>qr(t.ownerDocument)?_.DOCUMENT_POSITION_FOLLOWING:_.DOCUMENT_POSITION_PRECEDING);if(u&&t===r)return _.DOCUMENT_POSITION_CONTAINS+_.DOCUMENT_POSITION_PRECEDING;if(n&&t===r)return _.DOCUMENT_POSITION_CONTAINED_BY+_.DOCUMENT_POSITION_FOLLOWING;for(var s=[],l=t.parentNode;l;){if(!u&&l===r)return _.DOCUMENT_POSITION_CONTAINED_BY+_.DOCUMENT_POSITION_FOLLOWING;s.push(l),l=l.parentNode}s.reverse();for(var o=[],f=r.parentNode;f;){if(!n&&f===t)return _.DOCUMENT_POSITION_CONTAINS+_.DOCUMENT_POSITION_PRECEDING;o.push(f),f=f.parentNode}o.reverse();var c=jr(s,o);for(var m in c.childNodes){var d=c.childNodes[m];if(d===r)return _.DOCUMENT_POSITION_FOLLOWING;if(d===t)return _.DOCUMENT_POSITION_PRECEDING;if(o.indexOf(d)>=0)return _.DOCUMENT_POSITION_FOLLOWING;if(s.indexOf(d)>=0)return _.DOCUMENT_POSITION_PRECEDING}return 0}};function Jr(e){return e=="<"&&"&lt;"||e==">"&&"&gt;"||e=="&"&&"&amp;"||e=='"'&&"&quot;"||"&#"+e.charCodeAt()+";"}Fe($,w);Fe($,w.prototype);Fe(_,w);Fe(_,w.prototype);function wt(e,t){q(e,null,{enter:function(r){return t(r)?q.STOP:!0}})}function q(e,t,r){for(var n=[{node:e,context:t,phase:q.ENTER}];n.length>0;){var u=n.pop();if(u.phase===q.ENTER){var i=r.enter(u.node,u.context);if(i===q.STOP)return q.STOP;if(n.push({node:u.node,context:i,phase:q.EXIT}),i==null)continue;for(var a=u.node.lastChild;a;)n.push({node:a,context:i,phase:q.ENTER}),a=a.previousSibling}else r.exit&&r.exit(u.node,u.context)}}q.STOP=Symbol("walkDOM.STOP");q.ENTER=0;q.EXIT=1;function ce(e,t){G(e);var r=t||{};this.ownerDocument=this,this.contentType=r.contentType||lt.XML_APPLICATION,this.type=Di(this.contentType)?"html":"xml"}function _i(e,t,r){e&&e._inc++;var n=r.namespaceURI;n===ae.XMLNS&&(t._nsMap[r.prefix?r.localName:""]=r.value)}function Kr(e,t,r,n){e&&e._inc++;var u=r.namespaceURI;u===ae.XMLNS&&delete t._nsMap[r.prefix?r.localName:""]}function ir(e,t,r){if(e&&e._inc){e._inc++;var n=t.childNodes;if(r&&!r.nextSibling)n[n.length++]=r;else{for(var u=t.firstChild,i=0;u;)n[i++]=u,u=u.nextSibling;n.length=i,delete n[n.length]}}}function en(e,t){if(e!==t.parentNode)throw new p(p.NOT_FOUND_ERR,"child's parent is not parent");var r=t.previousSibling,n=t.nextSibling;return r?r.nextSibling=n:e.firstChild=n,n?n.previousSibling=r:e.lastChild=r,ir(e.ownerDocument,e),t.parentNode=null,t.previousSibling=null,t.nextSibling=null,t}function Bi(e){return e&&(e.nodeType===w.DOCUMENT_NODE||e.nodeType===w.DOCUMENT_FRAGMENT_NODE||e.nodeType===w.ELEMENT_NODE)}function Oi(e){return e&&(e.nodeType===w.CDATA_SECTION_NODE||e.nodeType===w.COMMENT_NODE||e.nodeType===w.DOCUMENT_FRAGMENT_NODE||e.nodeType===w.DOCUMENT_TYPE_NODE||e.nodeType===w.ELEMENT_NODE||e.nodeType===w.PROCESSING_INSTRUCTION_NODE||e.nodeType===w.TEXT_NODE)}function ge(e){return e&&e.nodeType===w.DOCUMENT_TYPE_NODE}function le(e){return e&&e.nodeType===w.ELEMENT_NODE}function tn(e){return e&&e.nodeType===w.TEXT_NODE}function Vr(e,t){var r=e.childNodes||[];if(ie(r,le)||ge(t))return!1;var n=ie(r,ge);return!(t&&n&&r.indexOf(n)>r.indexOf(t))}function Hr(e,t){var r=e.childNodes||[];function n(i){return le(i)&&i!==t}if(ie(r,n))return!1;var u=ie(r,ge);return!(t&&u&&r.indexOf(u)>r.indexOf(t))}function Ri(e,t,r){if(!Bi(e))throw new p(p.HIERARCHY_REQUEST_ERR,"Unexpected parent node type "+e.nodeType);if(r&&r.parentNode!==e)throw new p(p.NOT_FOUND_ERR,"child not in parent");if(!Oi(t)||ge(t)&&e.nodeType!==w.DOCUMENT_NODE)throw new p(p.HIERARCHY_REQUEST_ERR,"Unexpected node type "+t.nodeType+" for parent node type "+e.nodeType)}function Mi(e,t,r){var n=e.childNodes||[],u=t.childNodes||[];if(t.nodeType===w.DOCUMENT_FRAGMENT_NODE){var i=u.filter(le);if(i.length>1||ie(u,tn))throw new p(p.HIERARCHY_REQUEST_ERR,"More than one element or text in fragment");if(i.length===1&&!Vr(e,r))throw new p(p.HIERARCHY_REQUEST_ERR,"Element in fragment can not be inserted before doctype")}if(le(t)&&!Vr(e,r))throw new p(p.HIERARCHY_REQUEST_ERR,"Only one element can be added and only after doctype");if(ge(t)){if(ie(n,ge))throw new p(p.HIERARCHY_REQUEST_ERR,"Only one doctype is allowed");var a=ie(n,le);if(r&&n.indexOf(a)<n.indexOf(r))throw new p(p.HIERARCHY_REQUEST_ERR,"Doctype can only be inserted before an element");if(!r&&a)throw new p(p.HIERARCHY_REQUEST_ERR,"Doctype can not be appended since element is present")}}function rn(e,t,r){var n=e.childNodes||[],u=t.childNodes||[];if(t.nodeType===w.DOCUMENT_FRAGMENT_NODE){var i=u.filter(le);if(i.length>1||ie(u,tn))throw new p(p.HIERARCHY_REQUEST_ERR,"More than one element or text in fragment");if(i.length===1&&!Hr(e,r))throw new p(p.HIERARCHY_REQUEST_ERR,"Element in fragment can not be inserted before doctype")}if(le(t)&&!Hr(e,r))throw new p(p.HIERARCHY_REQUEST_ERR,"Only one element can be added and only after doctype");if(ge(t)){if(ie(n,function(l){return ge(l)&&l!==r}))throw new p(p.HIERARCHY_REQUEST_ERR,"Only one doctype is allowed");var a=ie(n,le);if(r&&n.indexOf(a)<n.indexOf(r))throw new p(p.HIERARCHY_REQUEST_ERR,"Doctype can only be inserted before an element")}}function yt(e,t,r,n){Ri(e,t,r),e.nodeType===w.DOCUMENT_NODE&&(n||Mi)(e,t,r);var u=t.parentNode;if(u&&u.removeChild(t),t.nodeType===Ee){var i=t.firstChild;if(i==null)return t;var a=t.lastChild}else i=a=t;var s=r?r.previousSibling:e.lastChild;i.previousSibling=s,a.nextSibling=r,s?s.nextSibling=i:e.firstChild=i,r==null?e.lastChild=a:r.previousSibling=a;do i.parentNode=e;while(i!==a&&(i=i.nextSibling));return ir(e.ownerDocument||e,e,t),t.nodeType==Ee&&(t.firstChild=t.lastChild=null),t}ce.prototype={implementation:null,nodeName:"#document",nodeType:Oe,doctype:null,documentElement:null,_inc:1,insertBefore:function(e,t){if(e.nodeType===Ee){for(var r=e.firstChild;r;){var n=r.nextSibling;this.insertBefore(r,t),r=n}return e}return yt(this,e,t),e.ownerDocument=this,this.documentElement===null&&e.nodeType===Q&&(this.documentElement=e),e},removeChild:function(e){var t=en(this,e);return t===this.documentElement&&(this.documentElement=null),t},replaceChild:function(e,t){yt(this,e,t,rn),e.ownerDocument=this,t&&this.removeChild(t),le(e)&&(this.documentElement=e)},importNode:function(e,t){return Pi(this,e,t)},getElementById:function(e){var t=null;return wt(this.documentElement,function(r){if(r.nodeType==Q&&r.getAttribute("id")==e)return t=r,!0}),t},createElement:function(e){var t=new fe(H);t.ownerDocument=this,this.type==="html"&&(e=e.toLowerCase()),gi(this.contentType)&&(t.namespaceURI=ae.HTML),t.nodeName=e,t.tagName=e,t.localName=e,t.childNodes=new R;var r=t.attributes=new Pe;return r._ownerElement=t,t},createDocumentFragment:function(){var e=new Ue(H);return e.ownerDocument=this,e.childNodes=new R,e},createTextNode:function(e){var t=new ft(H);return t.ownerDocument=this,t.childNodes=new R,t.appendData(e),t},createComment:function(e){var t=new It(H);return t.ownerDocument=this,t.childNodes=new R,t.appendData(e),t},createCDATASection:function(e){if(e.indexOf("]]>")!==-1)throw new p(p.INVALID_CHARACTER_ERR,'data contains "]]>"');var t=new xt(H);return t.ownerDocument=this,t.childNodes=new R,t.appendData(e),t},createProcessingInstruction:function(e,t){var r=new _t(H);return r.ownerDocument=this,r.childNodes=new R,r.nodeName=r.target=e,r.nodeValue=r.data=t,r},createAttribute:function(e){if(!B.QName_exact.test(e))throw new p(p.INVALID_CHARACTER_ERR,'invalid character in name "'+e+'"');return this.type==="html"&&(e=e.toLowerCase()),this._createAttribute(e)},_createAttribute:function(e){var t=new Ie(H);return t.ownerDocument=this,t.childNodes=new R,t.name=e,t.nodeName=e,t.localName=e,t.specified=!0,t},createEntityReference:function(e){if(!B.Name_exact.test(e))throw new p(p.INVALID_CHARACTER_ERR,'not a valid xml name "'+e+'"');if(this.type==="html")throw new p("document is an html document",k.NotSupportedError);var t=new Lt(H);return t.ownerDocument=this,t.childNodes=new R,t.nodeName=e,t},createElementNS:function(e,t){var r=tr(e,t),n=new fe(H),u=n.attributes=new Pe;return n.childNodes=new R,n.ownerDocument=this,n.nodeName=t,n.tagName=t,n.namespaceURI=r[0],n.prefix=r[1],n.localName=r[2],u._ownerElement=n,n},createAttributeNS:function(e,t){var r=tr(e,t),n=new Ie(H);return n.ownerDocument=this,n.childNodes=new R,n.nodeName=t,n.name=t,n.specified=!0,n.namespaceURI=r[0],n.prefix=r[1],n.localName=r[2],n}};Y(ce,w);function fe(e){G(e),this._nsMap=Object.create(null)}fe.prototype={nodeType:Q,attributes:null,getQualifiedName:function(){return this.prefix?this.prefix+":"+this.localName:this.localName},_isInHTMLDocumentAndNamespace:function(){return this.ownerDocument.type==="html"&&this.namespaceURI===ae.HTML},hasAttributes:function(){return!!(this.attributes&&this.attributes.length)},hasAttribute:function(e){return!!this.getAttributeNode(e)},getAttribute:function(e){var t=this.getAttributeNode(e);return t?t.value:null},getAttributeNode:function(e){return this._isInHTMLDocumentAndNamespace()&&(e=e.toLowerCase()),this.attributes.getNamedItem(e)},setAttribute:function(e,t){this._isInHTMLDocumentAndNamespace()&&(e=e.toLowerCase());var r=this.getAttributeNode(e);r?r.value=r.nodeValue=""+t:(r=this.ownerDocument._createAttribute(e),r.value=r.nodeValue=""+t,this.setAttributeNode(r))},removeAttribute:function(e){var t=this.getAttributeNode(e);t&&this.removeAttributeNode(t)},setAttributeNode:function(e){return this.attributes.setNamedItem(e)},setAttributeNodeNS:function(e){return this.attributes.setNamedItemNS(e)},removeAttributeNode:function(e){return this.attributes.removeNamedItem(e.nodeName)},removeAttributeNS:function(e,t){var r=this.getAttributeNodeNS(e,t);r&&this.removeAttributeNode(r)},hasAttributeNS:function(e,t){return this.getAttributeNodeNS(e,t)!=null},getAttributeNS:function(e,t){var r=this.getAttributeNodeNS(e,t);return r?r.value:null},setAttributeNS:function(e,t,r){var n=tr(e,t),u=n[2],i=this.getAttributeNodeNS(e,u);i?i.value=i.nodeValue=""+r:(i=this.ownerDocument.createAttributeNS(e,t),i.value=i.nodeValue=""+r,this.setAttributeNode(i))},getAttributeNodeNS:function(e,t){return this.attributes.getNamedItemNS(e,t)},getElementsByClassName:function(e){var t=Ur(e);return new ue(this,function(r){var n=[];return t.length>0&&wt(r,function(u){if(u!==r&&u.nodeType===Q){var i=u.getAttribute("class");if(i){var a=e===i;if(!a){var s=Ur(i);a=t.every(wi(s))}a&&n.push(u)}}}),n})},getElementsByTagName:function(e){var t=(this.nodeType===Oe?this:this.ownerDocument).type==="html",r=e.toLowerCase();return new ue(this,function(n){var u=[];return wt(n,function(i){if(!(i===n||i.nodeType!==Q))if(e==="*")u.push(i);else{var a=i.getQualifiedName(),s=t&&i.namespaceURI===ae.HTML?r:e;a===s&&u.push(i)}}),u})},getElementsByTagNameNS:function(e,t){return new ue(this,function(r){var n=[];return wt(r,function(u){u!==r&&u.nodeType===Q&&(e==="*"||u.namespaceURI===e)&&(t==="*"||u.localName==t)&&n.push(u)}),n})}};ce.prototype.getElementsByClassName=fe.prototype.getElementsByClassName;ce.prototype.getElementsByTagName=fe.prototype.getElementsByTagName;ce.prototype.getElementsByTagNameNS=fe.prototype.getElementsByTagNameNS;Y(fe,w);function Ie(e){G(e),this.namespaceURI=null,this.prefix=null,this.ownerElement=null}Ie.prototype.nodeType=Me;Y(Ie,w);function De(e){G(e)}De.prototype={data:"",substringData:function(e,t){return this.data.substring(e,e+t)},appendData:function(e){e=this.data+e,this.nodeValue=this.data=e,this.length=e.length},insertData:function(e,t){this.replaceData(e,0,t)},deleteData:function(e,t){this.replaceData(e,t,"")},replaceData:function(e,t,r){var n=this.data.substring(0,e),u=this.data.substring(e+t);r=n+r+u,this.nodeValue=this.data=r,this.length=r.length}};Y(De,w);function ft(e){G(e)}ft.prototype={nodeName:"#text",nodeType:ct,splitText:function(e){var t=this.data,r=t.substring(e);t=t.substring(0,e),this.data=this.nodeValue=t,this.length=t.length;var n=this.ownerDocument.createTextNode(r);return this.parentNode&&this.parentNode.insertBefore(n,this.nextSibling),n}};Y(ft,De);function It(e){G(e)}It.prototype={nodeName:"#comment",nodeType:nr};Y(It,De);function xt(e){G(e)}xt.prototype={nodeName:"#cdata-section",nodeType:Yr};Y(xt,ft);function St(e){G(e)}St.prototype.nodeType=Wr;Y(St,w);function ar(e){G(e)}ar.prototype.nodeType=Ni;Y(ar,w);function or(e){G(e)}or.prototype.nodeType=yi;Y(or,w);function Lt(e){G(e)}Lt.prototype.nodeType=$r;Y(Lt,w);function Ue(e){G(e)}Ue.prototype.nodeName="#document-fragment";Ue.prototype.nodeType=Ee;Y(Ue,w);function _t(e){G(e)}_t.prototype.nodeType=rr;Y(_t,De);function nn(){}nn.prototype.serializeToString=function(e,t){return un.call(e,t)};w.prototype.toString=un;function un(e){var t;typeof e=="function"?t={requireWellFormed:!1,splitCDATASections:!0,nodeFilter:e}:e!=null?t={requireWellFormed:!!e.requireWellFormed,splitCDATASections:e.splitCDATASections!==!1,nodeFilter:e.nodeFilter||null}:t={requireWellFormed:!1,splitCDATASections:!0,nodeFilter:null};var r=[],n=this.nodeType===Oe&&this.documentElement||this,u=n.prefix,i=n.namespaceURI;if(i&&u==null){var u=n.lookupPrefix(i);if(u==null)var a=[{namespace:i,prefix:null}]}return sr(this,r,a,t),r.join("")}function Xr(e,t,r){var n=e.prefix||"",u=e.namespaceURI;if(!u||n==="xml"&&u===ae.XML||u===ae.XMLNS)return!1;for(var i=r.length;i--;){var a=r[i];if(a.prefix===n)return a.namespace!==u}return!0}function vt(e,t,r,n){if(n&&!B.QName_exact.test(t))throw new p('The attribute name "'+t+'" is not a valid XML QName',k.InvalidStateError);e.push(" ",t,'="',r.replace(/[<>&"\t\n\r]/g,Jr),'"')}function sr(e,t,r,n){r||(r=[]);var u=n.nodeFilter,i=n.requireWellFormed,a=n.splitCDATASections,s=e.nodeType===Oe?e:e.ownerDocument,l=s.type==="html";q(e,{ns:r},{enter:function(o,f){var c=f.ns;if(u)if(o=u(o),o){if(typeof o=="string")return t.push(o),null}else return null;switch(o.nodeType){case Q:var m=o.attributes,d=m.length,N=o.tagName,h=N;if(!l&&!o.prefix&&o.namespaceURI){for(var v,b=0;b<m.length;b++)if(m.item(b).name==="xmlns"){v=m.item(b).value;break}if(!v)for(var F=c.length-1;F>=0;F--){var X=c[F];if(X.prefix===""&&X.namespace===o.namespaceURI){v=X.namespace;break}}if(v!==o.namespaceURI)for(var F=c.length-1;F>=0;F--){var X=c[F];if(X.namespace===o.namespaceURI){X.prefix&&(h=X.prefix+":"+N);break}}}if(i&&!B.QName_exact.test(h))throw new p('The element name "'+h+'" is not a valid XML QName',k.InvalidStateError);t.push("<",h);for(var C=c.slice(),T=0;T<d;T++){var P=m.item(T);P.prefix=="xmlns"?C.push({prefix:P.localName,namespace:P.value}):P.nodeName=="xmlns"&&C.push({prefix:"",namespace:P.value})}for(var T=0;T<d;T++){var P=m.item(T);if(Xr(P,l,C)){var V=P.prefix||"",K=P.namespaceURI;vt(t,V?"xmlns:"+V:"xmlns",K,i),C.push({prefix:V,namespace:K})}var ee=u?u(P):P;ee&&(typeof ee=="string"?t.push(ee):vt(t,ee.name,ee.value,i))}if(N===h&&Xr(o,l,C)){var We=o.prefix||"",K=o.namespaceURI;vt(t,We?"xmlns:"+We:"xmlns",K,i),C.push({prefix:We,namespace:K})}var be=!o.firstChild;if(be&&(l||o.namespaceURI===ae.HTML)&&(be=bi(N)),be)return t.push("/>"),null;if(t.push(">"),l&&Ai(N)){for(var te=o.firstChild;te;)te.data?t.push(te.data):sr(te,t,C.slice(),n),te=te.nextSibling;return t.push("</",h,">"),null}return{ns:C,tag:h};case Oe:case Ee:if(i&&o.nodeType===Oe&&o.documentElement==null)throw new p("The Document has no documentElement",k.InvalidStateError);return{ns:c};case Me:return vt(t,o.name,o.value,i),null;case ct:if(i&&B.InvalidChar.test(o.data))throw new p("The Text node data contains characters outside the XML Char production",k.InvalidStateError);return t.push(o.data.replace(/[<&>]/g,Jr)),null;case Yr:if(i&&o.data.indexOf("]]>")!==-1)throw new p('The CDATASection data contains "]]>"',k.InvalidStateError);return a?t.push(B.CDATA_START,o.data.replace(/]]>/g,"]]]]><![CDATA[>"),B.CDATA_END):t.push(B.CDATA_START,o.data,B.CDATA_END),null;case nr:if(i){if(B.InvalidChar.test(o.data))throw new p("The comment node data contains characters outside the XML Char production",k.InvalidStateError);if(o.data.indexOf("--")!==-1||o.data[o.data.length-1]==="-")throw new p('The comment node data contains "--" or ends with "-"',k.InvalidStateError)}return t.push(B.COMMENT_START,o.data,B.COMMENT_END),null;case Wr:var Ce=o.publicId,S=o.systemId;if(i){if(!B.Name_exact.test(o.name))throw new p('The doctype name "'+o.name+'" is not a valid XML Name',k.InvalidStateError);if(Ce&&!B.PubidLiteral_match.test(Ce))throw new p("DocumentType publicId is not a valid PubidLiteral",k.InvalidStateError);if(S&&S!=="."&&!B.SystemLiteral_match.test(S))throw new p("DocumentType systemId is not a valid SystemLiteral",k.InvalidStateError);if(o.internalSubset&&o.internalSubset.indexOf("]>")!==-1)throw new p('DocumentType internalSubset contains "]>"',k.InvalidStateError)}return t.push(B.DOCTYPE_DECL_START," ",o.name),Ce?(t.push(" ",B.PUBLIC," ",Ce),S&&S!=="."&&t.push(" ",S)):S&&S!=="."&&t.push(" ",B.SYSTEM," ",S),o.internalSubset&&t.push(" [",o.internalSubset,"]"),t.push(">"),null;case rr:if(i){if(!B.NCName_exact.test(o.target)||o.target.toLowerCase()==="xml")throw new p('The processing instruction target "'+o.target+'" is not a valid XML NCName or is reserved',k.InvalidStateError);if(B.InvalidChar.test(o.data))throw new p("The ProcessingInstruction data contains characters outside the XML Char production",k.InvalidStateError);if(o.data.indexOf("?>")!==-1)throw new p('The ProcessingInstruction data contains "?>"',k.InvalidStateError)}return t.push("<?",o.target," ",o.data,"?>"),null;case $r:if(i&&!B.Name_exact.test(o.nodeName))throw new p('The entity reference name "'+o.nodeName+'" is not a valid XML Name',k.InvalidStateError);return t.push("&",o.nodeName,";"),null;default:return t.push("??",o.nodeName),null}},exit:function(o,f){f&&f.tag&&t.push("</",f.tag,">")}})}function Pi(e,t,r){var n;return q(t,null,{enter:function(u,i){var a=u.cloneNode(!1);a.ownerDocument=e,a.parentNode=null,i===null?n=a:i.appendChild(a);var s=u.nodeType===Me||r;return s?a:null}}),n}function an(e,t,r){var n;return q(t,null,{enter:function(u,i){var a=new u.constructor(H);for(var s in u)if(Re(u,s)){var l=u[s];typeof l!="object"&&l!=a[s]&&(a[s]=l)}u.childNodes&&(a.childNodes=new R),a.ownerDocument=e;var o=r;switch(a.nodeType){case Q:var f=u.attributes,c=a.attributes=new Pe,m=f.length;c._ownerElement=a;for(var d=0;d<m;d++)a.setAttributeNode(an(e,f.item(d),!0));break;case Me:o=!0}return i!==null?i.appendChild(a):n=a,o?a:null}}),n}function on(e,t,r){e[t]=r}function er(e){for(var t=[],r=e.firstChild;r;)r.nodeType===Q&&t.push(r),r=r.nextSibling;return t}try{Object.defineProperty&&(Object.defineProperty(ue.prototype,"length",{get:function(){return Nt(this),this.$$length}}),Object.defineProperty(w.prototype,"textContent",{get:function(){if(this.nodeType===Q||this.nodeType===Ee){var e=[];return q(this,null,{enter:function(t){if(t.nodeType===Q||t.nodeType===Ee)return!0;if(t.nodeType===rr||t.nodeType===nr)return null;e.push(t.nodeValue)}}),e.join("")}return this.nodeValue},set:function(e){switch(this.nodeType){case Q:case Ee:for(;this.firstChild;)this.removeChild(this.firstChild);(e||String(e))&&this.appendChild(this.ownerDocument.createTextNode(e));break;default:this.data=e,this.value=e,this.nodeValue=e}}}),Object.defineProperty(De.prototype,"data",{get:function(){return this._data!=null?this._data:""},set:function(e){this._data=e,this.length=typeof e=="string"?e.length:0}}),Object.defineProperty(De.prototype,"nodeValue",{get:function(){return this.data},set:function(e){this.data=e},enumerable:!0,configurable:!0}),Object.defineProperty(fe.prototype,"children",{get:function(){return new ue(this,er)}}),Object.defineProperty(ce.prototype,"children",{get:function(){return new ue(this,er)}}),Object.defineProperty(Ue.prototype,"children",{get:function(){return new ue(this,er)}}),on=function(e,t,r){e["$$"+t]=r})}catch{}O._updateLiveList=Nt;O.Attr=Ie;O.CDATASection=xt;O.CharacterData=De;O.Comment=It;O.Document=ce;O.DocumentFragment=Ue;O.DocumentType=St;O.DOMImplementation=Zr;O.Element=fe;O.Entity=or;O.EntityReference=Lt;O.LiveNodeList=ue;O.NamedNodeMap=Pe;O.Node=w;O.NodeList=R;O.Notation=ar;O.Text=ft;O.ProcessingInstruction=_t;O.walkDOM=q;O.XMLSerializer=nn});var ln=me(pt=>{"use strict";var sn=Ne().freeze;pt.XML_ENTITIES=sn({amp:"&",apos:"'",gt:">",lt:"<",quot:'"'});pt.HTML_ENTITIES=sn({Aacute:"\xC1",aacute:"\xE1",Abreve:"\u0102",abreve:"\u0103",ac:"\u223E",acd:"\u223F",acE:"\u223E\u0333",Acirc:"\xC2",acirc:"\xE2",acute:"\xB4",Acy:"\u0410",acy:"\u0430",AElig:"\xC6",aelig:"\xE6",af:"\u2061",Afr:"\u{1D504}",afr:"\u{1D51E}",Agrave:"\xC0",agrave:"\xE0",alefsym:"\u2135",aleph:"\u2135",Alpha:"\u0391",alpha:"\u03B1",Amacr:"\u0100",amacr:"\u0101",amalg:"\u2A3F",AMP:"&",amp:"&",And:"\u2A53",and:"\u2227",andand:"\u2A55",andd:"\u2A5C",andslope:"\u2A58",andv:"\u2A5A",ang:"\u2220",ange:"\u29A4",angle:"\u2220",angmsd:"\u2221",angmsdaa:"\u29A8",angmsdab:"\u29A9",angmsdac:"\u29AA",angmsdad:"\u29AB",angmsdae:"\u29AC",angmsdaf:"\u29AD",angmsdag:"\u29AE",angmsdah:"\u29AF",angrt:"\u221F",angrtvb:"\u22BE",angrtvbd:"\u299D",angsph:"\u2222",angst:"\xC5",angzarr:"\u237C",Aogon:"\u0104",aogon:"\u0105",Aopf:"\u{1D538}",aopf:"\u{1D552}",ap:"\u2248",apacir:"\u2A6F",apE:"\u2A70",ape:"\u224A",apid:"\u224B",apos:"'",ApplyFunction:"\u2061",approx:"\u2248",approxeq:"\u224A",Aring:"\xC5",aring:"\xE5",Ascr:"\u{1D49C}",ascr:"\u{1D4B6}",Assign:"\u2254",ast:"*",asymp:"\u2248",asympeq:"\u224D",Atilde:"\xC3",atilde:"\xE3",Auml:"\xC4",auml:"\xE4",awconint:"\u2233",awint:"\u2A11",backcong:"\u224C",backepsilon:"\u03F6",backprime:"\u2035",backsim:"\u223D",backsimeq:"\u22CD",Backslash:"\u2216",Barv:"\u2AE7",barvee:"\u22BD",Barwed:"\u2306",barwed:"\u2305",barwedge:"\u2305",bbrk:"\u23B5",bbrktbrk:"\u23B6",bcong:"\u224C",Bcy:"\u0411",bcy:"\u0431",bdquo:"\u201E",becaus:"\u2235",Because:"\u2235",because:"\u2235",bemptyv:"\u29B0",bepsi:"\u03F6",bernou:"\u212C",Bernoullis:"\u212C",Beta:"\u0392",beta:"\u03B2",beth:"\u2136",between:"\u226C",Bfr:"\u{1D505}",bfr:"\u{1D51F}",bigcap:"\u22C2",bigcirc:"\u25EF",bigcup:"\u22C3",bigodot:"\u2A00",bigoplus:"\u2A01",bigotimes:"\u2A02",bigsqcup:"\u2A06",bigstar:"\u2605",bigtriangledown:"\u25BD",bigtriangleup:"\u25B3",biguplus:"\u2A04",bigvee:"\u22C1",bigwedge:"\u22C0",bkarow:"\u290D",blacklozenge:"\u29EB",blacksquare:"\u25AA",blacktriangle:"\u25B4",blacktriangledown:"\u25BE",blacktriangleleft:"\u25C2",blacktriangleright:"\u25B8",blank:"\u2423",blk12:"\u2592",blk14:"\u2591",blk34:"\u2593",block:"\u2588",bne:"=\u20E5",bnequiv:"\u2261\u20E5",bNot:"\u2AED",bnot:"\u2310",Bopf:"\u{1D539}",bopf:"\u{1D553}",bot:"\u22A5",bottom:"\u22A5",bowtie:"\u22C8",boxbox:"\u29C9",boxDL:"\u2557",boxDl:"\u2556",boxdL:"\u2555",boxdl:"\u2510",boxDR:"\u2554",boxDr:"\u2553",boxdR:"\u2552",boxdr:"\u250C",boxH:"\u2550",boxh:"\u2500",boxHD:"\u2566",boxHd:"\u2564",boxhD:"\u2565",boxhd:"\u252C",boxHU:"\u2569",boxHu:"\u2567",boxhU:"\u2568",boxhu:"\u2534",boxminus:"\u229F",boxplus:"\u229E",boxtimes:"\u22A0",boxUL:"\u255D",boxUl:"\u255C",boxuL:"\u255B",boxul:"\u2518",boxUR:"\u255A",boxUr:"\u2559",boxuR:"\u2558",boxur:"\u2514",boxV:"\u2551",boxv:"\u2502",boxVH:"\u256C",boxVh:"\u256B",boxvH:"\u256A",boxvh:"\u253C",boxVL:"\u2563",boxVl:"\u2562",boxvL:"\u2561",boxvl:"\u2524",boxVR:"\u2560",boxVr:"\u255F",boxvR:"\u255E",boxvr:"\u251C",bprime:"\u2035",Breve:"\u02D8",breve:"\u02D8",brvbar:"\xA6",Bscr:"\u212C",bscr:"\u{1D4B7}",bsemi:"\u204F",bsim:"\u223D",bsime:"\u22CD",bsol:"\\",bsolb:"\u29C5",bsolhsub:"\u27C8",bull:"\u2022",bullet:"\u2022",bump:"\u224E",bumpE:"\u2AAE",bumpe:"\u224F",Bumpeq:"\u224E",bumpeq:"\u224F",Cacute:"\u0106",cacute:"\u0107",Cap:"\u22D2",cap:"\u2229",capand:"\u2A44",capbrcup:"\u2A49",capcap:"\u2A4B",capcup:"\u2A47",capdot:"\u2A40",CapitalDifferentialD:"\u2145",caps:"\u2229\uFE00",caret:"\u2041",caron:"\u02C7",Cayleys:"\u212D",ccaps:"\u2A4D",Ccaron:"\u010C",ccaron:"\u010D",Ccedil:"\xC7",ccedil:"\xE7",Ccirc:"\u0108",ccirc:"\u0109",Cconint:"\u2230",ccups:"\u2A4C",ccupssm:"\u2A50",Cdot:"\u010A",cdot:"\u010B",cedil:"\xB8",Cedilla:"\xB8",cemptyv:"\u29B2",cent:"\xA2",CenterDot:"\xB7",centerdot:"\xB7",Cfr:"\u212D",cfr:"\u{1D520}",CHcy:"\u0427",chcy:"\u0447",check:"\u2713",checkmark:"\u2713",Chi:"\u03A7",chi:"\u03C7",cir:"\u25CB",circ:"\u02C6",circeq:"\u2257",circlearrowleft:"\u21BA",circlearrowright:"\u21BB",circledast:"\u229B",circledcirc:"\u229A",circleddash:"\u229D",CircleDot:"\u2299",circledR:"\xAE",circledS:"\u24C8",CircleMinus:"\u2296",CirclePlus:"\u2295",CircleTimes:"\u2297",cirE:"\u29C3",cire:"\u2257",cirfnint:"\u2A10",cirmid:"\u2AEF",cirscir:"\u29C2",ClockwiseContourIntegral:"\u2232",CloseCurlyDoubleQuote:"\u201D",CloseCurlyQuote:"\u2019",clubs:"\u2663",clubsuit:"\u2663",Colon:"\u2237",colon:":",Colone:"\u2A74",colone:"\u2254",coloneq:"\u2254",comma:",",commat:"@",comp:"\u2201",compfn:"\u2218",complement:"\u2201",complexes:"\u2102",cong:"\u2245",congdot:"\u2A6D",Congruent:"\u2261",Conint:"\u222F",conint:"\u222E",ContourIntegral:"\u222E",Copf:"\u2102",copf:"\u{1D554}",coprod:"\u2210",Coproduct:"\u2210",COPY:"\xA9",copy:"\xA9",copysr:"\u2117",CounterClockwiseContourIntegral:"\u2233",crarr:"\u21B5",Cross:"\u2A2F",cross:"\u2717",Cscr:"\u{1D49E}",cscr:"\u{1D4B8}",csub:"\u2ACF",csube:"\u2AD1",csup:"\u2AD0",csupe:"\u2AD2",ctdot:"\u22EF",cudarrl:"\u2938",cudarrr:"\u2935",cuepr:"\u22DE",cuesc:"\u22DF",cularr:"\u21B6",cularrp:"\u293D",Cup:"\u22D3",cup:"\u222A",cupbrcap:"\u2A48",CupCap:"\u224D",cupcap:"\u2A46",cupcup:"\u2A4A",cupdot:"\u228D",cupor:"\u2A45",cups:"\u222A\uFE00",curarr:"\u21B7",curarrm:"\u293C",curlyeqprec:"\u22DE",curlyeqsucc:"\u22DF",curlyvee:"\u22CE",curlywedge:"\u22CF",curren:"\xA4",curvearrowleft:"\u21B6",curvearrowright:"\u21B7",cuvee:"\u22CE",cuwed:"\u22CF",cwconint:"\u2232",cwint:"\u2231",cylcty:"\u232D",Dagger:"\u2021",dagger:"\u2020",daleth:"\u2138",Darr:"\u21A1",dArr:"\u21D3",darr:"\u2193",dash:"\u2010",Dashv:"\u2AE4",dashv:"\u22A3",dbkarow:"\u290F",dblac:"\u02DD",Dcaron:"\u010E",dcaron:"\u010F",Dcy:"\u0414",dcy:"\u0434",DD:"\u2145",dd:"\u2146",ddagger:"\u2021",ddarr:"\u21CA",DDotrahd:"\u2911",ddotseq:"\u2A77",deg:"\xB0",Del:"\u2207",Delta:"\u0394",delta:"\u03B4",demptyv:"\u29B1",dfisht:"\u297F",Dfr:"\u{1D507}",dfr:"\u{1D521}",dHar:"\u2965",dharl:"\u21C3",dharr:"\u21C2",DiacriticalAcute:"\xB4",DiacriticalDot:"\u02D9",DiacriticalDoubleAcute:"\u02DD",DiacriticalGrave:"`",DiacriticalTilde:"\u02DC",diam:"\u22C4",Diamond:"\u22C4",diamond:"\u22C4",diamondsuit:"\u2666",diams:"\u2666",die:"\xA8",DifferentialD:"\u2146",digamma:"\u03DD",disin:"\u22F2",div:"\xF7",divide:"\xF7",divideontimes:"\u22C7",divonx:"\u22C7",DJcy:"\u0402",djcy:"\u0452",dlcorn:"\u231E",dlcrop:"\u230D",dollar:"$",Dopf:"\u{1D53B}",dopf:"\u{1D555}",Dot:"\xA8",dot:"\u02D9",DotDot:"\u20DC",doteq:"\u2250",doteqdot:"\u2251",DotEqual:"\u2250",dotminus:"\u2238",dotplus:"\u2214",dotsquare:"\u22A1",doublebarwedge:"\u2306",DoubleContourIntegral:"\u222F",DoubleDot:"\xA8",DoubleDownArrow:"\u21D3",DoubleLeftArrow:"\u21D0",DoubleLeftRightArrow:"\u21D4",DoubleLeftTee:"\u2AE4",DoubleLongLeftArrow:"\u27F8",DoubleLongLeftRightArrow:"\u27FA",DoubleLongRightArrow:"\u27F9",DoubleRightArrow:"\u21D2",DoubleRightTee:"\u22A8",DoubleUpArrow:"\u21D1",DoubleUpDownArrow:"\u21D5",DoubleVerticalBar:"\u2225",DownArrow:"\u2193",Downarrow:"\u21D3",downarrow:"\u2193",DownArrowBar:"\u2913",DownArrowUpArrow:"\u21F5",DownBreve:"\u0311",downdownarrows:"\u21CA",downharpoonleft:"\u21C3",downharpoonright:"\u21C2",DownLeftRightVector:"\u2950",DownLeftTeeVector:"\u295E",DownLeftVector:"\u21BD",DownLeftVectorBar:"\u2956",DownRightTeeVector:"\u295F",DownRightVector:"\u21C1",DownRightVectorBar:"\u2957",DownTee:"\u22A4",DownTeeArrow:"\u21A7",drbkarow:"\u2910",drcorn:"\u231F",drcrop:"\u230C",Dscr:"\u{1D49F}",dscr:"\u{1D4B9}",DScy:"\u0405",dscy:"\u0455",dsol:"\u29F6",Dstrok:"\u0110",dstrok:"\u0111",dtdot:"\u22F1",dtri:"\u25BF",dtrif:"\u25BE",duarr:"\u21F5",duhar:"\u296F",dwangle:"\u29A6",DZcy:"\u040F",dzcy:"\u045F",dzigrarr:"\u27FF",Eacute:"\xC9",eacute:"\xE9",easter:"\u2A6E",Ecaron:"\u011A",ecaron:"\u011B",ecir:"\u2256",Ecirc:"\xCA",ecirc:"\xEA",ecolon:"\u2255",Ecy:"\u042D",ecy:"\u044D",eDDot:"\u2A77",Edot:"\u0116",eDot:"\u2251",edot:"\u0117",ee:"\u2147",efDot:"\u2252",Efr:"\u{1D508}",efr:"\u{1D522}",eg:"\u2A9A",Egrave:"\xC8",egrave:"\xE8",egs:"\u2A96",egsdot:"\u2A98",el:"\u2A99",Element:"\u2208",elinters:"\u23E7",ell:"\u2113",els:"\u2A95",elsdot:"\u2A97",Emacr:"\u0112",emacr:"\u0113",empty:"\u2205",emptyset:"\u2205",EmptySmallSquare:"\u25FB",emptyv:"\u2205",EmptyVerySmallSquare:"\u25AB",emsp:"\u2003",emsp13:"\u2004",emsp14:"\u2005",ENG:"\u014A",eng:"\u014B",ensp:"\u2002",Eogon:"\u0118",eogon:"\u0119",Eopf:"\u{1D53C}",eopf:"\u{1D556}",epar:"\u22D5",eparsl:"\u29E3",eplus:"\u2A71",epsi:"\u03B5",Epsilon:"\u0395",epsilon:"\u03B5",epsiv:"\u03F5",eqcirc:"\u2256",eqcolon:"\u2255",eqsim:"\u2242",eqslantgtr:"\u2A96",eqslantless:"\u2A95",Equal:"\u2A75",equals:"=",EqualTilde:"\u2242",equest:"\u225F",Equilibrium:"\u21CC",equiv:"\u2261",equivDD:"\u2A78",eqvparsl:"\u29E5",erarr:"\u2971",erDot:"\u2253",Escr:"\u2130",escr:"\u212F",esdot:"\u2250",Esim:"\u2A73",esim:"\u2242",Eta:"\u0397",eta:"\u03B7",ETH:"\xD0",eth:"\xF0",Euml:"\xCB",euml:"\xEB",euro:"\u20AC",excl:"!",exist:"\u2203",Exists:"\u2203",expectation:"\u2130",ExponentialE:"\u2147",exponentiale:"\u2147",fallingdotseq:"\u2252",Fcy:"\u0424",fcy:"\u0444",female:"\u2640",ffilig:"\uFB03",fflig:"\uFB00",ffllig:"\uFB04",Ffr:"\u{1D509}",ffr:"\u{1D523}",filig:"\uFB01",FilledSmallSquare:"\u25FC",FilledVerySmallSquare:"\u25AA",fjlig:"fj",flat:"\u266D",fllig:"\uFB02",fltns:"\u25B1",fnof:"\u0192",Fopf:"\u{1D53D}",fopf:"\u{1D557}",ForAll:"\u2200",forall:"\u2200",fork:"\u22D4",forkv:"\u2AD9",Fouriertrf:"\u2131",fpartint:"\u2A0D",frac12:"\xBD",frac13:"\u2153",frac14:"\xBC",frac15:"\u2155",frac16:"\u2159",frac18:"\u215B",frac23:"\u2154",frac25:"\u2156",frac34:"\xBE",frac35:"\u2157",frac38:"\u215C",frac45:"\u2158",frac56:"\u215A",frac58:"\u215D",frac78:"\u215E",frasl:"\u2044",frown:"\u2322",Fscr:"\u2131",fscr:"\u{1D4BB}",gacute:"\u01F5",Gamma:"\u0393",gamma:"\u03B3",Gammad:"\u03DC",gammad:"\u03DD",gap:"\u2A86",Gbreve:"\u011E",gbreve:"\u011F",Gcedil:"\u0122",Gcirc:"\u011C",gcirc:"\u011D",Gcy:"\u0413",gcy:"\u0433",Gdot:"\u0120",gdot:"\u0121",gE:"\u2267",ge:"\u2265",gEl:"\u2A8C",gel:"\u22DB",geq:"\u2265",geqq:"\u2267",geqslant:"\u2A7E",ges:"\u2A7E",gescc:"\u2AA9",gesdot:"\u2A80",gesdoto:"\u2A82",gesdotol:"\u2A84",gesl:"\u22DB\uFE00",gesles:"\u2A94",Gfr:"\u{1D50A}",gfr:"\u{1D524}",Gg:"\u22D9",gg:"\u226B",ggg:"\u22D9",gimel:"\u2137",GJcy:"\u0403",gjcy:"\u0453",gl:"\u2277",gla:"\u2AA5",glE:"\u2A92",glj:"\u2AA4",gnap:"\u2A8A",gnapprox:"\u2A8A",gnE:"\u2269",gne:"\u2A88",gneq:"\u2A88",gneqq:"\u2269",gnsim:"\u22E7",Gopf:"\u{1D53E}",gopf:"\u{1D558}",grave:"`",GreaterEqual:"\u2265",GreaterEqualLess:"\u22DB",GreaterFullEqual:"\u2267",GreaterGreater:"\u2AA2",GreaterLess:"\u2277",GreaterSlantEqual:"\u2A7E",GreaterTilde:"\u2273",Gscr:"\u{1D4A2}",gscr:"\u210A",gsim:"\u2273",gsime:"\u2A8E",gsiml:"\u2A90",Gt:"\u226B",GT:">",gt:">",gtcc:"\u2AA7",gtcir:"\u2A7A",gtdot:"\u22D7",gtlPar:"\u2995",gtquest:"\u2A7C",gtrapprox:"\u2A86",gtrarr:"\u2978",gtrdot:"\u22D7",gtreqless:"\u22DB",gtreqqless:"\u2A8C",gtrless:"\u2277",gtrsim:"\u2273",gvertneqq:"\u2269\uFE00",gvnE:"\u2269\uFE00",Hacek:"\u02C7",hairsp:"\u200A",half:"\xBD",hamilt:"\u210B",HARDcy:"\u042A",hardcy:"\u044A",hArr:"\u21D4",harr:"\u2194",harrcir:"\u2948",harrw:"\u21AD",Hat:"^",hbar:"\u210F",Hcirc:"\u0124",hcirc:"\u0125",hearts:"\u2665",heartsuit:"\u2665",hellip:"\u2026",hercon:"\u22B9",Hfr:"\u210C",hfr:"\u{1D525}",HilbertSpace:"\u210B",hksearow:"\u2925",hkswarow:"\u2926",hoarr:"\u21FF",homtht:"\u223B",hookleftarrow:"\u21A9",hookrightarrow:"\u21AA",Hopf:"\u210D",hopf:"\u{1D559}",horbar:"\u2015",HorizontalLine:"\u2500",Hscr:"\u210B",hscr:"\u{1D4BD}",hslash:"\u210F",Hstrok:"\u0126",hstrok:"\u0127",HumpDownHump:"\u224E",HumpEqual:"\u224F",hybull:"\u2043",hyphen:"\u2010",Iacute:"\xCD",iacute:"\xED",ic:"\u2063",Icirc:"\xCE",icirc:"\xEE",Icy:"\u0418",icy:"\u0438",Idot:"\u0130",IEcy:"\u0415",iecy:"\u0435",iexcl:"\xA1",iff:"\u21D4",Ifr:"\u2111",ifr:"\u{1D526}",Igrave:"\xCC",igrave:"\xEC",ii:"\u2148",iiiint:"\u2A0C",iiint:"\u222D",iinfin:"\u29DC",iiota:"\u2129",IJlig:"\u0132",ijlig:"\u0133",Im:"\u2111",Imacr:"\u012A",imacr:"\u012B",image:"\u2111",ImaginaryI:"\u2148",imagline:"\u2110",imagpart:"\u2111",imath:"\u0131",imof:"\u22B7",imped:"\u01B5",Implies:"\u21D2",in:"\u2208",incare:"\u2105",infin:"\u221E",infintie:"\u29DD",inodot:"\u0131",Int:"\u222C",int:"\u222B",intcal:"\u22BA",integers:"\u2124",Integral:"\u222B",intercal:"\u22BA",Intersection:"\u22C2",intlarhk:"\u2A17",intprod:"\u2A3C",InvisibleComma:"\u2063",InvisibleTimes:"\u2062",IOcy:"\u0401",iocy:"\u0451",Iogon:"\u012E",iogon:"\u012F",Iopf:"\u{1D540}",iopf:"\u{1D55A}",Iota:"\u0399",iota:"\u03B9",iprod:"\u2A3C",iquest:"\xBF",Iscr:"\u2110",iscr:"\u{1D4BE}",isin:"\u2208",isindot:"\u22F5",isinE:"\u22F9",isins:"\u22F4",isinsv:"\u22F3",isinv:"\u2208",it:"\u2062",Itilde:"\u0128",itilde:"\u0129",Iukcy:"\u0406",iukcy:"\u0456",Iuml:"\xCF",iuml:"\xEF",Jcirc:"\u0134",jcirc:"\u0135",Jcy:"\u0419",jcy:"\u0439",Jfr:"\u{1D50D}",jfr:"\u{1D527}",jmath:"\u0237",Jopf:"\u{1D541}",jopf:"\u{1D55B}",Jscr:"\u{1D4A5}",jscr:"\u{1D4BF}",Jsercy:"\u0408",jsercy:"\u0458",Jukcy:"\u0404",jukcy:"\u0454",Kappa:"\u039A",kappa:"\u03BA",kappav:"\u03F0",Kcedil:"\u0136",kcedil:"\u0137",Kcy:"\u041A",kcy:"\u043A",Kfr:"\u{1D50E}",kfr:"\u{1D528}",kgreen:"\u0138",KHcy:"\u0425",khcy:"\u0445",KJcy:"\u040C",kjcy:"\u045C",Kopf:"\u{1D542}",kopf:"\u{1D55C}",Kscr:"\u{1D4A6}",kscr:"\u{1D4C0}",lAarr:"\u21DA",Lacute:"\u0139",lacute:"\u013A",laemptyv:"\u29B4",lagran:"\u2112",Lambda:"\u039B",lambda:"\u03BB",Lang:"\u27EA",lang:"\u27E8",langd:"\u2991",langle:"\u27E8",lap:"\u2A85",Laplacetrf:"\u2112",laquo:"\xAB",Larr:"\u219E",lArr:"\u21D0",larr:"\u2190",larrb:"\u21E4",larrbfs:"\u291F",larrfs:"\u291D",larrhk:"\u21A9",larrlp:"\u21AB",larrpl:"\u2939",larrsim:"\u2973",larrtl:"\u21A2",lat:"\u2AAB",lAtail:"\u291B",latail:"\u2919",late:"\u2AAD",lates:"\u2AAD\uFE00",lBarr:"\u290E",lbarr:"\u290C",lbbrk:"\u2772",lbrace:"{",lbrack:"[",lbrke:"\u298B",lbrksld:"\u298F",lbrkslu:"\u298D",Lcaron:"\u013D",lcaron:"\u013E",Lcedil:"\u013B",lcedil:"\u013C",lceil:"\u2308",lcub:"{",Lcy:"\u041B",lcy:"\u043B",ldca:"\u2936",ldquo:"\u201C",ldquor:"\u201E",ldrdhar:"\u2967",ldrushar:"\u294B",ldsh:"\u21B2",lE:"\u2266",le:"\u2264",LeftAngleBracket:"\u27E8",LeftArrow:"\u2190",Leftarrow:"\u21D0",leftarrow:"\u2190",LeftArrowBar:"\u21E4",LeftArrowRightArrow:"\u21C6",leftarrowtail:"\u21A2",LeftCeiling:"\u2308",LeftDoubleBracket:"\u27E6",LeftDownTeeVector:"\u2961",LeftDownVector:"\u21C3",LeftDownVectorBar:"\u2959",LeftFloor:"\u230A",leftharpoondown:"\u21BD",leftharpoonup:"\u21BC",leftleftarrows:"\u21C7",LeftRightArrow:"\u2194",Leftrightarrow:"\u21D4",leftrightarrow:"\u2194",leftrightarrows:"\u21C6",leftrightharpoons:"\u21CB",leftrightsquigarrow:"\u21AD",LeftRightVector:"\u294E",LeftTee:"\u22A3",LeftTeeArrow:"\u21A4",LeftTeeVector:"\u295A",leftthreetimes:"\u22CB",LeftTriangle:"\u22B2",LeftTriangleBar:"\u29CF",LeftTriangleEqual:"\u22B4",LeftUpDownVector:"\u2951",LeftUpTeeVector:"\u2960",LeftUpVector:"\u21BF",LeftUpVectorBar:"\u2958",LeftVector:"\u21BC",LeftVectorBar:"\u2952",lEg:"\u2A8B",leg:"\u22DA",leq:"\u2264",leqq:"\u2266",leqslant:"\u2A7D",les:"\u2A7D",lescc:"\u2AA8",lesdot:"\u2A7F",lesdoto:"\u2A81",lesdotor:"\u2A83",lesg:"\u22DA\uFE00",lesges:"\u2A93",lessapprox:"\u2A85",lessdot:"\u22D6",lesseqgtr:"\u22DA",lesseqqgtr:"\u2A8B",LessEqualGreater:"\u22DA",LessFullEqual:"\u2266",LessGreater:"\u2276",lessgtr:"\u2276",LessLess:"\u2AA1",lesssim:"\u2272",LessSlantEqual:"\u2A7D",LessTilde:"\u2272",lfisht:"\u297C",lfloor:"\u230A",Lfr:"\u{1D50F}",lfr:"\u{1D529}",lg:"\u2276",lgE:"\u2A91",lHar:"\u2962",lhard:"\u21BD",lharu:"\u21BC",lharul:"\u296A",lhblk:"\u2584",LJcy:"\u0409",ljcy:"\u0459",Ll:"\u22D8",ll:"\u226A",llarr:"\u21C7",llcorner:"\u231E",Lleftarrow:"\u21DA",llhard:"\u296B",lltri:"\u25FA",Lmidot:"\u013F",lmidot:"\u0140",lmoust:"\u23B0",lmoustache:"\u23B0",lnap:"\u2A89",lnapprox:"\u2A89",lnE:"\u2268",lne:"\u2A87",lneq:"\u2A87",lneqq:"\u2268",lnsim:"\u22E6",loang:"\u27EC",loarr:"\u21FD",lobrk:"\u27E6",LongLeftArrow:"\u27F5",Longleftarrow:"\u27F8",longleftarrow:"\u27F5",LongLeftRightArrow:"\u27F7",Longleftrightarrow:"\u27FA",longleftrightarrow:"\u27F7",longmapsto:"\u27FC",LongRightArrow:"\u27F6",Longrightarrow:"\u27F9",longrightarrow:"\u27F6",looparrowleft:"\u21AB",looparrowright:"\u21AC",lopar:"\u2985",Lopf:"\u{1D543}",lopf:"\u{1D55D}",loplus:"\u2A2D",lotimes:"\u2A34",lowast:"\u2217",lowbar:"_",LowerLeftArrow:"\u2199",LowerRightArrow:"\u2198",loz:"\u25CA",lozenge:"\u25CA",lozf:"\u29EB",lpar:"(",lparlt:"\u2993",lrarr:"\u21C6",lrcorner:"\u231F",lrhar:"\u21CB",lrhard:"\u296D",lrm:"\u200E",lrtri:"\u22BF",lsaquo:"\u2039",Lscr:"\u2112",lscr:"\u{1D4C1}",Lsh:"\u21B0",lsh:"\u21B0",lsim:"\u2272",lsime:"\u2A8D",lsimg:"\u2A8F",lsqb:"[",lsquo:"\u2018",lsquor:"\u201A",Lstrok:"\u0141",lstrok:"\u0142",Lt:"\u226A",LT:"<",lt:"<",ltcc:"\u2AA6",ltcir:"\u2A79",ltdot:"\u22D6",lthree:"\u22CB",ltimes:"\u22C9",ltlarr:"\u2976",ltquest:"\u2A7B",ltri:"\u25C3",ltrie:"\u22B4",ltrif:"\u25C2",ltrPar:"\u2996",lurdshar:"\u294A",luruhar:"\u2966",lvertneqq:"\u2268\uFE00",lvnE:"\u2268\uFE00",macr:"\xAF",male:"\u2642",malt:"\u2720",maltese:"\u2720",Map:"\u2905",map:"\u21A6",mapsto:"\u21A6",mapstodown:"\u21A7",mapstoleft:"\u21A4",mapstoup:"\u21A5",marker:"\u25AE",mcomma:"\u2A29",Mcy:"\u041C",mcy:"\u043C",mdash:"\u2014",mDDot:"\u223A",measuredangle:"\u2221",MediumSpace:"\u205F",Mellintrf:"\u2133",Mfr:"\u{1D510}",mfr:"\u{1D52A}",mho:"\u2127",micro:"\xB5",mid:"\u2223",midast:"*",midcir:"\u2AF0",middot:"\xB7",minus:"\u2212",minusb:"\u229F",minusd:"\u2238",minusdu:"\u2A2A",MinusPlus:"\u2213",mlcp:"\u2ADB",mldr:"\u2026",mnplus:"\u2213",models:"\u22A7",Mopf:"\u{1D544}",mopf:"\u{1D55E}",mp:"\u2213",Mscr:"\u2133",mscr:"\u{1D4C2}",mstpos:"\u223E",Mu:"\u039C",mu:"\u03BC",multimap:"\u22B8",mumap:"\u22B8",nabla:"\u2207",Nacute:"\u0143",nacute:"\u0144",nang:"\u2220\u20D2",nap:"\u2249",napE:"\u2A70\u0338",napid:"\u224B\u0338",napos:"\u0149",napprox:"\u2249",natur:"\u266E",natural:"\u266E",naturals:"\u2115",nbsp:"\xA0",nbump:"\u224E\u0338",nbumpe:"\u224F\u0338",ncap:"\u2A43",Ncaron:"\u0147",ncaron:"\u0148",Ncedil:"\u0145",ncedil:"\u0146",ncong:"\u2247",ncongdot:"\u2A6D\u0338",ncup:"\u2A42",Ncy:"\u041D",ncy:"\u043D",ndash:"\u2013",ne:"\u2260",nearhk:"\u2924",neArr:"\u21D7",nearr:"\u2197",nearrow:"\u2197",nedot:"\u2250\u0338",NegativeMediumSpace:"\u200B",NegativeThickSpace:"\u200B",NegativeThinSpace:"\u200B",NegativeVeryThinSpace:"\u200B",nequiv:"\u2262",nesear:"\u2928",nesim:"\u2242\u0338",NestedGreaterGreater:"\u226B",NestedLessLess:"\u226A",NewLine:`
`,nexist:"\u2204",nexists:"\u2204",Nfr:"\u{1D511}",nfr:"\u{1D52B}",ngE:"\u2267\u0338",nge:"\u2271",ngeq:"\u2271",ngeqq:"\u2267\u0338",ngeqslant:"\u2A7E\u0338",nges:"\u2A7E\u0338",nGg:"\u22D9\u0338",ngsim:"\u2275",nGt:"\u226B\u20D2",ngt:"\u226F",ngtr:"\u226F",nGtv:"\u226B\u0338",nhArr:"\u21CE",nharr:"\u21AE",nhpar:"\u2AF2",ni:"\u220B",nis:"\u22FC",nisd:"\u22FA",niv:"\u220B",NJcy:"\u040A",njcy:"\u045A",nlArr:"\u21CD",nlarr:"\u219A",nldr:"\u2025",nlE:"\u2266\u0338",nle:"\u2270",nLeftarrow:"\u21CD",nleftarrow:"\u219A",nLeftrightarrow:"\u21CE",nleftrightarrow:"\u21AE",nleq:"\u2270",nleqq:"\u2266\u0338",nleqslant:"\u2A7D\u0338",nles:"\u2A7D\u0338",nless:"\u226E",nLl:"\u22D8\u0338",nlsim:"\u2274",nLt:"\u226A\u20D2",nlt:"\u226E",nltri:"\u22EA",nltrie:"\u22EC",nLtv:"\u226A\u0338",nmid:"\u2224",NoBreak:"\u2060",NonBreakingSpace:"\xA0",Nopf:"\u2115",nopf:"\u{1D55F}",Not:"\u2AEC",not:"\xAC",NotCongruent:"\u2262",NotCupCap:"\u226D",NotDoubleVerticalBar:"\u2226",NotElement:"\u2209",NotEqual:"\u2260",NotEqualTilde:"\u2242\u0338",NotExists:"\u2204",NotGreater:"\u226F",NotGreaterEqual:"\u2271",NotGreaterFullEqual:"\u2267\u0338",NotGreaterGreater:"\u226B\u0338",NotGreaterLess:"\u2279",NotGreaterSlantEqual:"\u2A7E\u0338",NotGreaterTilde:"\u2275",NotHumpDownHump:"\u224E\u0338",NotHumpEqual:"\u224F\u0338",notin:"\u2209",notindot:"\u22F5\u0338",notinE:"\u22F9\u0338",notinva:"\u2209",notinvb:"\u22F7",notinvc:"\u22F6",NotLeftTriangle:"\u22EA",NotLeftTriangleBar:"\u29CF\u0338",NotLeftTriangleEqual:"\u22EC",NotLess:"\u226E",NotLessEqual:"\u2270",NotLessGreater:"\u2278",NotLessLess:"\u226A\u0338",NotLessSlantEqual:"\u2A7D\u0338",NotLessTilde:"\u2274",NotNestedGreaterGreater:"\u2AA2\u0338",NotNestedLessLess:"\u2AA1\u0338",notni:"\u220C",notniva:"\u220C",notnivb:"\u22FE",notnivc:"\u22FD",NotPrecedes:"\u2280",NotPrecedesEqual:"\u2AAF\u0338",NotPrecedesSlantEqual:"\u22E0",NotReverseElement:"\u220C",NotRightTriangle:"\u22EB",NotRightTriangleBar:"\u29D0\u0338",NotRightTriangleEqual:"\u22ED",NotSquareSubset:"\u228F\u0338",NotSquareSubsetEqual:"\u22E2",NotSquareSuperset:"\u2290\u0338",NotSquareSupersetEqual:"\u22E3",NotSubset:"\u2282\u20D2",NotSubsetEqual:"\u2288",NotSucceeds:"\u2281",NotSucceedsEqual:"\u2AB0\u0338",NotSucceedsSlantEqual:"\u22E1",NotSucceedsTilde:"\u227F\u0338",NotSuperset:"\u2283\u20D2",NotSupersetEqual:"\u2289",NotTilde:"\u2241",NotTildeEqual:"\u2244",NotTildeFullEqual:"\u2247",NotTildeTilde:"\u2249",NotVerticalBar:"\u2224",npar:"\u2226",nparallel:"\u2226",nparsl:"\u2AFD\u20E5",npart:"\u2202\u0338",npolint:"\u2A14",npr:"\u2280",nprcue:"\u22E0",npre:"\u2AAF\u0338",nprec:"\u2280",npreceq:"\u2AAF\u0338",nrArr:"\u21CF",nrarr:"\u219B",nrarrc:"\u2933\u0338",nrarrw:"\u219D\u0338",nRightarrow:"\u21CF",nrightarrow:"\u219B",nrtri:"\u22EB",nrtrie:"\u22ED",nsc:"\u2281",nsccue:"\u22E1",nsce:"\u2AB0\u0338",Nscr:"\u{1D4A9}",nscr:"\u{1D4C3}",nshortmid:"\u2224",nshortparallel:"\u2226",nsim:"\u2241",nsime:"\u2244",nsimeq:"\u2244",nsmid:"\u2224",nspar:"\u2226",nsqsube:"\u22E2",nsqsupe:"\u22E3",nsub:"\u2284",nsubE:"\u2AC5\u0338",nsube:"\u2288",nsubset:"\u2282\u20D2",nsubseteq:"\u2288",nsubseteqq:"\u2AC5\u0338",nsucc:"\u2281",nsucceq:"\u2AB0\u0338",nsup:"\u2285",nsupE:"\u2AC6\u0338",nsupe:"\u2289",nsupset:"\u2283\u20D2",nsupseteq:"\u2289",nsupseteqq:"\u2AC6\u0338",ntgl:"\u2279",Ntilde:"\xD1",ntilde:"\xF1",ntlg:"\u2278",ntriangleleft:"\u22EA",ntrianglelefteq:"\u22EC",ntriangleright:"\u22EB",ntrianglerighteq:"\u22ED",Nu:"\u039D",nu:"\u03BD",num:"#",numero:"\u2116",numsp:"\u2007",nvap:"\u224D\u20D2",nVDash:"\u22AF",nVdash:"\u22AE",nvDash:"\u22AD",nvdash:"\u22AC",nvge:"\u2265\u20D2",nvgt:">\u20D2",nvHarr:"\u2904",nvinfin:"\u29DE",nvlArr:"\u2902",nvle:"\u2264\u20D2",nvlt:"<\u20D2",nvltrie:"\u22B4\u20D2",nvrArr:"\u2903",nvrtrie:"\u22B5\u20D2",nvsim:"\u223C\u20D2",nwarhk:"\u2923",nwArr:"\u21D6",nwarr:"\u2196",nwarrow:"\u2196",nwnear:"\u2927",Oacute:"\xD3",oacute:"\xF3",oast:"\u229B",ocir:"\u229A",Ocirc:"\xD4",ocirc:"\xF4",Ocy:"\u041E",ocy:"\u043E",odash:"\u229D",Odblac:"\u0150",odblac:"\u0151",odiv:"\u2A38",odot:"\u2299",odsold:"\u29BC",OElig:"\u0152",oelig:"\u0153",ofcir:"\u29BF",Ofr:"\u{1D512}",ofr:"\u{1D52C}",ogon:"\u02DB",Ograve:"\xD2",ograve:"\xF2",ogt:"\u29C1",ohbar:"\u29B5",ohm:"\u03A9",oint:"\u222E",olarr:"\u21BA",olcir:"\u29BE",olcross:"\u29BB",oline:"\u203E",olt:"\u29C0",Omacr:"\u014C",omacr:"\u014D",Omega:"\u03A9",omega:"\u03C9",Omicron:"\u039F",omicron:"\u03BF",omid:"\u29B6",ominus:"\u2296",Oopf:"\u{1D546}",oopf:"\u{1D560}",opar:"\u29B7",OpenCurlyDoubleQuote:"\u201C",OpenCurlyQuote:"\u2018",operp:"\u29B9",oplus:"\u2295",Or:"\u2A54",or:"\u2228",orarr:"\u21BB",ord:"\u2A5D",order:"\u2134",orderof:"\u2134",ordf:"\xAA",ordm:"\xBA",origof:"\u22B6",oror:"\u2A56",orslope:"\u2A57",orv:"\u2A5B",oS:"\u24C8",Oscr:"\u{1D4AA}",oscr:"\u2134",Oslash:"\xD8",oslash:"\xF8",osol:"\u2298",Otilde:"\xD5",otilde:"\xF5",Otimes:"\u2A37",otimes:"\u2297",otimesas:"\u2A36",Ouml:"\xD6",ouml:"\xF6",ovbar:"\u233D",OverBar:"\u203E",OverBrace:"\u23DE",OverBracket:"\u23B4",OverParenthesis:"\u23DC",par:"\u2225",para:"\xB6",parallel:"\u2225",parsim:"\u2AF3",parsl:"\u2AFD",part:"\u2202",PartialD:"\u2202",Pcy:"\u041F",pcy:"\u043F",percnt:"%",period:".",permil:"\u2030",perp:"\u22A5",pertenk:"\u2031",Pfr:"\u{1D513}",pfr:"\u{1D52D}",Phi:"\u03A6",phi:"\u03C6",phiv:"\u03D5",phmmat:"\u2133",phone:"\u260E",Pi:"\u03A0",pi:"\u03C0",pitchfork:"\u22D4",piv:"\u03D6",planck:"\u210F",planckh:"\u210E",plankv:"\u210F",plus:"+",plusacir:"\u2A23",plusb:"\u229E",pluscir:"\u2A22",plusdo:"\u2214",plusdu:"\u2A25",pluse:"\u2A72",PlusMinus:"\xB1",plusmn:"\xB1",plussim:"\u2A26",plustwo:"\u2A27",pm:"\xB1",Poincareplane:"\u210C",pointint:"\u2A15",Popf:"\u2119",popf:"\u{1D561}",pound:"\xA3",Pr:"\u2ABB",pr:"\u227A",prap:"\u2AB7",prcue:"\u227C",prE:"\u2AB3",pre:"\u2AAF",prec:"\u227A",precapprox:"\u2AB7",preccurlyeq:"\u227C",Precedes:"\u227A",PrecedesEqual:"\u2AAF",PrecedesSlantEqual:"\u227C",PrecedesTilde:"\u227E",preceq:"\u2AAF",precnapprox:"\u2AB9",precneqq:"\u2AB5",precnsim:"\u22E8",precsim:"\u227E",Prime:"\u2033",prime:"\u2032",primes:"\u2119",prnap:"\u2AB9",prnE:"\u2AB5",prnsim:"\u22E8",prod:"\u220F",Product:"\u220F",profalar:"\u232E",profline:"\u2312",profsurf:"\u2313",prop:"\u221D",Proportion:"\u2237",Proportional:"\u221D",propto:"\u221D",prsim:"\u227E",prurel:"\u22B0",Pscr:"\u{1D4AB}",pscr:"\u{1D4C5}",Psi:"\u03A8",psi:"\u03C8",puncsp:"\u2008",Qfr:"\u{1D514}",qfr:"\u{1D52E}",qint:"\u2A0C",Qopf:"\u211A",qopf:"\u{1D562}",qprime:"\u2057",Qscr:"\u{1D4AC}",qscr:"\u{1D4C6}",quaternions:"\u210D",quatint:"\u2A16",quest:"?",questeq:"\u225F",QUOT:'"',quot:'"',rAarr:"\u21DB",race:"\u223D\u0331",Racute:"\u0154",racute:"\u0155",radic:"\u221A",raemptyv:"\u29B3",Rang:"\u27EB",rang:"\u27E9",rangd:"\u2992",range:"\u29A5",rangle:"\u27E9",raquo:"\xBB",Rarr:"\u21A0",rArr:"\u21D2",rarr:"\u2192",rarrap:"\u2975",rarrb:"\u21E5",rarrbfs:"\u2920",rarrc:"\u2933",rarrfs:"\u291E",rarrhk:"\u21AA",rarrlp:"\u21AC",rarrpl:"\u2945",rarrsim:"\u2974",Rarrtl:"\u2916",rarrtl:"\u21A3",rarrw:"\u219D",rAtail:"\u291C",ratail:"\u291A",ratio:"\u2236",rationals:"\u211A",RBarr:"\u2910",rBarr:"\u290F",rbarr:"\u290D",rbbrk:"\u2773",rbrace:"}",rbrack:"]",rbrke:"\u298C",rbrksld:"\u298E",rbrkslu:"\u2990",Rcaron:"\u0158",rcaron:"\u0159",Rcedil:"\u0156",rcedil:"\u0157",rceil:"\u2309",rcub:"}",Rcy:"\u0420",rcy:"\u0440",rdca:"\u2937",rdldhar:"\u2969",rdquo:"\u201D",rdquor:"\u201D",rdsh:"\u21B3",Re:"\u211C",real:"\u211C",realine:"\u211B",realpart:"\u211C",reals:"\u211D",rect:"\u25AD",REG:"\xAE",reg:"\xAE",ReverseElement:"\u220B",ReverseEquilibrium:"\u21CB",ReverseUpEquilibrium:"\u296F",rfisht:"\u297D",rfloor:"\u230B",Rfr:"\u211C",rfr:"\u{1D52F}",rHar:"\u2964",rhard:"\u21C1",rharu:"\u21C0",rharul:"\u296C",Rho:"\u03A1",rho:"\u03C1",rhov:"\u03F1",RightAngleBracket:"\u27E9",RightArrow:"\u2192",Rightarrow:"\u21D2",rightarrow:"\u2192",RightArrowBar:"\u21E5",RightArrowLeftArrow:"\u21C4",rightarrowtail:"\u21A3",RightCeiling:"\u2309",RightDoubleBracket:"\u27E7",RightDownTeeVector:"\u295D",RightDownVector:"\u21C2",RightDownVectorBar:"\u2955",RightFloor:"\u230B",rightharpoondown:"\u21C1",rightharpoonup:"\u21C0",rightleftarrows:"\u21C4",rightleftharpoons:"\u21CC",rightrightarrows:"\u21C9",rightsquigarrow:"\u219D",RightTee:"\u22A2",RightTeeArrow:"\u21A6",RightTeeVector:"\u295B",rightthreetimes:"\u22CC",RightTriangle:"\u22B3",RightTriangleBar:"\u29D0",RightTriangleEqual:"\u22B5",RightUpDownVector:"\u294F",RightUpTeeVector:"\u295C",RightUpVector:"\u21BE",RightUpVectorBar:"\u2954",RightVector:"\u21C0",RightVectorBar:"\u2953",ring:"\u02DA",risingdotseq:"\u2253",rlarr:"\u21C4",rlhar:"\u21CC",rlm:"\u200F",rmoust:"\u23B1",rmoustache:"\u23B1",rnmid:"\u2AEE",roang:"\u27ED",roarr:"\u21FE",robrk:"\u27E7",ropar:"\u2986",Ropf:"\u211D",ropf:"\u{1D563}",roplus:"\u2A2E",rotimes:"\u2A35",RoundImplies:"\u2970",rpar:")",rpargt:"\u2994",rppolint:"\u2A12",rrarr:"\u21C9",Rrightarrow:"\u21DB",rsaquo:"\u203A",Rscr:"\u211B",rscr:"\u{1D4C7}",Rsh:"\u21B1",rsh:"\u21B1",rsqb:"]",rsquo:"\u2019",rsquor:"\u2019",rthree:"\u22CC",rtimes:"\u22CA",rtri:"\u25B9",rtrie:"\u22B5",rtrif:"\u25B8",rtriltri:"\u29CE",RuleDelayed:"\u29F4",ruluhar:"\u2968",rx:"\u211E",Sacute:"\u015A",sacute:"\u015B",sbquo:"\u201A",Sc:"\u2ABC",sc:"\u227B",scap:"\u2AB8",Scaron:"\u0160",scaron:"\u0161",sccue:"\u227D",scE:"\u2AB4",sce:"\u2AB0",Scedil:"\u015E",scedil:"\u015F",Scirc:"\u015C",scirc:"\u015D",scnap:"\u2ABA",scnE:"\u2AB6",scnsim:"\u22E9",scpolint:"\u2A13",scsim:"\u227F",Scy:"\u0421",scy:"\u0441",sdot:"\u22C5",sdotb:"\u22A1",sdote:"\u2A66",searhk:"\u2925",seArr:"\u21D8",searr:"\u2198",searrow:"\u2198",sect:"\xA7",semi:";",seswar:"\u2929",setminus:"\u2216",setmn:"\u2216",sext:"\u2736",Sfr:"\u{1D516}",sfr:"\u{1D530}",sfrown:"\u2322",sharp:"\u266F",SHCHcy:"\u0429",shchcy:"\u0449",SHcy:"\u0428",shcy:"\u0448",ShortDownArrow:"\u2193",ShortLeftArrow:"\u2190",shortmid:"\u2223",shortparallel:"\u2225",ShortRightArrow:"\u2192",ShortUpArrow:"\u2191",shy:"\xAD",Sigma:"\u03A3",sigma:"\u03C3",sigmaf:"\u03C2",sigmav:"\u03C2",sim:"\u223C",simdot:"\u2A6A",sime:"\u2243",simeq:"\u2243",simg:"\u2A9E",simgE:"\u2AA0",siml:"\u2A9D",simlE:"\u2A9F",simne:"\u2246",simplus:"\u2A24",simrarr:"\u2972",slarr:"\u2190",SmallCircle:"\u2218",smallsetminus:"\u2216",smashp:"\u2A33",smeparsl:"\u29E4",smid:"\u2223",smile:"\u2323",smt:"\u2AAA",smte:"\u2AAC",smtes:"\u2AAC\uFE00",SOFTcy:"\u042C",softcy:"\u044C",sol:"/",solb:"\u29C4",solbar:"\u233F",Sopf:"\u{1D54A}",sopf:"\u{1D564}",spades:"\u2660",spadesuit:"\u2660",spar:"\u2225",sqcap:"\u2293",sqcaps:"\u2293\uFE00",sqcup:"\u2294",sqcups:"\u2294\uFE00",Sqrt:"\u221A",sqsub:"\u228F",sqsube:"\u2291",sqsubset:"\u228F",sqsubseteq:"\u2291",sqsup:"\u2290",sqsupe:"\u2292",sqsupset:"\u2290",sqsupseteq:"\u2292",squ:"\u25A1",Square:"\u25A1",square:"\u25A1",SquareIntersection:"\u2293",SquareSubset:"\u228F",SquareSubsetEqual:"\u2291",SquareSuperset:"\u2290",SquareSupersetEqual:"\u2292",SquareUnion:"\u2294",squarf:"\u25AA",squf:"\u25AA",srarr:"\u2192",Sscr:"\u{1D4AE}",sscr:"\u{1D4C8}",ssetmn:"\u2216",ssmile:"\u2323",sstarf:"\u22C6",Star:"\u22C6",star:"\u2606",starf:"\u2605",straightepsilon:"\u03F5",straightphi:"\u03D5",strns:"\xAF",Sub:"\u22D0",sub:"\u2282",subdot:"\u2ABD",subE:"\u2AC5",sube:"\u2286",subedot:"\u2AC3",submult:"\u2AC1",subnE:"\u2ACB",subne:"\u228A",subplus:"\u2ABF",subrarr:"\u2979",Subset:"\u22D0",subset:"\u2282",subseteq:"\u2286",subseteqq:"\u2AC5",SubsetEqual:"\u2286",subsetneq:"\u228A",subsetneqq:"\u2ACB",subsim:"\u2AC7",subsub:"\u2AD5",subsup:"\u2AD3",succ:"\u227B",succapprox:"\u2AB8",succcurlyeq:"\u227D",Succeeds:"\u227B",SucceedsEqual:"\u2AB0",SucceedsSlantEqual:"\u227D",SucceedsTilde:"\u227F",succeq:"\u2AB0",succnapprox:"\u2ABA",succneqq:"\u2AB6",succnsim:"\u22E9",succsim:"\u227F",SuchThat:"\u220B",Sum:"\u2211",sum:"\u2211",sung:"\u266A",Sup:"\u22D1",sup:"\u2283",sup1:"\xB9",sup2:"\xB2",sup3:"\xB3",supdot:"\u2ABE",supdsub:"\u2AD8",supE:"\u2AC6",supe:"\u2287",supedot:"\u2AC4",Superset:"\u2283",SupersetEqual:"\u2287",suphsol:"\u27C9",suphsub:"\u2AD7",suplarr:"\u297B",supmult:"\u2AC2",supnE:"\u2ACC",supne:"\u228B",supplus:"\u2AC0",Supset:"\u22D1",supset:"\u2283",supseteq:"\u2287",supseteqq:"\u2AC6",supsetneq:"\u228B",supsetneqq:"\u2ACC",supsim:"\u2AC8",supsub:"\u2AD4",supsup:"\u2AD6",swarhk:"\u2926",swArr:"\u21D9",swarr:"\u2199",swarrow:"\u2199",swnwar:"\u292A",szlig:"\xDF",Tab:"	",target:"\u2316",Tau:"\u03A4",tau:"\u03C4",tbrk:"\u23B4",Tcaron:"\u0164",tcaron:"\u0165",Tcedil:"\u0162",tcedil:"\u0163",Tcy:"\u0422",tcy:"\u0442",tdot:"\u20DB",telrec:"\u2315",Tfr:"\u{1D517}",tfr:"\u{1D531}",there4:"\u2234",Therefore:"\u2234",therefore:"\u2234",Theta:"\u0398",theta:"\u03B8",thetasym:"\u03D1",thetav:"\u03D1",thickapprox:"\u2248",thicksim:"\u223C",ThickSpace:"\u205F\u200A",thinsp:"\u2009",ThinSpace:"\u2009",thkap:"\u2248",thksim:"\u223C",THORN:"\xDE",thorn:"\xFE",Tilde:"\u223C",tilde:"\u02DC",TildeEqual:"\u2243",TildeFullEqual:"\u2245",TildeTilde:"\u2248",times:"\xD7",timesb:"\u22A0",timesbar:"\u2A31",timesd:"\u2A30",tint:"\u222D",toea:"\u2928",top:"\u22A4",topbot:"\u2336",topcir:"\u2AF1",Topf:"\u{1D54B}",topf:"\u{1D565}",topfork:"\u2ADA",tosa:"\u2929",tprime:"\u2034",TRADE:"\u2122",trade:"\u2122",triangle:"\u25B5",triangledown:"\u25BF",triangleleft:"\u25C3",trianglelefteq:"\u22B4",triangleq:"\u225C",triangleright:"\u25B9",trianglerighteq:"\u22B5",tridot:"\u25EC",trie:"\u225C",triminus:"\u2A3A",TripleDot:"\u20DB",triplus:"\u2A39",trisb:"\u29CD",tritime:"\u2A3B",trpezium:"\u23E2",Tscr:"\u{1D4AF}",tscr:"\u{1D4C9}",TScy:"\u0426",tscy:"\u0446",TSHcy:"\u040B",tshcy:"\u045B",Tstrok:"\u0166",tstrok:"\u0167",twixt:"\u226C",twoheadleftarrow:"\u219E",twoheadrightarrow:"\u21A0",Uacute:"\xDA",uacute:"\xFA",Uarr:"\u219F",uArr:"\u21D1",uarr:"\u2191",Uarrocir:"\u2949",Ubrcy:"\u040E",ubrcy:"\u045E",Ubreve:"\u016C",ubreve:"\u016D",Ucirc:"\xDB",ucirc:"\xFB",Ucy:"\u0423",ucy:"\u0443",udarr:"\u21C5",Udblac:"\u0170",udblac:"\u0171",udhar:"\u296E",ufisht:"\u297E",Ufr:"\u{1D518}",ufr:"\u{1D532}",Ugrave:"\xD9",ugrave:"\xF9",uHar:"\u2963",uharl:"\u21BF",uharr:"\u21BE",uhblk:"\u2580",ulcorn:"\u231C",ulcorner:"\u231C",ulcrop:"\u230F",ultri:"\u25F8",Umacr:"\u016A",umacr:"\u016B",uml:"\xA8",UnderBar:"_",UnderBrace:"\u23DF",UnderBracket:"\u23B5",UnderParenthesis:"\u23DD",Union:"\u22C3",UnionPlus:"\u228E",Uogon:"\u0172",uogon:"\u0173",Uopf:"\u{1D54C}",uopf:"\u{1D566}",UpArrow:"\u2191",Uparrow:"\u21D1",uparrow:"\u2191",UpArrowBar:"\u2912",UpArrowDownArrow:"\u21C5",UpDownArrow:"\u2195",Updownarrow:"\u21D5",updownarrow:"\u2195",UpEquilibrium:"\u296E",upharpoonleft:"\u21BF",upharpoonright:"\u21BE",uplus:"\u228E",UpperLeftArrow:"\u2196",UpperRightArrow:"\u2197",Upsi:"\u03D2",upsi:"\u03C5",upsih:"\u03D2",Upsilon:"\u03A5",upsilon:"\u03C5",UpTee:"\u22A5",UpTeeArrow:"\u21A5",upuparrows:"\u21C8",urcorn:"\u231D",urcorner:"\u231D",urcrop:"\u230E",Uring:"\u016E",uring:"\u016F",urtri:"\u25F9",Uscr:"\u{1D4B0}",uscr:"\u{1D4CA}",utdot:"\u22F0",Utilde:"\u0168",utilde:"\u0169",utri:"\u25B5",utrif:"\u25B4",uuarr:"\u21C8",Uuml:"\xDC",uuml:"\xFC",uwangle:"\u29A7",vangrt:"\u299C",varepsilon:"\u03F5",varkappa:"\u03F0",varnothing:"\u2205",varphi:"\u03D5",varpi:"\u03D6",varpropto:"\u221D",vArr:"\u21D5",varr:"\u2195",varrho:"\u03F1",varsigma:"\u03C2",varsubsetneq:"\u228A\uFE00",varsubsetneqq:"\u2ACB\uFE00",varsupsetneq:"\u228B\uFE00",varsupsetneqq:"\u2ACC\uFE00",vartheta:"\u03D1",vartriangleleft:"\u22B2",vartriangleright:"\u22B3",Vbar:"\u2AEB",vBar:"\u2AE8",vBarv:"\u2AE9",Vcy:"\u0412",vcy:"\u0432",VDash:"\u22AB",Vdash:"\u22A9",vDash:"\u22A8",vdash:"\u22A2",Vdashl:"\u2AE6",Vee:"\u22C1",vee:"\u2228",veebar:"\u22BB",veeeq:"\u225A",vellip:"\u22EE",Verbar:"\u2016",verbar:"|",Vert:"\u2016",vert:"|",VerticalBar:"\u2223",VerticalLine:"|",VerticalSeparator:"\u2758",VerticalTilde:"\u2240",VeryThinSpace:"\u200A",Vfr:"\u{1D519}",vfr:"\u{1D533}",vltri:"\u22B2",vnsub:"\u2282\u20D2",vnsup:"\u2283\u20D2",Vopf:"\u{1D54D}",vopf:"\u{1D567}",vprop:"\u221D",vrtri:"\u22B3",Vscr:"\u{1D4B1}",vscr:"\u{1D4CB}",vsubnE:"\u2ACB\uFE00",vsubne:"\u228A\uFE00",vsupnE:"\u2ACC\uFE00",vsupne:"\u228B\uFE00",Vvdash:"\u22AA",vzigzag:"\u299A",Wcirc:"\u0174",wcirc:"\u0175",wedbar:"\u2A5F",Wedge:"\u22C0",wedge:"\u2227",wedgeq:"\u2259",weierp:"\u2118",Wfr:"\u{1D51A}",wfr:"\u{1D534}",Wopf:"\u{1D54E}",wopf:"\u{1D568}",wp:"\u2118",wr:"\u2240",wreath:"\u2240",Wscr:"\u{1D4B2}",wscr:"\u{1D4CC}",xcap:"\u22C2",xcirc:"\u25EF",xcup:"\u22C3",xdtri:"\u25BD",Xfr:"\u{1D51B}",xfr:"\u{1D535}",xhArr:"\u27FA",xharr:"\u27F7",Xi:"\u039E",xi:"\u03BE",xlArr:"\u27F8",xlarr:"\u27F5",xmap:"\u27FC",xnis:"\u22FB",xodot:"\u2A00",Xopf:"\u{1D54F}",xopf:"\u{1D569}",xoplus:"\u2A01",xotime:"\u2A02",xrArr:"\u27F9",xrarr:"\u27F6",Xscr:"\u{1D4B3}",xscr:"\u{1D4CD}",xsqcup:"\u2A06",xuplus:"\u2A04",xutri:"\u25B3",xvee:"\u22C1",xwedge:"\u22C0",Yacute:"\xDD",yacute:"\xFD",YAcy:"\u042F",yacy:"\u044F",Ycirc:"\u0176",ycirc:"\u0177",Ycy:"\u042B",ycy:"\u044B",yen:"\xA5",Yfr:"\u{1D51C}",yfr:"\u{1D536}",YIcy:"\u0407",yicy:"\u0457",Yopf:"\u{1D550}",yopf:"\u{1D56A}",Yscr:"\u{1D4B4}",yscr:"\u{1D4CE}",YUcy:"\u042E",yucy:"\u044E",Yuml:"\u0178",yuml:"\xFF",Zacute:"\u0179",zacute:"\u017A",Zcaron:"\u017D",zcaron:"\u017E",Zcy:"\u0417",zcy:"\u0437",Zdot:"\u017B",zdot:"\u017C",zeetrf:"\u2128",ZeroWidthSpace:"\u200B",Zeta:"\u0396",zeta:"\u03B6",Zfr:"\u2128",zfr:"\u{1D537}",ZHcy:"\u0416",zhcy:"\u0436",zigrarr:"\u21DD",Zopf:"\u2124",zopf:"\u{1D56B}",Zscr:"\u{1D4B5}",zscr:"\u{1D4CF}",zwj:"\u200D",zwnj:"\u200C"});pt.entityMap=pt.HTML_ENTITIES});var Dn=me(Ot=>{"use strict";var Xe=Ne(),D=Kt(),mn=nt(),Fi=Xe.isHTMLEscapableRawTextElement,Ui=Xe.isHTMLMimeType,qi=Xe.isHTMLRawTextElement,ht=Xe.hasOwn,cn=Xe.NAMESPACE,ki=mn.ParseError,Vi=mn.DOMException,qe=0,Ae=1,ke=2,mt=3,Ve=4,He=5,dt=6,Bt=7;function dn(){}dn.prototype={parse:function(e,t,r){var n=this.domBuilder;n.startDocument(),Gi(t,t=Object.create(null)),Hi(e,t,r,n,this.errorHandler),n.endDocument()}};var cr=/&#?\w+;?/g;function Hi(e,t,r,n,u){var i=Ui(n.mimeType);e.indexOf(D.UNICODE_REPLACEMENT_CHARACTER)>=0&&u.warning("Unicode replacement character detected, source encoding issues?");function a(I){if(I>65535){I-=65536;var j=55296+(I>>10),Et=56320+(I&1023);return String.fromCharCode(j,Et)}else return String.fromCharCode(I)}function s(I){var j=I[I.length-1]===";"?I:I+";";if(!i&&j!==I)return u.error("EntityRef: expecting ;"),I;var Et=D.Reference.exec(j);if(!Et||Et[0].length!==j.length)return u.error("entity not matching Reference production: "+I),I;var gt=j.slice(1,-1);return ht(r,gt)?r[gt]:gt.charAt(0)==="#"?a(parseInt(gt.substring(1).replace("x","0x"))):(u.error("entity not found:"+I),I)}function l(I){if(I>v){var j=e.substring(v,I).replace(cr,s);m&&d(v),n.characters(j,0,I-v),v=I}}var o=0,f=0,c=/\r\n?|\n|$/g,m=n.locator;function d(I,j){for(;I>=f&&(j=c.exec(e));)o=f,f=j.index+j[0].length,m.lineNumber++;m.columnNumber=I-o+1}for(var N=[{currentNSMap:t}],h=[],v=0;;){try{var b=e.indexOf("<",v);if(b<0){if(!i&&h.length>0)return u.fatalError("unclosed xml tag(s): "+h.join(", "));if(!e.substring(v).match(/^\s*$/)){var F=n.doc,X=F.createTextNode(e.substring(v));if(F.documentElement)return u.error("Extra content at the end of the document");F.appendChild(X),n.currentElement=X}return}if(b>v){var C=e.substring(v,b);!i&&h.length===0&&(C=C.replace(new RegExp(D.S_OPT.source,"g"),""),C&&u.error("Unexpected content outside root element: '"+C+"'")),l(b)}switch(e.charAt(b+1)){case"/":var z=e.indexOf(">",b+2),T=e.substring(b+2,z>0?z:void 0);if(!T)return u.fatalError("end tag name missing");var P=D.reg("^",D.QName_group,D.S_OPT,"$"),V=z>0&&P.exec(T);if(!V){var K=z>0&&D.reg("^",D.QName_group).exec(T);if(i&&K)u.warning('end tag name contains invalid trailing characters: "'+T+'"'),V=K;else if(K&&new RegExp(P.source,P.flags+"m").test(T))u.error('end tag name is followed by a line break and trailing content: "'+T+'"'),V=K;else return u.fatalError('end tag name contains invalid characters: "'+T+'"')}if(!n.currentElement&&!n.doc.documentElement)return;var ee=h[h.length-1]||n.currentElement.tagName||n.doc.documentElement.tagName||"";if(ee!==V[1]){var We=V[1].toLowerCase();if(!i||ee.toLowerCase()!==We)return u.fatalError('Opening and ending tag mismatch: "'+ee+'" != "'+T+'"')}var be=N.pop();h.pop();var te=be.localNSMap;if(n.endElement(be.uri,be.localName,ee),te)for(var Ce in te)ht(te,Ce)&&n.endPrefixMapping(Ce);z++;break;case"?":m&&d(b),z=$i(e,b,n,u);break;case"!":m&&d(b),z=En(e,b,n,u,i);break;default:m&&d(b);var S=new gn,Vt=N[N.length-1].currentNSMap,z=Xi(e,b,S,Vt,s,u,i),mr=S.length;if(S.closed||(i&&Xe.isHTMLVoidElement(S.tagName)?S.closed=!0:h.push(S.tagName)),m&&mr){for(var _n=fn(m,{}),Ht=0;Ht<mr;Ht++){var dr=S[Ht];d(dr.offset),dr.locator=fn(m,{})}n.locator=_n,pn(S,n,Vt)&&N.push(S),n.locator=m}else pn(S,n,Vt)&&N.push(S);i&&!S.closed?z=zi(e,z,S.tagName,s,n):z++}}catch(I){if(I instanceof ki)throw I;if(I instanceof Vi)return u.fatalError("Error constructing the DOM: "+I.name+": "+I.message,I);u.error("element parse error: "+I),z=-1}z>v?v=z:l(Math.max(b,v)+1)}}function fn(e,t){return t.lineNumber=e.lineNumber,t.columnNumber=e.columnNumber,t}function Xi(e,t,r,n,u,i,a){function s(d,N,h){if(ht(r.attributeNames,d))return i.fatalError("Attribute "+d+" redefined");if(!a&&N.indexOf("<")>=0)return i.fatalError("Unescaped '<' not allowed in attributes values");r.addValue(d,N.replace(/[\t\n\r]/g," ").replace(cr,u),h)}for(var l,o,f=++t,c=qe;;){var m=e.charAt(f);if(c===qe&&m==="<")throw new Error("unexpected < in tag name: "+e.slice(t,f));switch(m){case"=":if(c===Ae)l=e.slice(t,f),c=mt;else if(c===ke)c=mt;else throw new Error("attribute equal must after attrName");break;case"'":case'"':if(c===mt||c===Ae)if(c===Ae&&(i.warning('attribute value must after "="'),l=e.slice(t,f)),t=f+1,f=e.indexOf(m,t),f>0)o=e.slice(t,f),s(l,o,t-1),c=He;else throw new Error("attribute value no end '"+m+"' match");else if(c==Ve)o=e.slice(t,f),s(l,o,t),i.warning('attribute "'+l+'" missed start quot('+m+")!!"),t=f+1,c=He;else throw new Error('attribute value must after "="');break;case"/":switch(c){case qe:r.setTagName(e.slice(t,f));case He:case dt:case Bt:c=Bt,r.closed=!0;case Ve:case Ae:break;case ke:r.closed=!0;break;default:throw new Error("attribute invalid close char('/')")}break;case"":return i.error("unexpected end of input"),c==qe&&r.setTagName(e.slice(t,f)),f;case">":switch(c){case qe:r.setTagName(e.slice(t,f));case He:case dt:case Bt:break;case Ve:case Ae:o=e.slice(t,f),o.slice(-1)==="/"&&(r.closed=!0,o=o.slice(0,-1));case ke:c===ke&&(o=l),c==Ve?(i.warning('attribute "'+o+'" missed quot(")!'),s(l,o,t)):(a||i.warning('attribute "'+o+'" missed value!! "'+o+'" instead!!'),s(o,o,t));break;case mt:if(!a)return i.fatalError(`AttValue: ' or " expected`)}return f;case"\x80":m=" ";default:if(m<=" ")switch(c){case qe:r.setTagName(e.slice(t,f)),c=dt;break;case Ae:l=e.slice(t,f),c=ke;break;case Ve:var o=e.slice(t,f);i.warning('attribute "'+o+'" missed quot(")!!'),s(l,o,t);case He:c=dt;break}else switch(c){case ke:a||i.warning('attribute "'+l+'" missed value!! "'+l+'" instead2!!'),s(l,l,t),t=f,c=Ae;break;case He:i.warning('attribute space is required"'+l+'"!!');case dt:c=Ae,t=f;break;case mt:c=Ve,t=f;break;case Bt:throw new Error("elements closed character '/' and '>' must be connected to")}}f++}}function pn(e,t,r){for(var n=e.tagName,u=null,c=e.length;c--;){var i=e[c],a=i.qName,s=i.value,m=a.indexOf(":");if(m>0)var l=i.prefix=a.slice(0,m),o=a.slice(m+1),f=l==="xmlns"&&o;else o=a,l=null,f=a==="xmlns"&&"";i.localName=o,f!==!1&&(u==null&&(u=Object.create(null),r=Object.create(r)),r[f]=u[f]=s,i.uri=cn.XMLNS,t.startPrefixMapping(f,s))}for(var c=e.length;c--;)i=e[c],i.prefix&&(i.prefix==="xml"&&(i.uri=cn.XML),i.prefix!=="xmlns"&&(i.uri=r[i.prefix]));var m=n.indexOf(":");m>0?(l=e.prefix=n.slice(0,m),o=e.localName=n.slice(m+1)):(l=null,o=e.localName=n);var d=e.uri=r[l||""];if(t.startElement(d,o,n,e),e.closed){if(t.endElement(d,o,n),u)for(l in u)ht(u,l)&&t.endPrefixMapping(l)}else return e.currentNSMap=r,e.localNSMap=u,!0}function zi(e,t,r,n,u){var i=Fi(r);if(i||qi(r)){var a=new RegExp("</"+r.replace(/[.*+?^${}()|[\]\\]/g,"\\$&")+">","ig");a.lastIndex=t;var s=a.exec(e),l=s?s.index:-1;if(l<0)return t+1;var o=e.substring(t+1,l);return i&&(o=o.replace(cr,n)),u.characters(o,0,o.length),l}return t+1}function Gi(e,t){for(var r in e)ht(e,r)&&(t[r]=e[r])}function hn(e,t){var r=t;function n(f){return f=f||0,e.charAt(r+f)}function u(f){f=f||1,r+=f}function i(){for(var f=0;r<e.length;){var c=n();if(c!==" "&&c!==`
`&&c!=="	"&&c!=="\r")return f;f++,u()}return-1}function a(){return e.substring(r)}function s(f){return e.substring(r,r+f.length)===f}function l(f){return e.substring(r,r+f.length).toUpperCase()===f.toUpperCase()}function o(f){var c=D.reg("^",f),m=c.exec(a());return m?(u(m[0].length),m[0]):null}return{char:n,getIndex:function(){return r},getMatch:o,getSource:function(){return e},skip:u,skipBlanks:i,substringFromIndex:a,substringStartsWith:s,substringStartsWithCaseInsensitive:l}}function Yi(e,t){function r(s,l){var o=D.PI.exec(s.substringFromIndex());return o?o[1].toLowerCase()==="xml"?l.fatalError("xml declaration is only allowed at the start of the document, but found at position "+s.getIndex()):(s.skip(o[0].length),o[0]):l.fatalError("processing instruction is not well-formed at position "+s.getIndex())}var n=e.getSource();if(e.char()==="["){e.skip(1);for(var u=e.getIndex();e.getIndex()<n.length;){if(e.skipBlanks(),e.char()==="]"){var i=n.substring(u,e.getIndex());return e.skip(1),i}var a=null;if(e.char()==="<"&&e.char(1)==="!")switch(e.char(2)){case"E":e.char(3)==="L"?a=e.getMatch(D.elementdecl):e.char(3)==="N"&&(a=e.getMatch(D.EntityDecl));break;case"A":a=e.getMatch(D.AttlistDecl);break;case"N":a=e.getMatch(D.NotationDecl);break;case"-":a=e.getMatch(D.Comment);break}else if(e.char()==="<"&&e.char(1)==="?")a=r(e,t);else if(e.char()==="%")a=e.getMatch(D.PEReference);else return t.fatalError("Error detected in Markup declaration");if(!a)return t.fatalError("Error in internal subset at position "+e.getIndex())}return t.fatalError("doctype internal subset is not well-formed, missing ]")}}function En(e,t,r,n,u){var i=hn(e,t);switch(u?i.char(2).toUpperCase():i.char(2)){case"-":var a=i.getMatch(D.Comment);return a?(r.comment(a,D.COMMENT_START.length,a.length-D.COMMENT_START.length-D.COMMENT_END.length),i.getIndex()):n.fatalError("comment is not well-formed at position "+i.getIndex());case"[":var s=i.getMatch(D.CDSect);return s?!u&&!r.currentElement?n.fatalError("CDATA outside of element"):(r.startCDATA(),r.characters(s,D.CDATA_START.length,s.length-D.CDATA_START.length-D.CDATA_END.length),r.endCDATA(),i.getIndex()):n.fatalError("Invalid CDATA starting at position "+t);case"D":{if(r.doc&&r.doc.documentElement)return n.fatalError("Doctype not allowed inside or after documentElement at position "+i.getIndex());if(u?!i.substringStartsWithCaseInsensitive(D.DOCTYPE_DECL_START):!i.substringStartsWith(D.DOCTYPE_DECL_START))return n.fatalError("Expected "+D.DOCTYPE_DECL_START+" at position "+i.getIndex());if(i.skip(D.DOCTYPE_DECL_START.length),i.skipBlanks()<1)return n.fatalError("Expected whitespace after "+D.DOCTYPE_DECL_START+" at position "+i.getIndex());var l={name:void 0,publicId:void 0,systemId:void 0,internalSubset:void 0};if(l.name=i.getMatch(D.Name),!l.name)return n.fatalError("doctype name missing or contains unexpected characters at position "+i.getIndex());if(u&&l.name.toLowerCase()!=="html"&&n.warning("Unexpected DOCTYPE in HTML document at position "+i.getIndex()),i.skipBlanks(),i.substringStartsWith(D.PUBLIC)||i.substringStartsWith(D.SYSTEM)){var o=D.ExternalID_match.exec(i.substringFromIndex());if(!o)return n.fatalError("doctype external id is not well-formed at position "+i.getIndex());o.groups.SystemLiteralOnly!==void 0?l.systemId=o.groups.SystemLiteralOnly:(l.systemId=o.groups.SystemLiteral,l.publicId=o.groups.PubidLiteral),i.skip(o[0].length)}else if(u&&i.substringStartsWithCaseInsensitive(D.SYSTEM)){if(i.skip(D.SYSTEM.length),i.skipBlanks()<1)return n.fatalError("Expected whitespace after "+D.SYSTEM+" at position "+i.getIndex());if(l.systemId=i.getMatch(D.ABOUT_LEGACY_COMPAT_SystemLiteral),!l.systemId)return n.fatalError("Expected "+D.ABOUT_LEGACY_COMPAT+" in single or double quotes after "+D.SYSTEM+" at position "+i.getIndex())}return u&&l.systemId&&!D.ABOUT_LEGACY_COMPAT_SystemLiteral.test(l.systemId)&&n.warning("Unexpected doctype.systemId in HTML document at position "+i.getIndex()),u||(i.skipBlanks(),l.internalSubset=Yi(i,n)),i.skipBlanks(),i.char()!==">"?n.fatalError("doctype not terminated with > at position "+i.getIndex()):(i.skip(1),r.startDTD(l.name,l.publicId,l.systemId,l.internalSubset),r.endDTD(),i.getIndex())}default:return n.fatalError('Not well-formed XML starting with "<!" at position '+t)}}function $i(e,t,r,n){var u=e.substring(t).match(D.PI);if(!u)return n.fatalError("Invalid processing instruction starting at position "+t);if(u[1].toLowerCase()==="xml"){if(t>0)return n.fatalError("processing instruction at position "+t+" is an xml declaration which is only at the start of the document");if(!D.XMLDecl.test(e.substring(t)))return n.fatalError("xml declaration is not well-formed")}return r.processingInstruction(u[1],u[2]),t+u[0].length}function gn(){this.attributeNames=Object.create(null)}gn.prototype={setTagName:function(e){if(!D.QName_exact.test(e))throw new Error("invalid tagName:"+e);this.tagName=e},addValue:function(e,t,r){if(!D.QName_exact.test(e))throw new Error("invalid attribute:"+e);this.attributeNames[e]=this.length,this[this.length++]={qName:e,value:t,offset:r}},length:0,getLocalName:function(e){return this[e].localName},getLocator:function(e){return this[e].locator},getQName:function(e){return this[e].qName},getURI:function(e){return this[e].uri},getValue:function(e){return this[e].value}};Ot.XMLReader=dn;Ot.parseUtils=hn;Ot.parseDoctypeCommentOrCData=En});var yn=me(Ge=>{"use strict";var xe=Ne(),Wi=lr(),ji=nt(),An=ln(),Qi=Dn(),Zi=Wi.DOMImplementation,Ji=xe.hasDefaultHTMLNamespace,Ki=xe.isHTMLMimeType,ea=xe.isValidMimeType,Tn=xe.MIME_TYPE,fr=xe.NAMESPACE,bn=ji.ParseError,ta=Qi.XMLReader;function vn(e){return e.replace(/\r[\n\u0085]/g,`
`).replace(/[\r\u0085\u2028\u2029]/g,`
`)}function wn(e){if(e=e||{},e.locator===void 0&&(e.locator=!0),this.assign=e.assign||xe.assign,this.domHandler=e.domHandler||Mt,this.onError=e.onError||e.errorHandler,e.errorHandler&&typeof e.errorHandler!="function")throw new TypeError("errorHandler object is no longer supported, switch to onError!");e.errorHandler&&e.errorHandler("warning","The `errorHandler` option has been deprecated, use `onError` instead!",this),this.normalizeLineEndings=e.normalizeLineEndings||vn,this.locator=!!e.locator,this.xmlns=this.assign(Object.create(null),e.xmlns)}wn.prototype.parseFromString=function(e,t){if(!ea(t))throw new TypeError('DOMParser.parseFromString: the provided mimeType "'+t+'" is not valid.');var r=this.assign(Object.create(null),this.xmlns),n=An.XML_ENTITIES,u=r[""]||null;Ji(t)?(n=An.HTML_ENTITIES,u=fr.HTML):t===Tn.XML_SVG_IMAGE&&(u=fr.SVG),r[""]=u,r.xml=r.xml||fr.XML;var i=new this.domHandler({mimeType:t,defaultNamespace:u,onError:this.onError}),a=this.locator?{}:void 0;this.locator&&i.setDocumentLocator(a);var s=new ta;s.errorHandler=i,s.domBuilder=i;var l=!xe.isHTMLMimeType(t);return l&&typeof e!="string"&&s.errorHandler.fatalError("source is not a string"),s.parse(this.normalizeLineEndings(String(e)),r,n),i.doc.documentElement||s.errorHandler.fatalError("missing root element"),i.doc};function Mt(e){var t=e||{};this.mimeType=t.mimeType||Tn.XML_APPLICATION,this.defaultNamespace=t.defaultNamespace||null,this.cdata=!1,this.currentElement=void 0,this.doc=void 0,this.locator=void 0,this.onError=t.onError}function ze(e,t){t.lineNumber=e.lineNumber,t.columnNumber=e.columnNumber}Mt.prototype={startDocument:function(){var e=new Zi;this.doc=Ki(this.mimeType)?e.createHTMLDocument(!1):e.createDocument(this.defaultNamespace,"")},startElement:function(e,t,r,n){var u=this.doc,i=u.createElementNS(e,r||t),a=n.length;Rt(this,i),this.currentElement=i,this.locator&&ze(this.locator,i);for(var s=0;s<a;s++){var e=n.getURI(s),l=n.getValue(s),r=n.getQName(s),o=u.createAttributeNS(e,r);this.locator&&ze(n.getLocator(s),o),o.value=o.nodeValue=l,i.setAttributeNode(o)}},endElement:function(e,t,r){this.currentElement=this.currentElement.parentNode},startPrefixMapping:function(e,t){},endPrefixMapping:function(e){},processingInstruction:function(e,t){var r=this.doc.createProcessingInstruction(e,t);this.locator&&ze(this.locator,r),Rt(this,r)},ignorableWhitespace:function(e,t,r){},characters:function(e,t,r){if(e=Cn.apply(this,arguments),e){if(this.cdata)var n=this.doc.createCDATASection(e);else var n=this.doc.createTextNode(e);this.currentElement?this.currentElement.appendChild(n):/^\s*$/.test(e)&&this.doc.appendChild(n),this.locator&&ze(this.locator,n)}},skippedEntity:function(e){},endDocument:function(){this.doc.normalize()},setDocumentLocator:function(e){e&&(e.lineNumber=0),this.locator=e},comment:function(e,t,r){e=Cn.apply(this,arguments);var n=this.doc.createComment(e);this.locator&&ze(this.locator,n),Rt(this,n)},startCDATA:function(){this.cdata=!0},endCDATA:function(){this.cdata=!1},startDTD:function(e,t,r,n){var u=this.doc.implementation;if(u&&u.createDocumentType){var i=u.createDocumentType(e,t,r,n);this.locator&&ze(this.locator,i),Rt(this,i),this.doc.doctype=i}},reportError:function(e,t){if(typeof this.onError=="function")try{this.onError(e,t,this)}catch(r){throw new bn("Reporting "+e+' "'+t+'" caused '+r,this.locator)}else console.error("[xmldom "+e+"]	"+t,ra(this.locator))},warning:function(e){this.reportError("warning",e)},error:function(e){this.reportError("error",e)},fatalError:function(e,t){throw this.reportError("fatalError",e),new bn(e,this.locator,t)}};function ra(e){if(e)return`
@#[line:`+e.lineNumber+",col:"+e.columnNumber+"]"}function Cn(e,t,r){return typeof e=="string"?e.substr(t,r):e.length>=t+r||t?new java.lang.String(e,t,r)+"":e}"endDTD,startEntity,endEntity,attributeDecl,elementDecl,externalEntityDecl,internalEntityDecl,resolveEntity,getExternalSubset,notationDecl,unparsedEntityDecl".replace(/\w+/g,function(e){Mt.prototype[e]=function(){return null}});function Rt(e,t){e.currentElement?e.currentElement.appendChild(t):e.doc.appendChild(t)}function na(e){if(e==="error")throw"onErrorStopParsing"}function ua(){throw"onWarningStopParsing"}Ge.__DOMHandler=Mt;Ge.DOMParser=wn;Ge.normalizeLineEndings=vn;Ge.onErrorStopParsing=na;Ge.onWarningStopParsing=ua});var Nn=me(y=>{"use strict";var Ye=Ne();y.assign=Ye.assign;y.hasDefaultHTMLNamespace=Ye.hasDefaultHTMLNamespace;y.isHTMLMimeType=Ye.isHTMLMimeType;y.isValidMimeType=Ye.isValidMimeType;y.MIME_TYPE=Ye.MIME_TYPE;y.NAMESPACE=Ye.NAMESPACE;var Pt=nt();y.DOMException=Pt.DOMException;y.DOMExceptionName=Pt.DOMExceptionName;y.ExceptionCode=Pt.ExceptionCode;y.ParseError=Pt.ParseError;var M=lr();y.Attr=M.Attr;y.CDATASection=M.CDATASection;y.CharacterData=M.CharacterData;y.Comment=M.Comment;y.Document=M.Document;y.DocumentFragment=M.DocumentFragment;y.DocumentType=M.DocumentType;y.DOMImplementation=M.DOMImplementation;y.Element=M.Element;y.Entity=M.Entity;y.EntityReference=M.EntityReference;y.LiveNodeList=M.LiveNodeList;y.NamedNodeMap=M.NamedNodeMap;y.Node=M.Node;y.NodeList=M.NodeList;y.Notation=M.Notation;y.ProcessingInstruction=M.ProcessingInstruction;y.Text=M.Text;y.XMLSerializer=M.XMLSerializer;var Ft=yn();y.DOMParser=Ft.DOMParser;y.normalizeLineEndings=Ft.normalizeLineEndings;y.onErrorStopParsing=Ft.onErrorStopParsing;y.onWarningStopParsing=Ft.onWarningStopParsing});var qn=new TextEncoder,kn=new TextDecoder("utf-8",{fatal:!1}),J="ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/",Qe=new Uint8Array(256);Qe.fill(255);for(let e=0;e<J.length;e+=1)Qe[J.charCodeAt(e)]=e;Qe[45]=62;Qe[95]=63;function Er(e){return qn.encode(e)}function gr(e){return kn.decode(e)}function Vn(e){let t="";for(let r=0;r<e.length;r+=1)t+=e[r].toString(16).padStart(2,"0");return t}function Hn(e){let t=e.trim(),r=Math.floor(t.length/2),n=new Uint8Array(r),u=0;for(let i=0;i<r*2;i+=2){let a=Number.parseInt(t.slice(i,i+2),16);if(Number.isNaN(a))break;n[u]=a,u+=1}return u===r?n:n.subarray(0,u)}function Xn(e){let t="";for(let n=0;n<e.length;n+=16384){let u=e.subarray(n,Math.min(n+16384,e.length));t+=String.fromCharCode(...u)}return t}function zn(e){let t="";for(let r=0;r<e.length;r+=1)t+=String.fromCharCode(e[r]&127);return t}function Gn(e){let t=new Uint8Array(e.length);for(let r=0;r<e.length;r+=1)t[r]=e.charCodeAt(r)&255;return t}function Yn(e){let t=new Uint8Array(e.length*2);for(let r=0;r<e.length;r+=1){let n=e.charCodeAt(r);t[r*2]=n&255,t[r*2+1]=n>>>8&255}return t}function $n(e){let t="",r=e.length-e.length%2;for(let n=0;n<r;n+=2)t+=String.fromCharCode(e[n]|e[n+1]<<8);return t}function Dr(e,t=!1){let r="",n=e.length,u=0;for(;u+2<n;){let a=e[u]<<16|e[u+1]<<8|e[u+2];r+=J[a>>>18&63]+J[a>>>12&63]+J[a>>>6&63]+J[a&63],u+=3}let i=n-u;if(i===1){let a=e[u];r+=J[a>>>2&63]+J[(a&3)<<4]+(t?"":"==")}else if(i===2){let a=e[u]<<8|e[u+1];r+=J[a>>>10&63]+J[a>>>4&63]+J[(a&15)<<2]+(t?"":"=")}return t?r.replace(/\+/g,"-").replace(/\//g,"_"):r}function Wn(e){let t=[];for(let s=0;s<e.length;s+=1){let l=e.charCodeAt(s);if(l===61)break;let o=l<256?Qe[l]:255;o!==255&&t.push(o)}let r=Math.floor(t.length*3/4),n=new Uint8Array(r),u=0,i=0;for(;i+3<t.length;){let s=t[i]<<18|t[i+1]<<12|t[i+2]<<6|t[i+3];n[u++]=s>>>16&255,n[u++]=s>>>8&255,n[u++]=s&255,i+=4}let a=t.length-i;if(a===2){let s=t[i]<<12|t[i+1]<<6;n[u++]=s>>>10&255}else if(a===3){let s=t[i]<<18|t[i+1]<<12|t[i+2]<<6;n[u++]=s>>>16&255,n[u++]=s>>>8&255}return u===n.length?n:n.subarray(0,u)}function je(e,t="utf8"){switch(t.toLowerCase()){case"utf8":case"utf-8":return Er(e);case"hex":return Hn(e);case"base64":case"base64url":return Wn(e);case"latin1":case"binary":case"ascii":return Gn(e);case"utf16le":case"ucs2":case"ucs-2":return Yn(e);default:return Er(e)}}function jn(e,t="utf8"){switch(t.toLowerCase()){case"utf8":case"utf-8":return gr(e);case"hex":return Vn(e);case"base64":return Dr(e,!1);case"base64url":return Dr(e,!0);case"latin1":case"binary":return Xn(e);case"ascii":return zn(e);case"utf16le":case"ucs2":case"ucs-2":return $n(e);default:return gr(e)}}var Dt=class e extends Uint8Array{static from(t,r,n){if(typeof r=="function"){let s=Uint8Array.from(t,r,n);return new e(s.buffer,s.byteOffset,s.byteLength)}let u=r,i=typeof n=="number"?n:void 0;if(typeof t=="string"){let l=je(t,typeof u=="string"?u:"utf8");return new e(l.buffer,l.byteOffset,l.byteLength)}if(t instanceof e){let s=new e(t.byteLength);return s.set(t),s}if(ArrayBuffer.isView(t)){let s=new Uint8Array(t.buffer,t.byteOffset,t.byteLength),l=new e(s.byteLength);return l.set(s),l}if(t instanceof ArrayBuffer||typeof SharedArrayBuffer<"u"&&t instanceof SharedArrayBuffer){let s=typeof u=="number"?u:0,l=typeof i=="number"?i:Math.max(0,t.byteLength-s);return new e(t,s,l)}let a=Uint8Array.from(t);return new e(a.buffer,a.byteOffset,a.byteLength)}static wrap(t){return t instanceof e?t:new e(t.buffer,t.byteOffset,t.byteLength)}static alloc(t,r,n){let u=new e(t);if(r!==void 0&&t>0)if(typeof r=="number")u.fill(r&255);else{let i=typeof r=="string"?je(r,n):r;if(i.length>0)for(let a=0;a<t;a+=1)u[a]=i[a%i.length]}return u}static allocUnsafe(t){return new e(t)}static concat(t,r){let n=typeof r=="number"?r:t.reduce((a,s)=>a+s.byteLength,0),u=new e(n),i=0;for(let a of t){if(i>=n)break;let s=Math.min(a.byteLength,n-i);u.set(a.subarray(0,s),i),i+=s}return u}static isBuffer(t){return t instanceof e||t instanceof Uint8Array}static byteLength(t,r="utf8"){return typeof t=="string"?je(t,r).byteLength:t.byteLength}static compare(t,r){let n=Math.min(t.length,r.length);for(let u=0;u<n;u+=1)if(t[u]!==r[u])return t[u]<r[u]?-1:1;return t.length===r.length?0:t.length<r.length?-1:1}toString(t="utf8",r=0,n=this.length){let u=Math.max(0,Math.min(this.length,r)),i=Math.max(u,Math.min(this.length,n)),a=new Uint8Array(this.buffer,this.byteOffset+u,i-u);return jn(a,t)}subarray(t=0,r=this.length){let n=super.subarray(t,r);return new e(n.buffer,n.byteOffset,n.byteLength)}slice(t=0,r=this.length){let n=super.subarray(t,r),u=new e(n.byteLength);return u.set(n),u}indexOf(t,r=0,n="utf8"){if(typeof t=="number")return super.indexOf(t&255,r);let u=typeof t=="string"?je(t,n):t,i=r<0?Math.max(0,this.length+r):r;if(u.length===0)return Math.min(i,this.length);if(u.length>this.length-i)return-1;let a=this.length-u.length;e:for(;i<=a;i+=1){for(let s=0;s<u.length;s+=1)if(this[i+s]!==u[s])continue e;return i}return-1}includes(t,r=0,n="utf8"){return this.indexOf(t,r,n)!==-1}equals(t){if(this.byteLength!==t.byteLength)return!1;for(let r=0;r<this.byteLength;r+=1)if(this[r]!==t[r])return!1;return!0}compare(t,r=0,n=t.length,u=0,i=this.length){return e.compare(this.subarray(u,i),t.subarray(r,n))}copy(t,r=0,n=0,u=this.length){let i=this.subarray(n,u),a=Math.max(0,Math.min(i.length,t.length-r));return a>0&&t.set(i.subarray(0,a),r),a}write(t,r,n,u){let i=0,a=this.length,s="utf8";typeof r=="string"?s=r:typeof r=="number"&&(i=r,a=this.length-i,typeof n=="string"?s=n:typeof n=="number"&&(a=Math.min(a,n),u&&(s=u)));let l=je(t,s),o=Math.max(0,Math.min(l.length,a));return o>0&&this.set(l.subarray(0,o),i),o}view(){return new DataView(this.buffer,this.byteOffset,this.byteLength)}readUInt8(t=0){return this.view().getUint8(t)}readInt8(t=0){return this.view().getInt8(t)}readUInt16LE(t=0){return this.view().getUint16(t,!0)}readUInt16BE(t=0){return this.view().getUint16(t,!1)}readInt16LE(t=0){return this.view().getInt16(t,!0)}readInt16BE(t=0){return this.view().getInt16(t,!1)}readUInt32LE(t=0){return this.view().getUint32(t,!0)}readUInt32BE(t=0){return this.view().getUint32(t,!1)}readInt32LE(t=0){return this.view().getInt32(t,!0)}readInt32BE(t=0){return this.view().getInt32(t,!1)}readBigUInt64LE(t=0){return this.view().getBigUint64(t,!0)}readBigUInt64BE(t=0){return this.view().getBigUint64(t,!1)}readFloatLE(t=0){return this.view().getFloat32(t,!0)}readFloatBE(t=0){return this.view().getFloat32(t,!1)}readDoubleLE(t=0){return this.view().getFloat64(t,!0)}readDoubleBE(t=0){return this.view().getFloat64(t,!1)}writeUInt8(t,r=0){return this.view().setUint8(r,t),r+1}writeInt8(t,r=0){return this.view().setInt8(r,t),r+1}writeUInt16LE(t,r=0){return this.view().setUint16(r,t,!0),r+2}writeUInt16BE(t,r=0){return this.view().setUint16(r,t,!1),r+2}writeInt16LE(t,r=0){return this.view().setInt16(r,t,!0),r+2}writeInt16BE(t,r=0){return this.view().setInt16(r,t,!1),r+2}writeUInt32LE(t,r=0){return this.view().setUint32(r,t,!0),r+4}writeUInt32BE(t,r=0){return this.view().setUint32(r,t,!1),r+4}writeInt32LE(t,r=0){return this.view().setInt32(r,t,!0),r+4}writeInt32BE(t,r=0){return this.view().setInt32(r,t,!1),r+4}writeBigUInt64LE(t,r=0){return this.view().setBigUint64(r,t,!0),r+8}writeBigUInt64BE(t,r=0){return this.view().setBigUint64(r,t,!1),r+8}toJSON(){return{type:"Buffer",data:Array.from(this)}}};var ve=(()=>{try{let e=globalThis.navigator;if(e?.platform&&/win/i.test(e.platform)||e?.userAgent&&/windows/i.test(e.userAgent))return!0}catch{}return!1})(),Xt=()=>ve?"C:\\":"/";function Ar(e){ve=e.isWindows,e.cwd&&(Xt=e.cwd)}function At(e,t){let r=[];for(let n=0;n<e.length;n+=1){let u=e[n];!u||u==="."||(u===".."?r.length>0&&r[r.length-1]!==".."?r.pop():t&&r.push(".."):r.push(u))}return r}var se={sep:"/",delimiter:":",normalize(e){if(e.length===0)return".";let t=e.charCodeAt(0)===47,r=e.charCodeAt(e.length-1)===47,u=At(e.split("/"),!t).join("/");return!u&&!t&&(u="."),u&&r&&(u+="/"),(t?"/":"")+u},isAbsolute(e){return e.length>0&&e.charCodeAt(0)===47},join(...e){if(e.length===0)return".";let t;for(let r of e)r.length>0&&(t===void 0?t=r:t+=`/${r}`);return t===void 0?".":se.normalize(t)},resolve(...e){let t="",r=!1;for(let n=e.length-1;n>=-1&&!r;n-=1){let u=n>=0?e[n]:Xt().replace(/\\/g,"/");u.length!==0&&(t=`${u}/${t}`,r=u.charCodeAt(0)===47)}return t=At(t.split("/"),!r).join("/"),(r?"/":"")+t||"."},relative(e,t){if(e===t)return"";let r=se.resolve(e),n=se.resolve(t);if(r===n)return"";let u=r.split("/").filter(Boolean),i=n.split("/").filter(Boolean),a=Math.min(u.length,i.length),s=a;for(let o=0;o<a;o+=1)if(u[o]!==i[o]){s=o;break}let l=[];for(let o=s;o<u.length;o+=1)l.push("..");return l.push(...i.slice(s)),l.join("/")},dirname(e){if(e.length===0)return".";let t=e.charCodeAt(0)===47,r=-1,n=!0;for(let u=e.length-1;u>=1;u-=1)if(e.charCodeAt(u)===47){if(!n){r=u;break}}else n=!1;return r===-1?t?"/":".":t&&r===1?"//":e.slice(0,r)},basename(e,t){let r=0,n=-1,u=!0;for(let a=e.length-1;a>=0;a-=1)if(e.charCodeAt(a)===47){if(!u){r=a+1;break}}else n===-1&&(u=!1,n=a+1);if(n===-1)return"";let i=e.slice(r,n);return t&&i.endsWith(t)?i.slice(0,i.length-t.length):i},extname(e){let t=se.basename(e),r=t.lastIndexOf(".");return r<=0?"":t.slice(r)},parse(e){if(e.length===0)return{root:"",dir:"",base:"",ext:"",name:""};let t=e.charCodeAt(0)===47?"/":"",r=se.dirname(e),n=se.basename(e),u=se.extname(e),i=u?n.slice(0,n.length-u.length):n;return{root:t,dir:r==="."&&!e.startsWith("./")&&!t?"":r,base:n,ext:u,name:i}},format(e){let t=e.dir||e.root||"",r=e.base||`${e.name||""}${e.ext||""}`;return t?t===e.root?`${t}${r}`:`${t}/${r}`:r}};function Te(e){let t=e.length;if(t===0)return{device:"",isUnc:!1,isAbsolute:!1,tail:""};let r=e.replace(/\//g,"\\");if(r.startsWith("\\\\")){let n=r.slice(2).split("\\");if(n.length>=2&&n[0]&&n[1]){let u=`\\\\${n[0]}\\${n[1]}`,i=r.slice(u.length);return{device:u,isUnc:!0,isAbsolute:!0,tail:i.startsWith("\\")?i.slice(1):i}}}if(t>=2&&/^[A-Za-z]:/.test(r)){let n=r.slice(0,2),u=r.slice(2),i=u.startsWith("\\");return{device:n,isUnc:!1,isAbsolute:i,tail:i?u.slice(1):u}}return r.startsWith("\\")?{device:"",isUnc:!1,isAbsolute:!0,tail:r.replace(/^\\+/,"")}:{device:"",isUnc:!1,isAbsolute:!1,tail:r}}var re={sep:"\\",delimiter:";",normalize(e){if(e.length===0)return".";let{device:t,isAbsolute:r,tail:n}=Te(e),u=/[\\/]$/.test(e),i=At(n.split(/\\+/),!r).join("\\");return!i&&!r&&(i="."),i&&u&&i!=="."&&(i+="\\"),`${t}${r?"\\":""}${i}`},isAbsolute(e){return e.length===0?!1:e.startsWith("/")||e.startsWith("\\")?!0:/^[A-Za-z]:[\\/]/.test(e)},join(...e){if(e.length===0)return".";let t=e.filter(r=>r.length>0);return t.length===0?".":re.normalize(t.join("\\"))},resolve(...e){let t="",r="",n=!1;for(let i=e.length-1;i>=-1;i-=1){let a=i>=0?e[i]:Xt();if(!a||a.length===0)continue;let{device:s,isAbsolute:l,tail:o}=Te(a);if(!(s&&t&&s.toLowerCase()!==t.toLowerCase())&&(!t&&s&&(t=s),n||(r=`${o}\\${r}`,n=l),t&&n))break}let u=At(r.split(/\\+/),!n).join("\\");return`${t}${n?"\\":""}${u}`||"."},relative(e,t){let r=re.resolve(e),n=re.resolve(t);if(r.toLowerCase()===n.toLowerCase())return"";let u=Te(r),i=Te(n);if(u.device.toLowerCase()!==i.device.toLowerCase())return n;let a=u.tail.split("\\").filter(Boolean),s=i.tail.split("\\").filter(Boolean),l=Math.min(a.length,s.length),o=l;for(let c=0;c<l;c+=1)if(a[c].toLowerCase()!==s[c].toLowerCase()){o=c;break}let f=[];for(let c=o;c<a.length;c+=1)f.push("..");return f.push(...s.slice(o)),f.join("\\")},dirname(e){if(e.length===0)return".";let{device:t,isAbsolute:r,tail:n}=Te(e),u=`${t}${r?"\\":""}`,i=n.replace(/\\+$/,"");if(!i)return u||".";let a=i.lastIndexOf("\\");return a===-1?u||".":`${u}${i.slice(0,a)}`},basename(e,t){let{tail:r}=Te(e),n=r.replace(/\\+$/,"");if(!n)return"";let u=n.lastIndexOf("\\"),i=u===-1?n:n.slice(u+1);return t&&i.endsWith(t)?i.slice(0,i.length-t.length):i},extname(e){let t=re.basename(e),r=t.lastIndexOf(".");return r<=0?"":t.slice(r)},parse(e){if(e.length===0)return{root:"",dir:"",base:"",ext:"",name:""};let{device:t,isAbsolute:r}=Te(e),n=`${t}${r?"\\":""}`,u=re.dirname(e),i=re.basename(e),a=re.extname(e),s=a?i.slice(0,i.length-a.length):i;return{root:n,dir:u==="."&&!e.startsWith(".\\")&&!e.startsWith("./")&&!n?"":u,base:i,ext:a,name:s}},format(e){let t=e.dir||e.root||"",r=e.base||`${e.name||""}${e.ext||""}`;return t?t===e.root?`${t}${r}`:`${t}\\${r}`:r}};function ne(e){return ve||e&&(/^[A-Za-z]:[\\/]/.test(e)||e.includes("\\"))?re:se}function Qn(e){return ne(e).normalize(e)}function Zn(e){return ne(e).isAbsolute(e)}function Jn(...e){return ne(e[0]).join(...e)}function br(...e){return ne(e[0]).resolve(...e)}function Kn(e,t){return ne(e).relative(e,t)}function eu(e){return ne(e).dirname(e)}function tu(e,t){return ne(e).basename(e,t)}function ru(e){return ne(e).extname(e)}function nu(e){return ne(e).parse(e)}function uu(e){return ne(e.dir||e.root).format(e)}function zt(e){let t=typeof e=="string"?new URL(e):e;if(t.protocol!=="file:")throw new TypeError("The URL must be of scheme file");let r=decodeURIComponent(t.pathname);return t.hostname&&(ve||/^\/[A-Za-z]:/.test(r))?`\\\\${t.hostname}${r.replace(/\//g,"\\")}`:/^\/[A-Za-z]:/.test(r)?r.slice(1).replace(/\//g,"\\"):ve?r.replace(/\//g,"\\"):r}function iu(e){let t=br(e);if(t.startsWith("\\\\")){let i=t.slice(2).split("\\"),a=i.shift()||"",s=i.map(l=>encodeURIComponent(l)).join("/");return new URL(`file://${a}/${s}`)}let r=t.replace(/\\/g,"/"),n=r.startsWith("/")?"file://":"file:///",u=r.split("/").map((i,a)=>a===0&&/^[A-Za-z]:$/.test(i)?i:encodeURIComponent(i)).join("/");return new URL(`${n}${u}`)}var au={posix:se,win32:re,get sep(){return ve?"\\":"/"},get delimiter(){return ve?";":":"},normalize:Qn,isAbsolute:Zn,join:Jn,resolve:br,relative:Kn,dirname:eu,basename:tu,extname:ru,parse:nu,format:uu,fileURLToPath:zt,pathToFileURL:iu},we=au;var In=Un(Nn()),pr={DOMParser:In.DOMParser,iconv:{decode:(e,t)=>globalThis.__importDecode(e,String(t),!1),encodingExists:e=>globalThis.__importEncoding(String(e))}};function xn(e,t=","){let r=[],n=[],u="",i=!1;for(let a=0;a<e.length;a++){let s=e[a];if(s==='"')if(i&&e[a+1]==='"')u+='"',a++;else if(i||!u)i=!i;else throw new Error("CSV \u5F15\u53F7\u4F4D\u7F6E\u65E0\u6548");else if(!i&&(s===t||s===`
`)){if(n.push(u.trim()),u="",s===`
`&&(n.some(Boolean)&&r.push(n),n=[],r.length>20001))throw new Error("\u6B4C\u5355\u8D85\u8FC7 20,000 \u6761\u4E0A\u9650")}else(s!=="\r"||i)&&(u+=s)}if(i)throw new Error("CSV \u5F15\u53F7\u672A\u95ED\u5408");return n.push(u.trim()),n.some(Boolean)&&r.push(n),{columns:r.shift()??[],rows:r}}function ia(e){let t={title:["title","name","trackname","songname","track","song","\u6B4C\u540D","\u6B4C\u66F2\u540D\u79F0","\u6B4C\u66F2"],artist:["artist","artists","artistname","\u6B4C\u624B","\u827A\u672F\u5BB6"],album:["album","albumname","\u4E13\u8F91"],duration:["duration","durationms","trackdurationms","durationseconds","totaltime","time","\u65F6\u957F"],isrc:["isrc"],location:["location","path","filepath","url","trackuri","trackurl","\u6587\u4EF6\u8DEF\u5F84","\u8DEF\u5F84"]},r={};for(let[n,u]of Object.entries(t)){let i=e.findIndex(a=>u.includes(a.toLowerCase().replace(/[\s_()-]/g,"")));i>=0&&(r[n]=i)}return r}function Sn(e,t=ia(e.columns)){if(t.title===void 0&&t.location===void 0)throw new Error("\u672A\u8BC6\u522B\u6B4C\u540D\u6216\u8DEF\u5F84\u5217\uFF0C\u8BF7\u4F7F\u7528\u542B Title / Artist / Album \u8868\u5934\u7684\u6587\u4EF6");if(e.rows.length>2e4)throw new Error("\u6B4C\u5355\u8D85\u8FC7 20,000 \u6761\u4E0A\u9650");return e.rows.map(r=>{let n=f=>t[f]===void 0?void 0:r[t[f]]||void 0,u=n("duration"),i=u?.split(":").reduce((f,c)=>f*60+Number(c),0),a=i&&Number.isFinite(i)?i/(/durationms|totaltime/i.test(e.columns[t.duration].replace(/[\s_()-]/g,""))?1e3:1):void 0,s=n("location"),l=s&&e.basePath?aa(s,e.basePath):s,o=l?.match(/(?:spotify:track:|https:\/\/open\.spotify\.com\/track\/)([\w]+)/)?.[1];return{title:n("title"),artist:n("artist"),album:n("album"),isrc:n("isrc"),duration:a,locations:l?[l]:[],...o?{platform:"spotify",platformId:o}:{}}})}function aa(e,t){if(/^[a-z][\w+.-]*:/i.test(e)&&!/^file:/i.test(e)&&!/^[a-z]:[\\/]/i.test(e)||/^[a-z]:[\\/]|^\\\\|^\//i.test(e))return e;try{let r=/^[a-z]:[\\/]/i.test(t),n=r?`file:///${t.replaceAll("\\","/")}`:`file://${t}`,u=new URL(e.replaceAll("\\","/"),n),i=decodeURIComponent(u.pathname);return r?i.replace(/^\//,"").replaceAll("/","\\"):i}catch{return e}}var sa=new Set(["m3u","m3u8","pls","xspf","wpl","asx","wax","kgl","xml","txt","csv","tsv"]),pe=(e,t)=>Array.from(e.getElementsByTagName(t)),Ut=e=>Array.from(e.childNodes).filter(t=>t.nodeType===1),kt=e=>e?.textContent?.trim()||void 0,oe=(e,t)=>kt(pe(e,t)[0]);function qt(e,t=1){if(!e)return;let n=e.split(":").map(Number).reduce((u,i)=>u*60+i,0)/t;return Number.isFinite(n)&&n>0?n:void 0}function la(e,t){let r=Dt.wrap(e),{iconv:n}=pr;if(r[0]===255&&r[1]===254)return n.decode(r,"utf16-le");if(r[0]===254&&r[1]===255)return n.decode(r,"utf16-be");if(r.subarray(0,80).includes(0))return n.decode(r,"utf16-le");let u=r.subarray(0,200).toString("ascii").match(/encoding\s*=\s*["']([^"']+)/i)?.[1];if(u&&n.encodingExists(u))return n.decode(r,u);try{return new TextDecoder("utf-8",{fatal:!0}).decode(r)}catch{if(t==="m3u8")throw new Error("M3U8 \u5FC5\u987B\u4F7F\u7528 UTF-8 \u7F16\u7801");return n.decode(r,"gb18030")}}function Ln(e,t){if(e.length>8388608)throw new Error("\u6B4C\u5355\u6587\u4EF6\u8D85\u8FC7 8 MiB \u4E0A\u9650");let r=we.extname(t).slice(1).toLowerCase();if(!sa.has(r))throw new Error(/fpl/i.test(r)?"FPL / FPLite \u8BF7\u4F7F\u7528\u6B4C\u5355\u6587\u4EF6\u6865\u63A5\u63D2\u4EF6\uFF0C\u6216\u5BFC\u51FA M3U8":"\u4E0D\u652F\u6301\u7684\u6B4C\u5355\u683C\u5F0F");let n=la(e,r).replace(/^\uFEFF/,"");if(!n.trim())throw new Error("\u6B4C\u5355\u6587\u4EF6\u4E3A\u7A7A");if(n.includes("\0"))throw new Error("\u6B4C\u5355\u6587\u4EF6\u5305\u542B\u65E0\u6548\u5B57\u7B26");let u=we.basename(t,we.extname(t)),i=[],a=[],s,l,o=c=>{let m=c.trim();if(/^file:/i.test(m))try{return zt(m)}catch{throw new Error("\u65E0\u6548\u7684 file:// \u8DEF\u5F84")}if(/^[a-z][\w+.-]*:/i.test(m)&&!/^[a-z]:[\\/]/i.test(m))return m;let d=/^[a-z]:[\\/]/i.test(t)?we.win32:we;return d.isAbsolute(m)?d.normalize(m):d.resolve(d.dirname(t),m)},f=c=>{if(a.length>=2e4)throw new Error("\u6B4C\u5355\u8D85\u8FC7 20,000 \u6761\u4E0A\u9650");a.push(c)};if(r==="m3u"||r==="m3u8"){if(/^#EXT-X-/im.test(n))throw new Error("\u8FD9\u662F HLS \u5A92\u4F53\u6E05\u5355\uFF0C\u4E0D\u662F\u6B4C\u66F2\u5217\u8868");let c={};for(let m of n.split(/\r?\n/).map(d=>d.trim())){if(!m)continue;let d=m.match(/^#EXTINF:\s*([-\d.]+)[^,]*,(.*)$/i);if(d){let N=d[2].trim().split(/\s+-\s+/);c={title:N.length===2?N[1]:d[2].trim()||void 0,...N.length===2?{artist:N[0]}:{},duration:qt(d[1])};continue}m.startsWith("#")||(f({...c,locations:[o(m)]}),c={})}}else if(r==="pls"){if(!/^\s*\[playlist\]/im.test(n))throw new Error("\u65E0\u6548\u7684 PLS \u6B4C\u5355");let c=new Map;for(let d of n.split(/\r?\n/)){let N=d.match(/^(File|Title|Length)(\d+)=(.*)$/i);if(!N)continue;let h=Number(N[2]),v=c.get(h)??{};v[N[1].toLowerCase()]=N[3].trim(),c.set(h,v)}for(let[,d]of[...c].sort((N,h)=>N[0]-h[0]))f({locations:d.file?[o(d.file)]:[],title:d.title,duration:qt(d.length)});let m=Number(n.match(/^NumberOfEntries=(\d+)/im)?.[1]);if(m&&m!==a.length)throw new Error("PLS \u58F0\u660E\u7684\u6B4C\u66F2\u6570\u91CF\u4E0E\u5185\u5BB9\u4E0D\u4E00\u81F4")}else if(["xspf","wpl","asx","wax","kgl","xml"].includes(r)){let c=n.replace(/<!DOCTYPE\s+plist\s+PUBLIC\s+"-\/\/Apple\/\/DTD PLIST 1.0\/\/EN"\s+"http:\/\/www.apple.com\/DTDs\/PropertyList-1.0.dtd"\s*>/i,"");if(/<!DOCTYPE|<!ENTITY/i.test(c))throw new Error("\u4E0D\u652F\u6301\u542B\u81EA\u5B9A\u4E49 DTD \u6216\u5B9E\u4F53\u7684\u6B4C\u5355");let m;try{m=new pr.DOMParser({onError:(h,v)=>{if(h!=="warning")throw new Error(v)}}).parseFromString(c,"text/xml")}catch{throw new Error("XML \u6B4C\u5355\u635F\u574F\uFF0C\u8BF7\u91CD\u65B0\u5BFC\u51FA")}let d=m.documentElement;if(!d)throw new Error("XML \u6B4C\u5355\u7F3A\u5C11\u6839\u5143\u7D20");let N=d.tagName.toLowerCase();if(r==="xspf"||N==="playlist"){u=kt(Ut(d).find(h=>h.tagName==="title"))||u;for(let h of pe(d,"track"))f({title:oe(h,"title"),artist:oe(h,"creator"),album:oe(h,"album"),duration:qt(oe(h,"duration"),1e3),locations:pe(h,"location").map(v=>o(kt(v)||""))})}else if(r==="wpl"||N==="smil"){if(pe(d,"querySet").length||pe(d,"query").length)throw new Error("\u52A8\u6001 WPL \u67E5\u8BE2\u4E0D\u80FD\u4F5C\u4E3A\u5B8C\u6574\u6B4C\u5355\uFF0C\u8BF7\u5BFC\u51FA\u9759\u6001\u64AD\u653E\u5217\u8868");u=oe(d,"title")||u;for(let h of pe(d,"media"))f({title:h.getAttribute("title")||void 0,locations:h.getAttribute("src")?[o(h.getAttribute("src"))]:[]})}else if(r==="asx"||r==="wax"||N==="asx"){let h=pe(d,"*"),v=h.filter(b=>b.tagName.toLowerCase()==="entry");if(h.some(b=>b.tagName.toLowerCase()==="entryref"))throw new Error("ASX \u5305\u542B\u5D4C\u5957\u6E05\u5355\uFF0C\u8BF7\u5BFC\u51FA\u5C55\u5F00\u540E\u7684\u9759\u6001\u5217\u8868");for(let b of v){let F=pe(b,"*"),X=C=>kt(F.find(T=>T.tagName.toLowerCase()===C));f({title:X("title"),artist:X("author"),locations:F.filter(C=>C.tagName.toLowerCase()==="ref").map(C=>o(C.getAttribute("href")||C.getAttribute("HREF")||""))})}}else if(r==="kgl"||N==="list"){u=d.getAttribute("ListName")||u;for(let h of pe(d,"File")){let v=oe(h,"FilePath")||oe(h,"FileName"),b=v?.split(/[\\/]/).at(-1)?.replace(/\.[\w]+$/,"").split(/\s+-\s+/)??[];f({title:oe(h,"SongName")||(b.length>=2?b[1]:void 0),artist:oe(h,"SingerName")||(b.length>=2?b[0]:void 0),album:oe(h,"AlbumName")||(b.length===3?b[2]:void 0),locations:v?[o(v)]:[]})}}else if(N==="plist"){let h=function(C){if(C.tagName==="dict"){let T=Ut(C),P={};if(T.length%2)throw new Error("Apple XML \u5B57\u5178\u635F\u574F");for(let V=0;V<T.length;V+=2){if(T[V].tagName!=="key")throw new Error("Apple XML \u5B57\u5178\u635F\u574F");P[T[V].textContent||""]=h(T[V+1])}return P}return C.tagName==="array"?Ut(C).map(h):C.textContent||""},v=h(Ut(d)[0]),b=v.Tracks;if(!b)throw new Error("Apple XML \u7F3A\u5C11 Tracks");let F=C=>{let T=b[C];return T?{title:T.Name,artist:T.Artist,album:T.Album,duration:qt(T["Total Time"],1e3),locations:T.Location?[o(T.Location)]:[],unavailableReason:T.Disabled==="true"?"\u539F\u8D44\u6599\u5E93\u5DF2\u505C\u7528":void 0}:{platformId:C,unavailableReason:"\u539F\u8D44\u6599\u5E93\u7F3A\u5C11\u6B4C\u66F2\u4FE1\u606F"}};s=v.Playlists?.filter(C=>C["Playlist Items"]||C.Name).map(C=>({name:String(C.Name||u),songs:(C["Playlist Items"]||[]).map(T=>F(T["Track ID"]))})),s?.length?(u=s[0].name,a=s[0].songs):a=Object.keys(b).map(F)}else throw new Error("\u65E0\u6CD5\u8BC6\u522B XML \u6B4C\u5355\u7ED3\u6784")}else if(l=xn(n,r==="tsv"||n.split(/\r?\n/)[0].includes("	")?"	":","),l.basePath=t,l.columns.length>1)try{a=Sn(l).map(c=>({...c,locations:c.locations?.map(o)}))}catch(c){if(!String(c).includes("\u672A\u8BC6\u522B\u6B4C\u540D"))throw c;i.push("\u672A\u8BC6\u522B\u8868\u5934\uFF0C\u8BF7\u5728\u9884\u89C8\u4E2D\u6307\u5B9A\u6B4C\u540D\u6216\u8DEF\u5F84\u5217")}else{l=void 0;for(let c of n.split(/\r?\n/).map(m=>m.trim()).filter(Boolean))if(/^https?:|^file:|^[a-z]:[\\/]|\.(?:mp3|flac|wav|m4a|ogg|opus)$/i.test(c))f({locations:[o(c)]});else{let m=c.split(/\s+-\s+/);f(m.length===2?{artist:m[0],title:m[1]}:{title:c})}i.push("\u7EAF\u6587\u672C\u6309\u201C\u827A\u672F\u5BB6 - \u6B4C\u540D\u201D\u8BC6\u522B\uFF1B\u7F3A\u5C11\u8DB3\u591F\u5143\u6570\u636E\u7684\u6B4C\u66F2\u9700\u8981\u624B\u52A8\u5339\u914D")}if(a.length>2e4||s?.some(c=>c.songs.length>2e4))throw new Error("\u6B4C\u5355\u8D85\u8FC7 20,000 \u6761\u4E0A\u9650");return{name:u,songs:a,source:{kind:"file",label:we.basename(t)},warnings:i,complete:!0,total:a.length,...s?.length?{playlists:s}:{},...l?{columns:l.columns,table:l}:{}}}Ar({isWindows:!0});globalThis.__importFile=(e,t)=>JSON.stringify(Ln(e,t));})();
