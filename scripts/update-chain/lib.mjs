// What the update-chain tests are made of: a feed, a desktop session of their own, the apps in it,
// and what is in an HML data folder. `isolatedSession` and what it returns are for Linux, and only
// for the sandbox of sandbox.sh; the rest works anywhere.
import { execFileSync, spawn } from 'node:child_process'
import { createHash } from 'node:crypto'
import { chmodSync, existsSync, mkdirSync, openSync, closeSync, readFileSync, readdirSync, readlinkSync, rmSync, statSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:http'
import { createConnection } from 'node:net'
import { basename, join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'
import { fileURLToPath } from 'node:url'

/** For anything an app does. Slow CI runners need most of it, in the cases with two old apps. */
export const PATIENCE = 90_000

/**
 * Calls `fn` until it returns something truthy, which is returned. After `ms` it throws, with `what`
 * was missing (a text, or a function that returns one) and the last error of `fn`.
 */
export async function waitFor(fn, ms = PATIENCE, what = 'a condition') {
  const deadline = Date.now() + ms
  for (;;) {
    let failure
    try {
      const value = await fn()
      if (value) return value
    } catch (error) {
      failure = error
    }
    if (Date.now() > deadline) {
      const missing = typeof what === 'function' ? what() : what
      throw new Error(`waited ${ms / 1000} s for ${missing}${failure ? ` (${failure.message})` : ''}`)
    }
    await sleep(25)
  }
}

export const sha256 = (data) => createHash('sha256').update(data).digest('hex')

/** `text` without any of `secrets`, for what goes to the terminal. */
export const redact = (text, secrets) => secrets.filter(Boolean).reduce((rest, secret) => rest.replaceAll(secret, '[secret]'), text)

export const hashOf = (file) => sha256(readFileSync(file))

/** Those of the paths `files` that only a KarUI build has, by the name of the file or a folder it is in. */
export const karuiFiles = (files) => files.filter((file) => file.split(/[\\/]/).some((name) => /karui|-rescue|-host(\.exe)?$|^THIRD-PARTY-LICENSES\.txt$/i.test(name)))

/** Throws unless the KarUI build whose programs are in `folder` has the licences of what is in it. */
export function checkLicences(folder) {
  const file = join(folder, 'THIRD-PARTY-LICENSES.txt')
  if (!existsSync(file)) throw new Error('the installed KarUI has no THIRD-PARTY-LICENSES.txt')
  if (!statSync(file).size) throw new Error('THIRD-PARTY-LICENSES.txt of the installed KarUI is empty')
}

/** Those of a feed's `requests` that an HML on the default channel has no reason for. */
export const strayRequests = (requests) => requests.filter((name) => !/^(latest(-linux)?\.yml|hml-\d+\.\d+\.\d+(\.AppImage|-setup\.exe(\.blockmap)?))$/.test(name))

/**
 * The steps of the lists below the line `heading` of a Markdown text, each on one line, up to the next heading
 * or line that is a bold text with a colon.
 */
export function stepsBelow(text, heading) {
  const steps = []
  // Whether what isn't indented still belongs to the last step.
  let goesOn = false
  const lines = text.split('\n')
  const at = lines.indexOf(heading)
  for (const line of at === -1 ? [] : lines.slice(at + 1)) {
    if (/^(#+ |\*\*.*:\*\*$)/.test(line)) break
    const step = /^(?:\d+[.)]|[-*+]) +(.*)/.exec(line)?.[1]
    if (step !== undefined) steps.push([step])
    else if (steps.length && line.trim() && (goesOn || /^\s/.test(line))) steps.at(-1).push(line)
    goesOn = step !== undefined || (goesOn && line.trim() !== '')
  }
  if (!steps.length) throw new Error(`no steps below ${heading}`)
  return steps.map((lines) => lines.join(' ').trim().replace(/\s+/g, ' '))
}

/** The parts of a `Range` header, as [first, last] pairs. */
const partsOf = (range) => range.slice('bytes='.length).split(',').map((part) => part.trim().split('-').map(Number))

/**
 * Serves the files of `dir` on 127.0.0.1, with ranges, as GitHub does. `feed.dir` may be changed.
 * `feed.damage` makes every download differ from its checksum. `feed.requests` has the names asked for.
 */
export async function serveFeed(dir, port = 0) {
  const feed = { dir, damage: false, requests: [] }
  const server = createServer((request, response) => {
    const name = basename(decodeURIComponent(new URL(request.url, 'http://feed').pathname))
    const file = join(feed.dir, name)
    feed.requests.push(name)
    if (!name || !existsSync(file)) return void response.writeHead(404).end()
    const data = readFileSync(file)
    // In a copy, and in every part, as a differential download takes only some.
    const damaged = (part) => {
      if (!feed.damage || name.endsWith('.yml')) return part
      const copy = Buffer.from(part)
      copy[copy.length >> 1] ^= 0xff
      return copy
    }
    const { range } = request.headers
    if (!range) return void response.writeHead(200, { 'Content-Length': data.length, 'Accept-Ranges': 'bytes' }).end(damaged(data))
    const parts = partsOf(range).map(([from, to = data.length - 1]) => ({ from, to: Math.min(to, data.length - 1) }))
    const rangeOf = ({ from, to }) => `bytes ${from}-${to}/${data.length}`
    const bytesOf = ({ from, to }) => damaged(data.subarray(from, to + 1))
    if (parts.length === 1) {
      const body = bytesOf(parts[0])
      return void response.writeHead(206, { 'Content-Range': rangeOf(parts[0]), 'Content-Length': body.length }).end(body)
    }
    const head = (part) => Buffer.from(`\r\n--part\r\nContent-Type: application/octet-stream\r\nContent-Range: ${rangeOf(part)}\r\n\r\n`)
    const body = Buffer.concat([...parts.flatMap((part) => [head(part), bytesOf(part)]), Buffer.from('\r\n--part--\r\n')])
    response.writeHead(206, { 'Content-Type': 'multipart/byteranges; boundary=part', 'Content-Length': body.length }).end(body)
  })
  await new Promise((done, fail) => server.once('error', fail).listen(port, '127.0.0.1', done))
  feed.url = `http://127.0.0.1:${server.address().port}`
  feed.close = () => {
    server.close()
    server.closeAllConnections()
  }
  return feed
}

/** HML's data folder of the user whose home folder is `home`. */
export const dataFolder = (home) => join(home, process.platform === 'win32' ? 'AppData/Roaming/hml' : '.config/hml')

/**
 * The hash of every file an update must leave as it is, by its path in HML's data folder: settings,
 * profiles, mods and encrypted secrets.
 */
export function snapshot(home) {
  const folder = dataFolder(home)
  const files = {}
  const add = (path) => {
    const full = join(folder, path)
    if (!existsSync(full)) return
    if (statSync(full).isFile()) files[path] = hashOf(full)
    else for (const name of readdirSync(full).sort()) add(`${path}/${name}`)
  }
  for (const name of readdirSync(folder).sort()) {
    if (['games', 'secrets'].includes(name) || name.endsWith('.json')) add(name)
  }
  return files
}

/** Starts the AppImage `file`. What it and everything it starts say goes to `env.HML_CHAIN_DIR/output`. */
export function startApp(file, env, args = []) {
  const output = openSync(join(env.HML_CHAIN_DIR, 'output'), 'a')
  const child = spawn(file, args, { env, cwd: env.HOME, stdio: ['ignore', output, output] })
  closeSync(output)
  const exit = new Promise((done) => {
    child.on('error', (error) => done(error))
    child.on('exit', (code, signal) => done(code ?? signal))
  })
  return { pid: child.pid, exit }
}

const mounts = () => lines('/proc/self/mounts').map((line) => line.split(' '))

const lines = (file) => (existsSync(file) ? readFileSync(file, 'utf8').split('\n').filter(Boolean) : [])

/** The live processes, except this one and those it is started by. */
function processes() {
  const found = []
  const own = new Set(['1', String(process.pid), String(process.ppid)])
  for (const pid of readdirSync('/proc')) {
    if (!/^\d+$/.test(pid) || own.has(pid)) continue
    try {
      const state = /^State:\s+(\S)/m.exec(readFileSync(`/proc/${pid}/status`, 'utf8'))[1]
      if (state === 'Z' || state === 'X') continue
      const args = readFileSync(`/proc/${pid}/cmdline`, 'utf8').split('\0').slice(0, -1)
      let exe = ''
      try {
        exe = readlinkSync(`/proc/${pid}/exe`).replace(/ \(deleted\)$/, '')
      } catch {
        // A process of Chromium's sandbox.
      }
      found.push({ pid: Number(pid), args, exe })
    } catch {
      // It has just ended.
    }
  }
  return found
}

export const SANDBOX = fileURLToPath(new URL('sandbox.sh', import.meta.url))

/**
 * Whether these are the sandbox's: the arguments of the `first` process, where /proc/self leads, and
 * this process's `pid`. sandbox.sh is the first process of its PID namespace and of no other, and /proc
 * has to be that namespace's, as its numbers are what gets killed.
 */
export const isSandbox = ({ first, self, pid }) => first[0] === 'sh' && first[1] === SANDBOX && self === String(pid)

function requireSandbox() {
  const first = readFileSync('/proc/1/cmdline', 'utf8').split('\0')
  if (!isSandbox({ first, self: readlinkSync('/proc/self'), pid: process.pid })) {
    throw new Error('this is not in the sandbox of sandbox.sh, and a session ends every process it sees: use linux.mjs')
  }
}

/** Kills every process in the sandbox but this program. Returns those there were. */
export function killAll() {
  requireSandbox()
  const left = processes()
  for (const { pid } of left) {
    try {
      process.kill(pid, 'SIGKILL')
    } catch {
      // It has just ended.
    }
  }
  return left
}

/** HML's main processes, of either engine, without those of `hml --cli`. */
export const hmlProcesses = () =>
  // Chromium's processes have their whole command line in the first argument.
  processes().filter(({ args, exe }) => ['hml', 'hml-host'].includes(basename(exe)) && !args.includes('--cli') && !/ --type=/.test(args.join(' ')))

export const isRunning = (pid) => processes().some((process) => process.pid === pid)

const STAND_INS = {
  // Nothing may leave the session.
  'xdg-open': 'exit 0',
  'xdg-settings': 'exit 0',
  // As xdg-mime does on a desktop it doesn't know, for the one thing HML and KarUI ask.
  'xdg-mime': `list="$XDG_CONFIG_HOME/mimeapps.list"
case "$1" in
  default) printf '[Default Applications]\\n%s=%s\\n' "$3" "$2" > "$list" ;;
  query) sed -n "s|^$3=||p" "$list" 2>/dev/null ;;
esac`,
  // Dialogs that nobody answers.
  kdialog: 'exit 1',
  zenity: 'exit 1',
  xmessage: 'exit 1'
}

async function startBus(folder) {
  const config = join(folder, 'bus.conf')
  // No service directories: nothing is ever started on it.
  writeFileSync(
    config,
    `<busconfig><type>session</type><listen>unix:path=${folder}/bus</listen><auth>EXTERNAL</auth>
<policy context="default"><allow send_destination="*" eavesdrop="true"/><allow eavesdrop="true"/><allow own="*"/></policy></busconfig>`
  )
  spawn('dbus-daemon', [`--config-file=${config}`, '--nofork'], { stdio: 'ignore', env: { PATH: process.env.PATH } })
  await waitFor(() => existsSync(join(folder, 'bus')), 20_000, 'the private D-Bus')
  return `unix:path=${folder}/bus`
}

async function startCage(env) {
  const info = join(env.XDG_RUNTIME_DIR, 'display')
  spawn('cage', ['--', 'sh', '-c', `echo "$WAYLAND_DISPLAY" > '${info}'; exec sleep infinity`], {
    stdio: 'ignore',
    env: { ...env, WLR_BACKENDS: 'headless', WLR_RENDERER: 'pixman', WLR_LIBINPUT_NO_DEVICES: '1', WLR_HEADLESS_OUTPUTS: '1' }
  })
  return waitFor(() => existsSync(info) && readFileSync(info, 'utf8').trim(), 20_000, "cage's display")
}

const DESKTOPS = {
  kwallet: { XDG_CURRENT_DESKTOP: 'KDE', KDE_SESSION_VERSION: '6', KDE_FULL_SESSION: 'true' },
  'secret-service': { XDG_CURRENT_DESKTOP: 'GNOME' }
}

/**
 * A desktop session in `root`, a new folder with a short path (sockets are in it): home folder,
 * D-Bus, Wayland display and a fake `wallet`, `kwallet` or `secret-service`. Only one can be open.
 */
export async function isolatedSession({ root, wallet = 'kwallet', fakes }) {
  requireSandbox()
  const home = join(root, 'home')
  const [bin, run, tmp, chain] = ['bin', 'run', 'tmp', 'chain'].map((name) => join(root, name))
  for (const folder of [bin, tmp, chain, join(home, '.config'), join(home, '.cache'), join(home, '.local/share')]) mkdirSync(folder, { recursive: true })
  mkdirSync(run, { mode: 0o700 })
  for (const [name, script] of Object.entries(STAND_INS)) {
    writeFileSync(join(bin, name), `#!/bin/sh\nprintf '%s\\n' "${name} $*" >> '${chain}/stand-ins'\n${script}\n`, { mode: 0o755 })
  }
  const env = {
    PATH: `${bin}:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin`,
    LANG: 'C.UTF-8',
    HOME: home,
    TMPDIR: tmp,
    XDG_CONFIG_HOME: join(home, '.config'),
    XDG_CACHE_HOME: join(home, '.cache'),
    XDG_DATA_HOME: join(home, '.local/share'),
    XDG_STATE_HOME: join(home, '.local/state'),
    XDG_RUNTIME_DIR: run,
    XDG_SESSION_TYPE: 'wayland',
    ...DESKTOPS[wallet],
    DBUS_SYSTEM_BUS_ADDRESS: 'unix:path=/nonexistent',
    HML_CHAIN_DIR: chain
  }
  // The same graphics everywhere: Mesa's software Vulkan.
  const icds = '/usr/share/vulkan/icd.d'
  const software = existsSync(icds) && readdirSync(icds).find((name) => /^lvp_icd\.(x86_64\.)?json$/.test(name))
  if (!software) throw new Error("Mesa's software Vulkan driver (lvp_icd) is not installed")
  env.VK_DRIVER_FILES = join(icds, software)

  let walletProcess
  const session = {
    home,
    env,
    /** The fake's file: its entries and the calls made. Has the wallet's password; never print it. */
    walletState: () => JSON.parse(readFileSync(join(root, 'wallet.json'), 'utf8')),
    /** Starts the fake wallet again, with what it had. */
    async restartWallet(...options) {
      if (walletProcess) {
        walletProcess.kill('SIGKILL')
        await waitFor(() => !isRunning(walletProcess.pid), 10_000, 'the old fake wallet to end')
      }
      walletProcess = spawn(fakes, ['--address', env.DBUS_SESSION_BUS_ADDRESS, `--${wallet}`, '--state', join(root, 'wallet.json'), ...options], { stdio: ['pipe', 'pipe', 'ignore'] })
      let said = ''
      walletProcess.stdout.on('data', (text) => (said += text))
      await waitFor(() => said.includes('ready'), 20_000, 'the fake wallet')
    },
    start: (file, args = [], more = {}) => startApp(file, { ...env, ...more }, args),
    /** What the hooks wrote: every event so far, or those called `event`. */
    journal(event) {
      const all = lines(join(chain, 'journal')).map((line) => JSON.parse(line))
      return event ? all.filter((entry) => entry.event === event) : all
    },
    /** Asks the hook in the HML with process id `pid`. */
    ask: (pid, request, params = {}) => ask(join(chain, `${pid}.sock`), { request, ...params }),
    /** The stand-ins' calls, a line each. */
    standIns: () => lines(join(chain, 'stand-ins')),
    output: () => (existsSync(join(chain, 'output')) ? readFileSync(join(chain, 'output'), 'utf8') : ''),
    /** Ends everything in the sandbox but this program: all of it was started for this session. */
    async close() {
      requireSandbox()
      await waitFor(
        () => killAll().length === 0,
        20_000,
        () => `these to end: ${processes().map(({ pid, args }) => `${pid} ${args[0]}`).join(', ')}`
      )
      // The mounts of AppImages that were killed.
      for (const [, mount] of mounts().filter(([, mount]) => mount.startsWith(`${root}/`))) {
        execFileSync('/usr/bin/fusermount3', ['-u', '-z', mount], { stdio: ['ignore', 'ignore', 'pipe'] })
      }
      makeWritable(root)
      rmSync(root, { recursive: true, force: true })
    }
  }
  try {
    env.DBUS_SESSION_BUS_ADDRESS = await startBus(run)
    await session.restartWallet()
    env.WAYLAND_DISPLAY = await startCage(env)
    return session
  } catch (error) {
    await session.close()
    throw error
  }
}

/** Gives folders back the right to remove what is in them; the read-only ones are a case's. */
function makeWritable(folder) {
  chmodSync(folder, 0o755)
  for (const entry of readdirSync(folder, { withFileTypes: true })) if (entry.isDirectory()) makeWritable(join(folder, entry.name))
}

function ask(socket, request) {
  return new Promise((done, fail) => {
    const connection = createConnection(socket)
    let text = ''
    connection.setEncoding('utf8')
    connection.setTimeout(PATIENCE, () => connection.destroy(new Error(`no answer to ${request.request}`)))
    connection.on('connect', () => connection.write(JSON.stringify(request) + '\n'))
    connection.on('data', (chunk) => (text += chunk))
    connection.on('error', fail)
    connection.on('close', () => {
      if (!text) return fail(new Error(`the app ended before it answered ${request.request}`))
      const { value, error } = JSON.parse(text)
      return error === undefined ? done(value) : fail(new Error(`${request.request}: ${error}`))
    })
  })
}
