// Runs HML in Electron and records where the key elements of each parity screen are laid out
// (crates/karui-host/tests/parity.rs compares them with KarUI's).
//
//   node scripts/parity/electron-bounds.mjs --electron <bin> --app <stage/electron> \
//     --profile <dir> --screens <screens.json> --out <out.json> [--shots <dir>]
//
// <profile> is a throwaway world made by hml-interact's prepare.mjs for the same <stage>: what is
// launched is <profile>/app, whose entry.js answers the main process's `fetch` from fixtures and
// refuses its sockets. The renderer's own requests resolve no host (--host-resolver-rules).
// Writes {screen: {element: {x, y, w, h} | null}} to --out, each element's computed
// {fontSize, lineHeight} in px to <out>.text.json, and the results of the checks of the
// karui branch's adaptations (the same session) to <out>.adaptations.json.
//
// Only a private display and bus: KARUI_PARITY_RUNTIME names the headless session's runtime dir,
// and XDG_RUNTIME_DIR and the D-Bus address must be inside it. The DevTools port is Chromium's
// pick (--remote-debugging-port=0, read from DevToolsActivePort), and only the Electron started
// here is stopped.
import { spawn } from 'node:child_process'
import { mkdirSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

/**
 * The first element under `root`, in document order, that `find` describes, or null. The meaning
 * of each kind is hml_rig's: `text` and `exact` are about an element's own text nodes (contains,
 * or equal once trimmed), `placeholder`, `title` and `bench` (data-bench) are equal attributes,
 * `{tag, classHas}` a tag whose class attribute contains the string, and `{switch}` the button
 * nearest around the text `switch` (hml_rig's `toggle_near`). Self-contained: it is sent to the page
 * as source.
 */
export function findInDocument(root, find) {
  const ownText = (el) =>
    Array.from(el.childNodes)
      .filter((n) => n.nodeType === 3)
      .map((n) => n.textContent)
      .join('')
  const elements = (el) => Array.from(el.childNodes).filter((n) => n.nodeType === 1)
  const firstButton = (el) => {
    for (const child of elements(el)) {
      const found = child.tagName.toLowerCase() === 'button' ? child : firstButton(child)
      if (found) return found
    }
    return null
  }
  const matches = (el) => {
    if (find.text !== undefined) return ownText(el).includes(find.text)
    if (find.exact !== undefined) return ownText(el).trim() === find.exact
    if (find.placeholder !== undefined) return el.getAttribute('placeholder') === find.placeholder
    if (find.title !== undefined) return el.getAttribute('title') === find.title
    if (find.bench !== undefined) return el.getAttribute('data-bench') === find.bench
    if (find.switch !== undefined) return ownText(el).trim() === find.switch
    if (find.tag !== undefined) {
      return el.tagName.toLowerCase() === find.tag && (el.getAttribute('class') ?? '').includes(find.classHas)
    }
    throw new Error(`unknown find ${JSON.stringify(find)}`)
  }
  const parents = new Map()
  const stack = [root]
  while (stack.length) {
    const el = stack.pop()
    if (el !== root && matches(el)) {
      if (find.switch === undefined) return el
      for (let row = parents.get(el); row; row = parents.get(row)) {
        const button = firstButton(row)
        if (button) return button
      }
      return null
    }
    const children = elements(el)
    for (let i = children.length - 1; i >= 0; i--) {
      parents.set(children[i], el)
      stack.push(children[i])
    }
  }
  return null
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms))

function options(argv) {
  const usage =
    'usage: node electron-bounds.mjs --electron <bin> --app <stage/electron> --profile <dir> --screens <json> --out <json> [--shots <dir>]'
  const out = {}
  for (let i = 0; i < argv.length; i += 2) {
    const name = argv[i]?.replace(/^--/, '')
    if (!['electron', 'app', 'profile', 'screens', 'out', 'shots'].includes(name) || argv[i + 1] === undefined) {
      console.error(usage)
      process.exit(2)
    }
    out[name] = resolve(argv[i + 1])
  }
  for (const name of ['electron', 'app', 'profile', 'screens', 'out']) {
    if (!out[name]) {
      console.error(usage)
      process.exit(2)
    }
  }
  return out
}

/** Refuses to start anything unless the display and bus are the headless session's own. */
function requirePrivateSession() {
  const env = process.env
  const runtime = env.KARUI_PARITY_RUNTIME
  const refuse = (why) => {
    throw new Error(`refusing to start Electron: ${why}`)
  }
  if (!runtime) refuse('KARUI_PARITY_RUNTIME is not set')
  if (env.XDG_RUNTIME_DIR !== runtime) refuse('XDG_RUNTIME_DIR is not the private one')
  if (!env.DBUS_SESSION_BUS_ADDRESS?.startsWith(`unix:path=${runtime}/`)) refuse('the D-Bus address is not the private one')
  if (!env.DISPLAY || !env.WAYLAND_DISPLAY) refuse('no private display')
  console.error(
    `session: DISPLAY=${env.DISPLAY} WAYLAND_DISPLAY=${env.WAYLAND_DISPLAY} DBUS_SESSION_BUS_ADDRESS=${env.DBUS_SESSION_BUS_ADDRESS}`
  )
}

/** One CDP session with the app's page. */
class Page {
  static async open(url) {
    const ws = new WebSocket(url)
    await new Promise((ok, fail) => {
      ws.addEventListener('open', ok, { once: true })
      ws.addEventListener('error', () => fail(new Error(`cannot connect to ${url}`)), { once: true })
    })
    return new Page(ws)
  }

  constructor(ws) {
    this.ws = ws
    this.id = 0
    this.pending = new Map()
    this.errors = []
    ws.addEventListener('message', (m) => {
      const msg = JSON.parse(m.data)
      if (msg.method === 'Runtime.exceptionThrown') this.errors.push(msg.params.exceptionDetails.exception?.description)
      const wait = this.pending.get(msg.id)
      if (!wait) return
      this.pending.delete(msg.id)
      if (msg.error) wait.fail(new Error(`${wait.method}: ${msg.error.message}`))
      else wait.ok(msg.result)
    })
    ws.addEventListener('close', () => {
      for (const wait of this.pending.values()) wait.fail(new Error('the DevTools connection closed'))
      this.pending.clear()
    })
  }

  send(method, params = {}) {
    // A closed socket drops what is sent without an error: the promise would never settle, and
    // node would exit 0 with nothing written once Electron is gone.
    if (this.ws.readyState !== WebSocket.OPEN) return Promise.reject(new Error(`${method}: the DevTools connection is closed`))
    const id = ++this.id
    return new Promise((ok, fail) => {
      this.pending.set(id, { ok, fail, method })
      this.ws.send(JSON.stringify({ id, method, params }))
    })
  }

  async eval(expression) {
    const r = await this.send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true })
    if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text)
    return r.result.value
  }

  /** The border box of what `find` describes, or null when there is none or it has no box. */
  bounds(find) {
    return this.eval(`(() => {
      const el = (${findInDocument})(document.body, ${JSON.stringify(find)})
      if (!el || el.getClientRects().length === 0) return null
      const r = el.getBoundingClientRect()
      return r.width > 0 && r.height > 0 ? { x: r.x, y: r.y, w: r.width, h: r.height } : null
    })()`)
  }

  /** The computed font size and line height, in px, of what `find` describes; null when there
   * is none, and a null line height when it is `normal`. */
  textMetrics(find) {
    return this.eval(`(() => {
      const el = (${findInDocument})(document.body, ${JSON.stringify(find)})
      if (!el) return null
      const s = getComputedStyle(el)
      return { fontSize: parseFloat(s.fontSize), lineHeight: parseFloat(s.lineHeight) || null }
    })()`)
  }

  async until(what, check, ms = 30000) {
    const end = Date.now() + ms
    for (;;) {
      const value = await check()
      if (value) return value
      if (Date.now() > end) throw new Error(`timed out waiting for ${what}`)
      await sleep(50)
    }
  }

  wait(find) {
    return this.until(JSON.stringify(find), () => this.bounds(find))
  }

  /** Waits for every animation and transition that ends to have ended. */
  async settle() {
    await sleep(300)
    await this.eval(`document.fonts.ready.then(() => Promise.race([
      Promise.all(document.getAnimations()
        .filter((a) => Number.isFinite(a.effect?.getComputedTiming().endTime))
        .map((a) => a.finished.catch(() => {}))),
      new Promise((r) => setTimeout(r, 3000))
    ])).then(() => true)`)
    await sleep(300)
  }

  async click(find) {
    await this.wait(find)
    await this.settle()
    const b = await this.wait(find)
    const at = { x: b.x + b.w / 2, y: b.y + b.h / 2 }
    await this.send('Input.dispatchMouseEvent', { type: 'mouseMoved', ...at })
    await this.send('Input.dispatchMouseEvent', { type: 'mousePressed', button: 'left', buttons: 1, clickCount: 1, ...at })
    await this.send('Input.dispatchMouseEvent', { type: 'mouseReleased', button: 'left', buttons: 0, clickCount: 1, ...at })
  }

  /** A key by hml_rig's name (GPUI's), with an optional `ctrl+`. */
  async key(name) {
    const ctrl = name.startsWith('ctrl+')
    const bare = ctrl ? name.slice(5) : name
    const named = {
      escape: ['Escape', 'Escape', 27],
      enter: ['Enter', 'Enter', 13, '\r'],
      tab: ['Tab', 'Tab', 9],
      backspace: ['Backspace', 'Backspace', 8],
      up: ['ArrowUp', 'ArrowUp', 38],
      down: ['ArrowDown', 'ArrowDown', 40],
      left: ['ArrowLeft', 'ArrowLeft', 37],
      right: ['ArrowRight', 'ArrowRight', 39]
    }
    const [key, code, vk, text] = named[bare] ?? [bare, `Key${bare.toUpperCase()}`, bare.toUpperCase().charCodeAt(0), bare]
    const event = { key, code, windowsVirtualKeyCode: vk, modifiers: ctrl ? 2 : 0 }
    await this.send('Input.dispatchKeyEvent', {
      ...event,
      ...(text && !ctrl ? { type: 'keyDown', text } : { type: 'rawKeyDown' })
    })
    await this.send('Input.dispatchKeyEvent', { ...event, type: 'keyUp' })
    await sleep(60)
  }

  async step(step) {
    if (step.click) return this.click(step.click)
    if (step.key) return this.key(step.key)
    if (step.type) return this.send('Input.insertText', { text: step.type })
    if (step.wait) return this.wait(step.wait)
    throw new Error(`unknown step ${JSON.stringify(step)}`)
  }

  /** A fresh page: the game grid, as a new window shows it. */
  async reload() {
    await this.eval('window.__karuiParityOld = true')
    await this.send('Page.reload')
    await this.until('the reloaded game grid', () =>
      this.eval(`!window.__karuiParityOld && !!document.querySelector('[data-bench="grid-scroll"] img, [data-bench="grid-scroll"] li')`).catch(() => false)
    )
    await this.settle()
  }

  /**
   * A fresh page that takes `engine`, Electron's own unless given, for the one it runs on (the
   * scenario app's engine-preload.js).
   */
  async useEngine(engine) {
    await this.eval(`localStorage.setItem('karui-parity-engine', ${JSON.stringify(engine ?? '')})`)
    await this.reload()
    const named = await this.eval('window.hmlEngine')
    if (named !== (engine ?? 'electron')) {
      throw new Error(`the page says it runs on ${named}, not ${engine ?? 'electron'}`)
    }
  }

  async shot(file) {
    const { data } = await this.send('Page.captureScreenshot', { format: 'png' })
    writeFileSync(file, Buffer.from(data, 'base64'))
  }
}

async function launch(opt) {
  requirePrivateSession()
  const app = join(opt.profile, 'app')
  const staged = JSON.parse(readFileSync(join(app, 'stage.json'), 'utf8')).stage
  if (realpathSync(staged) !== realpathSync(opt.app)) {
    throw new Error(`the profile's app folder runs ${staged}, not --app ${opt.app}: run prepare.mjs for that stage`)
  }
  const userData = join(opt.profile, 'hml')
  const portFile = join(userData, 'DevToolsActivePort')
  rmSync(portFile, { force: true })
  const args = [
    app,
    // Chromium's headless platform: no X or Wayland window. Through Xwayland, Ubuntu 24.04's cage
    // (0.1.5, the CI runner's) crashed in its X11 surface handling when the page reloaded after
    // the config editor screen, and Electron lost its display. Layout doesn't depend on the
    // platform: the page's size is set below (Emulation.setDeviceMetricsOverride).
    '--ozone-platform=headless',
    '--remote-debugging-port=0',
    `--user-data-dir=${userData}`,
    '--window-size=1200,780',
    '--force-device-scale-factor=1',
    '--password-store=basic',
    // No renderer request reaches the network.
    '--host-resolver-rules=MAP * ~NOTFOUND',
    '--no-proxy-server',
    '--disable-background-networking',
    '--disable-component-update',
    // GitHub's Linux runners forbid the unprivileged user namespaces Chromium's sandbox needs.
    ...(process.env.CI ? ['--no-sandbox'] : [])
  ]
  // Its own process group, so stopping it stops its helpers and nothing else.
  const child = spawn(opt.electron, args, { stdio: ['ignore', 'pipe', 'pipe'], detached: true })
  console.error(`electron pid ${child.pid}`)
  const log = []
  for (const pipe of [child.stdout, child.stderr]) {
    pipe.setEncoding('utf8')
    pipe.on('data', (text) => log.push(text))
  }
  let exited = false
  const gone = new Promise((done) =>
    child.once('exit', (code, signal) => {
      exited = true
      console.error(`electron exited (code ${code}, signal ${signal})`)
      done()
    })
  )
  const signal = (name) => {
    try {
      process.kill(-child.pid, name)
    } catch {
      // Already gone.
    }
  }
  let port = null
  const stop = async () => {
    // Asked to close over CDP first: on the headless platform a SIGTERM ends Electron with a
    // failed check (SIGTRAP, and a core dump).
    if (!exited && port) {
      try {
        const { webSocketDebuggerUrl } = await (await fetch(`http://127.0.0.1:${port}/json/version`)).json()
        const browser = await Page.open(webSocketDebuggerUrl)
        await browser.send('Browser.close').catch(() => {})
        await Promise.race([gone, sleep(5000)])
      } catch {
        // Gone already, or not answering: the signals below.
      }
    }
    if (!exited) signal('SIGTERM')
    await Promise.race([gone, sleep(5000)])
    signal('SIGKILL')
    await gone
  }
  for (const name of ['SIGTERM', 'SIGINT']) {
    process.once(name, () => {
      signal('SIGKILL')
      process.exit(1)
    })
  }

  try {
    port = await until('DevToolsActivePort', () => {
      if (exited) throw new Error('Electron exited before opening DevTools')
      try {
        return Number(readFileSync(portFile, 'utf8').split('\n')[0]) || null
      } catch {
        return null
      }
    })
    const target = await until('the app page', async () => {
      const targets = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json()
      return targets.find((t) => t.type === 'page' && t.url.startsWith('file:'))
    })
    const page = await Page.open(target.webSocketDebuggerUrl)
    await page.send('Runtime.enable')
    await page.send('Page.enable')
    // The compositor sizes the window to its output: the page's size is set here instead, to the
    // 1200x780 HML asks for.
    await page.send('Emulation.setDeviceMetricsOverride', { width: 1200, height: 780, deviceScaleFactor: 1, mobile: false })
    await page.send('Emulation.setFocusEmulationEnabled', { enabled: true })
    return { page, stop, log }
  } catch (e) {
    await stop()
    console.error(log.join(''))
    throw e
  }
}

async function until(what, check, ms = 30000) {
  const end = Date.now() + ms
  for (;;) {
    const value = await check()
    if (value) return value
    if (Date.now() > end) throw new Error(`timed out waiting for ${what}`)
    await sleep(50)
  }
}

/**
 * The karui branch's HML changes, run in Electron (they must not break it): a modal opens, Ctrl+F
 * focuses the search box, and the GitHub dialog's radios change with arrow keys.
 */
async function adaptations(page) {
  const results = {}
  const check = async (name, run) => {
    try {
      await page.reload()
      await run()
      results[name] = null
    } catch (e) {
      results[name] = String(e.message ?? e)
    }
  }
  const active = () => page.eval(`document.activeElement?.getAttribute('placeholder') ?? ''`)

  await check('modal_opens', async () => {
    await page.click({ title: 'Settings' })
    await page.wait({ exact: 'Game colors' })
    await page.settle()
    const open = await page.eval(`!!document.querySelector('dialog[open], [role="dialog"]')`)
    if (!open) throw new Error('no dialog is open')
    await page.key('escape')
    await page.until('the dialog to close', async () => !(await page.bounds({ exact: 'Game colors' })))
  })

  await check('ctrl_f_focuses_search', async () => {
    await page.wait({ placeholder: 'Search games' })
    await page.eval('document.activeElement?.blur()')
    if ((await active()) !== '') throw new Error('the search box kept focus')
    await page.key('ctrl+f')
    await page.until('the search box to take focus', async () => (await active()) === 'Search games', 5000)
  })

  await check('github_radios_arrow_keys', async () => {
    await page.click({ tag: 'button', classHas: 'aspect-[3/4]' })
    await page.click({ exact: 'Add from GitHub' })
    await page.click({ placeholder: 'https://github.com/owner/repo' })
    await page.send('Input.insertText', { text: 'https://github.com/KaruiTest/Choices' })
    await page.key('enter')
    const radios = () =>
      page.eval(`[...document.querySelectorAll('input[type="radio"]')].map((r) => [r.checked, r === document.activeElement])`)
    const expect = (what, want) =>
      page.until(what, async () => JSON.stringify(await radios()) === JSON.stringify(want), 10000).catch(async (e) => {
        throw new Error(`${e.message}: [checked, focused] is ${JSON.stringify(await radios())}`)
      })
    await page.until('the two radios', async () => (await radios()).length === 2)
    await expect('the first radio focused', [[false, true], [false, false]])
    await page.key('down')
    await expect('the second radio checked', [[false, false], [true, true]])
    await page.key('up')
    await expect('the first radio checked', [[true, true], [false, false]])
  })
  return results
}

async function main() {
  const opt = options(process.argv.slice(2))
  const screens = JSON.parse(readFileSync(opt.screens, 'utf8'))
  if (opt.shots) mkdirSync(opt.shots, { recursive: true })
  const { page, stop, log } = await launch(opt)
  try {
    const out = {}
    const text = {}
    for (const screen of screens) {
      await page.useEngine(screen.engine)
      try {
        for (const step of screen.steps) await page.step(step)
        await page.settle()
      } catch (e) {
        if (opt.shots) await page.shot(join(opt.shots, `${screen.name}-failed.png`))
        throw new Error(`${screen.name}: ${e.message}`)
      }
      out[screen.name] = {}
      text[screen.name] = {}
      for (const element of screen.elements) {
        out[screen.name][element.name] = await page.bounds(element.find)
        text[screen.name][element.name] = await page.textMetrics(element.find)
      }
      if (opt.shots) await page.shot(join(opt.shots, `${screen.name}.png`))
      console.error(`measured ${screen.name}`)
    }
    writeFileSync(opt.out, JSON.stringify(out, null, 2) + '\n')
    writeFileSync(`${opt.out}.text.json`, JSON.stringify(text, null, 2) + '\n')
    // The checks are of HML on Electron.
    await page.useEngine()
    const results = await adaptations(page)
    results.no_page_errors = page.errors.length ? page.errors.join('\n') : null
    writeFileSync(`${opt.out}.adaptations.json`, JSON.stringify(results, null, 2) + '\n')
  } catch (e) {
    console.error(`electron's output (last 100 lines):\n${log.join('').split('\n').slice(-100).join('\n')}`)
    throw e
  } finally {
    await stop()
    // entry.js's reports of anything that tried to reach the network, or threw in main.
    for (const line of log.join('').split('\n')) {
      if (line.includes('karui-interact:')) console.error(line)
    }
  }
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  // Node exits 0 when nothing is left to wait for, even with main's promise unsettled.
  process.once('beforeExit', () => {
    console.error('electron-bounds: stopped with work left (an awaited promise never settled)')
    process.exit(1)
  })
  main().then(
    () => process.exit(0),
    (e) => {
      console.error(`electron-bounds: ${e.stack ?? e}`)
      process.exit(1)
    }
  )
}
