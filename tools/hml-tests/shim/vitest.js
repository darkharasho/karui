// A small stand-in for `vitest`, enough to run HML's main-process tests as plain ESM bundles on
// karui-node (or node). bundle.mjs aliases `vitest` to this file.
//
// It follows vitest 5.0.5 (the version HML pins) where HML's tests can tell the difference:
// - describe bodies are collected after the file's top level has run, then tests run in order;
// - before each test, every mock's calls are cleared (vitest's default `clearMocks: true`);
// - beforeEach hooks run outer to inner, afterEach inner to outer, and a hook's returned function
//   runs as a cleanup after afterEach; a failing beforeEach skips the test but afterEach still runs;
// - tests time out after 5000 ms and hooks after 10000 ms (vitest's defaults), measured on the real
//   timers even while fake timers are installed;
// - an unawaited `.resolves`/`.rejects` is awaited when the test ends, and fails it;
// - `expect.assertions(n)` / `expect.hasAssertions()` are checked after each test;
// - vi.useFakeTimers() fakes every timer @sinonjs/fake-timers knows except nextTick and
//   queueMicrotask, with loopLimit 10000 and shouldClearNativeTimers, as vitest does.
//
// Output: one `✓ name` / `✗ name` line per test (with the error under a failure), then
// `RESULT <passed> <failed>`. The exit code is 1 if anything failed. Unhandled errors and
// rejections count as failures, as vitest reports them as errors.
//
// It uses only plain globals (timers, queueMicrotask, Date, console, process.exitCode), so it runs
// the same way on karui-node as on node.

import {
  JestChaiExpect,
  JestAsymmetricMatchers,
  JestExtend,
  ChaiStyleAssertions,
  ASYMMETRIC_MATCHERS_OBJECT,
  GLOBAL_EXPECT,
  addCustomEqualityTesters,
  customMatchers,
  getState,
  setState,
  chai
} from '@vitest/expect'
import {
  fn,
  spyOn,
  isMockFunction,
  clearAllMocks,
  resetAllMocks,
  restoreAllMocks
} from '@vitest/spy'
import FakeTimersSrc from '@sinonjs/fake-timers'

const TEST_TIMEOUT = 5000
const HOOK_TIMEOUT = 10000

// Real timers and clock, captured before any test can install fake ones.
const realSetTimeout = globalThis.setTimeout
const realClearTimeout = globalThis.clearTimeout
const realSetInterval = globalThis.setInterval
const realClearInterval = globalThis.clearInterval
const RealDate = globalThis.Date
const realNow = () => RealDate.now()

// ---------------------------------------------------------------------------------------------
// expect

chai.use(JestExtend)
chai.use(JestChaiExpect)
chai.use(ChaiStyleAssertions)
chai.use(JestAsymmetricMatchers)

let currentTest = null

function createExpect() {
  const expect = (value, message) => {
    const { assertionCalls } = getState(expect)
    setState({ assertionCalls: assertionCalls + 1 }, expect)
    const assert = chai.expect(value, message)
    return currentTest ? assert.withTest(currentTest) : assert
  }
  Object.assign(expect, chai.expect)
  Object.assign(expect, globalThis[ASYMMETRIC_MATCHERS_OBJECT])
  expect.getState = () => getState(expect)
  expect.setState = (state) => setState(state, expect)
  setState(
    {
      assertionCalls: 0,
      isExpectingAssertions: false,
      isExpectingAssertionsError: null,
      expectedAssertionsNumber: null,
      expectedAssertionsNumberErrorGen: null,
      currentTestName: ''
    },
    expect
  )
  expect.assert = chai.assert
  expect.extend = (matchers) => chai.expect.extend(expect, matchers)
  expect.addEqualityTesters = (testers) => addCustomEqualityTesters(testers)
  expect.soft = () => {
    throw new Error('expect.soft is not supported by the rustron vitest shim')
  }
  expect.poll = () => {
    throw new Error('expect.poll is not supported by the rustron vitest shim')
  }
  expect.unreachable = (message) => {
    chai.assert.fail(`expected${message ? ` "${message}" ` : ' '}not to be reached`)
  }
  function assertions(expected) {
    const errorGen = () =>
      new Error(
        `expected number of assertions to be ${expected}, but got ${expect.getState().assertionCalls}`
      )
    expect.setState({ expectedAssertionsNumber: expected, expectedAssertionsNumberErrorGen: errorGen })
  }
  function hasAssertions() {
    expect.setState({
      isExpectingAssertions: true,
      isExpectingAssertionsError: new Error('expected any number of assertion, but got none')
    })
  }
  chai.util.addMethod(expect, 'assertions', assertions)
  chai.util.addMethod(expect, 'hasAssertions', hasAssertions)
  expect.extend(customMatchers)
  return expect
}

export const expect = createExpect()
Object.defineProperty(globalThis, GLOBAL_EXPECT, { value: expect, writable: true, configurable: true })
export const assert = chai.assert

// ---------------------------------------------------------------------------------------------
// vi

let clock = null // fake-timers clock while vi.useFakeTimers() is on
let fakingDate = false // setSystemTime() without fake timers: only Date is faked
let fakeTimersConfig = {}
const stubbedGlobals = new Map()

function fakeTimersDefaults() {
  return { loopLimit: 10000, shouldClearNativeTimers: true }
}

function checkFakeTimers() {
  if (!clock || fakingDate) {
    throw new Error(
      'A function to advance timers was called but the timers APIs are not mocked. Call `vi.useFakeTimers()` in the test file first.'
    )
  }
}

function waitFor(callback, options = {}) {
  const { interval = 50, timeout = 1000 } =
    typeof options === 'number' ? { timeout: options } : options
  return new Promise((resolve, reject) => {
    let lastError
    let promiseStatus = 'idle'
    let timeoutId
    let intervalId
    const onResolve = (result) => {
      if (timeoutId) realClearTimeout(timeoutId)
      if (intervalId) realClearInterval(intervalId)
      resolve(result)
    }
    const handleTimeout = () => {
      if (intervalId) realClearInterval(intervalId)
      reject(lastError ?? new Error('Timed out in waitFor!'))
    }
    const checkCallback = () => {
      if (vi.isFakeTimers()) vi.advanceTimersByTime(interval)
      if (promiseStatus === 'pending') return
      try {
        const result = callback()
        if (result !== null && typeof result === 'object' && typeof result.then === 'function') {
          promiseStatus = 'pending'
          result.then(
            (value) => {
              promiseStatus = 'resolved'
              onResolve(value)
            },
            (error) => {
              promiseStatus = 'rejected'
              lastError = error
            }
          )
        } else {
          onResolve(result)
          return true
        }
      } catch (error) {
        lastError = error
      }
    }
    if (checkCallback() === true) return
    timeoutId = realSetTimeout(handleTimeout, timeout)
    intervalId = realSetInterval(checkCallback, interval)
  })
}

export const vi = {
  fn,
  spyOn,
  isMockFunction,
  mocked: (item) => item,
  clearAllMocks() {
    clearAllMocks()
    return vi
  },
  resetAllMocks() {
    resetAllMocks()
    return vi
  },
  restoreAllMocks() {
    restoreAllMocks()
    return vi
  },

  useFakeTimers(config) {
    fakeTimersConfig = { ...fakeTimersDefaults(), ...(config ?? {}) }
    const fakeDate = fakingDate ? clock.now : RealDate.now()
    if (clock) clock.uninstall()
    clock = null
    fakingDate = false
    const timers = FakeTimersSrc.withGlobal(globalThis)
    let { toFake, toNotFake } = fakeTimersConfig
    if (toFake === undefined && toNotFake === undefined) {
      toFake = Object.keys(timers.timers).filter((t) => t !== 'nextTick' && t !== 'queueMicrotask')
    } else if (toFake === undefined && toNotFake !== undefined) {
      for (const t of ['nextTick', 'queueMicrotask']) if (!toNotFake.includes(t)) toNotFake = [...toNotFake, t]
    }
    clock = timers.install({
      now: fakeDate,
      ...fakeTimersConfig,
      ...(toFake && { toFake }),
      ...(toNotFake && { toNotFake }),
      ignoreMissingTimers: true
    })
    return vi
  },
  useRealTimers() {
    if (clock) clock.uninstall()
    clock = null
    fakingDate = false
    return vi
  },
  isFakeTimers: () => clock !== null && !fakingDate,
  advanceTimersByTime(ms) {
    checkFakeTimers()
    clock.tick(ms)
    return vi
  },
  async advanceTimersByTimeAsync(ms) {
    checkFakeTimers()
    await clock.tickAsync(ms)
    return vi
  },
  runAllTimers() {
    checkFakeTimers()
    clock.runAll()
    return vi
  },
  async runAllTimersAsync() {
    checkFakeTimers()
    await clock.runAllAsync()
    return vi
  },
  runOnlyPendingTimers() {
    checkFakeTimers()
    clock.runToLast()
    return vi
  },
  async runOnlyPendingTimersAsync() {
    checkFakeTimers()
    await clock.runToLastAsync()
    return vi
  },
  clearAllTimers() {
    if (vi.isFakeTimers()) clock.reset()
    return vi
  },
  getTimerCount() {
    checkFakeTimers()
    return clock.countTimers()
  },
  setSystemTime(time) {
    const date = time === undefined || time instanceof RealDate ? time : new RealDate(time)
    if (vi.isFakeTimers()) {
      clock.setSystemTime(date)
    } else {
      const now = date ?? new RealDate(RealDate.now())
      if (fakingDate) {
        clock.setSystemTime(now)
      } else {
        clock = FakeTimersSrc.withGlobal(globalThis).install({
          now,
          toFake: ['Date', 'Temporal'],
          ignoreMissingTimers: true
        })
        fakingDate = true
      }
    }
    return vi
  },
  getMockedSystemTime() {
    if (!clock) return null
    return new RealDate(clock.now)
  },
  getRealSystemTime: () => RealDate.now(),

  waitFor,

  stubGlobal(name, value) {
    if (!stubbedGlobals.has(name)) {
      stubbedGlobals.set(name, Object.getOwnPropertyDescriptor(globalThis, name))
    }
    Object.defineProperty(globalThis, name, { value, writable: true, configurable: true, enumerable: true })
    return vi
  },
  unstubAllGlobals() {
    stubbedGlobals.forEach((original, name) => {
      if (!original) Reflect.deleteProperty(globalThis, name)
      else Object.defineProperty(globalThis, name, original)
    })
    stubbedGlobals.clear()
    return vi
  },

  hoisted(factory) {
    return factory()
  },
  mock() {
    throw new Error('vi.mock is unsupported by the rustron vitest shim (bundle.mjs skips these tests)')
  },
  async importActual() {
    throw new Error('vi.importActual is unsupported by the rustron vitest shim (it is only used with vi.mock)')
  }
}
export const vitest = vi

// ---------------------------------------------------------------------------------------------
// Suites and tests

function newSuite(name, parent, mode, factory) {
  return {
    kind: 'suite',
    name,
    parent,
    mode, // 'run' | 'skip' | 'only' | 'todo'
    factory,
    children: [],
    hooks: { beforeAll: [], afterAll: [], beforeEach: [], afterEach: [] }
  }
}

const root = newSuite('', null, 'run', null)
let collecting = root // the suite whose body is being collected
let started = false

function parseArgs(optionsOrFn, fnOrOptions) {
  if (typeof optionsOrFn === 'function') {
    const options = typeof fnOrOptions === 'number' ? { timeout: fnOrOptions } : (fnOrOptions ?? {})
    return { options, handler: optionsOrFn }
  }
  const options = typeof optionsOrFn === 'number' ? { timeout: optionsOrFn } : (optionsOrFn ?? {})
  return { options, handler: typeof fnOrOptions === 'function' ? fnOrOptions : undefined }
}

function modeOf(base, options, handler) {
  if (base !== 'run') return base
  if (options.only) return 'only'
  if (options.skip) return 'skip'
  if (options.todo || !handler) return 'todo'
  return 'run'
}

function inspectValue(v) {
  if (typeof v === 'string') return v
  try {
    return chai.util.inspect(v)
  } catch {
    return String(v)
  }
}

function formatTitle(template, items, idx) {
  let title = String(template)
    .replace(/%%/g, '\u0000')
    .replace(/%#/g, String(idx))
    .replace(/%\$/g, String(idx + 1))
  let i = 0
  title = title.replace(/%[sdifjoOp]/g, (m) => {
    if (i >= items.length) return m
    const v = items[i++]
    switch (m[1]) {
      case 's':
        return typeof v === 'string' ? v : inspectValue(v)
      case 'd':
      case 'i':
        return String(m[1] === 'i' ? Math.trunc(Number(v)) : Number(v))
      case 'f':
        return String(Number(v))
      case 'j':
        try {
          return JSON.stringify(v)
        } catch {
          return '[Circular]'
        }
      default:
        return inspectValue(v)
    }
  })
  if (items.length > 0 && items[0] !== null && typeof items[0] === 'object' && !Array.isArray(items[0])) {
    title = title.replace(/\$([$\w.]+)/g, (whole, key) => {
      let v = items[0]
      for (const part of key.split('.')) v = v?.[part]
      return v === undefined ? whole : inspectValue(v)
    })
  }
  return title.replace(/\u0000/g, '%')
}

function makeEach(register) {
  return (cases, ...rest) => {
    if (rest.length > 0) throw new Error('.each with a template-literal table is not supported by the rustron vitest shim')
    return (name, optionsOrFn, fnOrOptions) => {
      const { options, handler } = parseArgs(optionsOrFn, fnOrOptions)
      const arrayOnly = cases.every(Array.isArray)
      cases.forEach((c, idx) => {
        const items = Array.isArray(c) ? c : [c]
        const title = formatTitle(name, items, idx)
        const body = handler ? (arrayOnly ? () => handler(...items) : () => handler(c)) : undefined
        register(title, options, body)
      })
    }
  }
}

function addSuite(base, name, optionsOrFn, fnOrOptions) {
  if (started && currentTest) {
    throw new Error('Calling the suite function inside test function is not allowed.')
  }
  const { options, handler } = parseArgs(optionsOrFn, fnOrOptions)
  const suite = newSuite(String(name), collecting, modeOf(base, options, handler), handler)
  suite.timeout = options.timeout
  collecting.children.push(suite)
}

function addTest(base, name, optionsOrFn, fnOrOptions) {
  if (currentTest) throw new Error('Calling the test function inside another test function is not allowed.')
  const { options, handler } = parseArgs(optionsOrFn, fnOrOptions)
  collecting.children.push({
    kind: 'test',
    name: String(name),
    parent: collecting,
    mode: modeOf(base, options, handler),
    fn: handler,
    timeout: options.timeout ?? TEST_TIMEOUT
  })
}

function makeSuiteApi() {
  const api = (name, a, b) => addSuite('run', name, a, b)
  api.skip = (name, a, b) => addSuite('skip', name, a, b)
  api.only = (name, a, b) => addSuite('only', name, a, b)
  api.todo = (name) => addSuite('todo', name)
  api.skipIf = (cond) => (cond ? api.skip : api)
  api.runIf = (cond) => (cond ? api : api.skip)
  api.each = makeEach((title, options, body) => addSuite('run', title, options, body))
  api.skip.each = makeEach((title, options, body) => addSuite('skip', title, options, body))
  api.only.each = makeEach((title, options, body) => addSuite('only', title, options, body))
  return api
}

function makeTestApi() {
  const api = (name, a, b) => addTest('run', name, a, b)
  api.skip = (name, a, b) => addTest('skip', name, a, b)
  api.only = (name, a, b) => addTest('only', name, a, b)
  api.todo = (name) => addTest('todo', name)
  api.skipIf = (cond) => (cond ? api.skip : api)
  api.runIf = (cond) => (cond ? api : api.skip)
  api.each = makeEach((title, options, body) => addTest('run', title, options, body))
  api.skip.each = makeEach((title, options, body) => addTest('skip', title, options, body))
  api.only.each = makeEach((title, options, body) => addTest('only', title, options, body))
  return api
}

export const describe = makeSuiteApi()
export const suite = describe
export const it = makeTestApi()
export const test = it

function hook(kind) {
  return (fn, timeout) => {
    collecting.hooks[kind].push({ fn, timeout: timeout ?? HOOK_TIMEOUT })
  }
}
export const beforeAll = hook('beforeAll')
export const afterAll = hook('afterAll')
export const beforeEach = hook('beforeEach')
export const afterEach = hook('afterEach')

export function onTestFinished(fn) {
  if (!currentTest) throw new Error('onTestFinished() can only be called inside a test')
  ;(currentTest.onFinished ??= []).push(fn)
}
export function onTestFailed(fn) {
  if (!currentTest) throw new Error('onTestFailed() can only be called inside a test')
  ;(currentTest.onFailed ??= []).push(fn)
}

// ---------------------------------------------------------------------------------------------
// Running

let passed = 0
let failed = 0
let skipped = 0

class SkipSignal extends Error {}

function withTimeout(promiseFn, ms, what) {
  if (!(ms > 0) || ms === Infinity) return promiseFn()
  return new Promise((resolve, reject) => {
    const start = realNow()
    const timer = realSetTimeout(() => {
      reject(new Error(`${what} timed out in ${ms}ms.`))
    }, ms)
    Promise.resolve()
      .then(promiseFn)
      .then(
        (v) => {
          realClearTimeout(timer)
          if (realNow() - start > ms) reject(new Error(`${what} timed out in ${ms}ms.`))
          else resolve(v)
        },
        (e) => {
          realClearTimeout(timer)
          reject(e)
        }
      )
  })
}

function fullName(node) {
  const parts = []
  for (let n = node; n && n.parent; n = n.parent) parts.unshift(n.name)
  return parts.join(' > ')
}

function formatError(err) {
  const lines = []
  const one = (e) => {
    if (e && typeof e === 'object' && 'message' in e) {
      const head = `${e.name ?? 'Error'}: ${e.message}`
      lines.push(head)
      if (typeof e.stack === 'string') {
        const frames = e.stack
          .split('\n')
          .filter((l) => /^\s*at\s|@/.test(l) && !l.includes(head))
          .slice(0, 6)
        lines.push(...frames.map((l) => '  ' + l.trim()))
      }
    } else {
      lines.push(String(inspectValue(e)))
    }
  }
  if (Array.isArray(err)) err.forEach(one)
  else one(err)
  return lines.map((l) => '    ' + l).join('\n')
}

function report(ok, name, errors) {
  if (ok) {
    passed++
    console.log(`✓ ${name}`)
  } else {
    failed++
    console.log(`✗ ${name}`)
    for (const e of errors) console.log(formatError(e))
  }
}

async function collect(suite) {
  if (suite.factory) {
    const prev = collecting
    collecting = suite
    try {
      await suite.factory()
    } finally {
      collecting = prev
    }
  }
  for (const child of suite.children) if (child.kind === 'suite') await collect(child)
}

// Marks which nodes run. As in vitest, an `only` anywhere in the file restricts the run to `only`
// tests and suites (and everything inside an `only` suite).
function hasOnly(node) {
  if (node.mode === 'only') return true
  return node.kind === 'suite' && node.children.some(hasOnly)
}

function resolveModes(suite, anyOnly, insideOnly) {
  for (const child of suite.children) {
    let mode = child.mode
    if (mode === 'only') mode = 'run'
    else if (suite.mode === 'skip' || suite.mode === 'todo') mode = suite.mode
    else if (anyOnly && !insideOnly && child.mode !== 'only') {
      mode = child.kind === 'suite' && hasOnly(child) ? 'run' : 'skip'
    }
    const childInsideOnly = insideOnly || child.mode === 'only'
    child.mode = mode
    if (child.kind === 'suite') resolveModes(child, anyOnly, childInsideOnly)
  }
}

function countRunnable(node) {
  if (node.kind === 'test') return node.mode === 'run' ? 1 : 0
  if (node.mode !== 'run') return 0
  return node.children.reduce((n, c) => n + countRunnable(c), 0)
}

async function runHook(h, args, what) {
  return withTimeout(() => h.fn(...args), h.timeout, `Hook ${what}`)
}

async function runBeforeEach(suite, ctx, cleanups) {
  if (suite.parent) await runBeforeEach(suite.parent, ctx, cleanups)
  for (const h of suite.hooks.beforeEach) {
    const r = await runHook(h, [ctx, suite], 'beforeEach')
    if (typeof r === 'function') cleanups.push(r)
  }
}

async function runAfterEach(suite, ctx) {
  for (const h of [...suite.hooks.afterEach].reverse()) await runHook(h, [ctx, suite], 'afterEach')
  if (suite.parent) await runAfterEach(suite.parent, ctx)
}

function resetExpectState(name) {
  setState(
    {
      assertionCalls: 0,
      isExpectingAssertions: false,
      isExpectingAssertionsError: null,
      expectedAssertionsNumber: null,
      expectedAssertionsNumberErrorGen: null,
      currentTestName: name
    },
    expect
  )
}

async function runTest(t) {
  const name = fullName(t)
  if (t.mode !== 'run') {
    skipped++
    console.log(`- ${name}${t.mode === 'todo' ? ' (todo)' : ' (skipped)'}`)
    return
  }
  const errors = []
  const task = { name: t.name, fullTestName: name, promises: undefined, onFinished: undefined }
  const ctx = {
    task,
    expect,
    skip: () => {
      throw new SkipSignal('skipped')
    },
    onTestFinished: (f) => (task.onFinished ??= []).push(f),
    onTestFailed: (f) => (task.onFailed ??= []).push(f)
  }
  currentTest = task
  clearAllMocks() // vitest's default `clearMocks: true`
  resetExpectState(name)
  const cleanups = []
  let skippedHere = false
  try {
    await runBeforeEach(t.parent, ctx, cleanups)
    await withTimeout(
      async () => {
        await t.fn(ctx)
        if (task.promises) {
          const settled = await Promise.allSettled(task.promises)
          const errs = settled.filter((r) => r.status === 'rejected').map((r) => r.reason)
          if (errs.length) throw errs
        }
      },
      t.timeout,
      'Test'
    )
    const s = getState(expect)
    if (s.expectedAssertionsNumber !== null && s.assertionCalls !== s.expectedAssertionsNumber) {
      throw s.expectedAssertionsNumberErrorGen()
    }
    if (s.isExpectingAssertions === true && s.assertionCalls === 0) throw s.isExpectingAssertionsError
  } catch (e) {
    if (e instanceof SkipSignal) skippedHere = true
    else errors.push(e)
  }
  try {
    await runAfterEach(t.parent, ctx)
    for (const c of cleanups.reverse()) await withTimeout(c, HOOK_TIMEOUT, 'Hook cleanup')
  } catch (e) {
    errors.push(e)
  }
  for (const f of [...(task.onFinished ?? [])].reverse()) {
    try {
      await f(ctx)
    } catch (e) {
      errors.push(e)
    }
  }
  if (errors.length && task.onFailed) {
    for (const f of task.onFailed) {
      try {
        await f(ctx)
      } catch (e) {
        errors.push(e)
      }
    }
  }
  currentTest = null
  if (skippedHere && errors.length === 0) {
    skipped++
    console.log(`- ${name} (skipped)`)
    return
  }
  report(errors.length === 0, name, errors)
}

function failAll(node, error) {
  if (node.kind === 'test') {
    if (node.mode === 'run') report(false, fullName(node), [error])
    return
  }
  for (const c of node.children) failAll(c, error)
}

async function runSuite(s) {
  if (countRunnable(s) === 0) {
    for (const c of s.children) {
      if (c.kind === 'test') await runTest(c)
      else await runSuite(c)
    }
    return
  }
  const afterAllCleanups = []
  let setupError = null
  try {
    for (const h of s.hooks.beforeAll) {
      const r = await runHook(h, [s], 'beforeAll')
      if (typeof r === 'function') afterAllCleanups.push(r)
    }
  } catch (e) {
    setupError = e
  }
  if (setupError) failAll(s, setupError)
  else {
    for (const c of s.children) {
      if (c.kind === 'test') await runTest(c)
      else await runSuite(c)
    }
  }
  const teardownErrors = []
  for (const h of [...s.hooks.afterAll].reverse()) {
    try {
      await runHook(h, [s], 'afterAll')
    } catch (e) {
      teardownErrors.push(e)
    }
  }
  for (const c of afterAllCleanups.reverse()) {
    try {
      await withTimeout(c, HOOK_TIMEOUT, 'Hook cleanup')
    } catch (e) {
      teardownErrors.push(e)
    }
  }
  if (teardownErrors.length) {
    report(false, `${fullName(s) || '(file)'} [afterAll]`, teardownErrors)
  }
}

const unhandled = []
function onUnhandled(e) {
  unhandled.push(e)
}

export async function __runCollectedTests() {
  if (started) return
  started = true
  const hasProcessEvents = typeof process === 'object' && typeof process.on === 'function'
  if (hasProcessEvents) {
    process.on('unhandledRejection', onUnhandled)
    process.on('uncaughtException', onUnhandled)
  }
  const start = realNow()
  try {
    await collect(root)
    resolveModes(root, hasOnly(root), false)
    await runSuite(root)
  } catch (e) {
    report(false, '(collect)', [e])
  }
  // Let late rejections from the last test surface before reporting.
  await new Promise((r) => realSetTimeout(r, 0))
  for (const e of unhandled) report(false, '(unhandled error)', [e])
  if (vi.isFakeTimers() || fakingDate) vi.useRealTimers()
  console.log(
    `${passed} passed, ${failed} failed${skipped ? `, ${skipped} skipped` : ''} (${realNow() - start} ms)`
  )
  console.log(`RESULT ${passed} ${failed}`)
  if (typeof process === 'object' && process) {
    process.exitCode = failed > 0 ? 1 : 0
    // vitest ends the worker when the file is done, whatever handles the code left open.
    if (typeof process.exit === 'function') {
      const t = realSetTimeout(() => process.exit(), 200)
      t?.unref?.()
    }
  }
}

// bundle.mjs appends a call to this after the test file's top level.
globalThis.__rustronVitestShimRun = __runCollectedTests

export default { describe, it, test, suite, expect, vi, vitest, beforeAll, afterAll, beforeEach, afterEach }
