'use strict'
// Lets linux.mjs and windows.mjs drive a real, packaged HML. builds.mjs and windows-builds.mjs put
// this file in it and have it run before HML's own main script, which it then loads. It is never part
// of a normal package, and without a folder it does nothing: HML_CHAIN_DIR, or on Windows, where an
// installer starts HML without our environment, `hmlChainDir` in the app's package.json.
//
// It writes what happens to <folder>/journal, one JSON line each, and answers requests on
// <folder>/<pid>.sock, or \\.\pipe\hml-chain-<pid> on Windows: one JSON line in, one out. A secret
// never goes to either; they get its SHA-256.
const { createHash } = require('node:crypto')
const fs = require('node:fs')
const { dirname, join } = require('node:path')

const isWindows = process.platform === 'win32'
// Beside this file, or above the `resources` it is in.
const root = fs.existsSync(join(__dirname, 'package.json')) ? __dirname : dirname(__dirname)
const { hmlChainMain, hmlChainDir } = require(join(root, 'package.json'))
const dir = process.env.HML_CHAIN_DIR || hmlChainDir
const PIPES = '\\\\.\\pipe\\'
if (dir) observe()
if (dir && process.env.HML_CHAIN_STALL) {
  // An app that never gets as far as a window.
  journal('stalled')
  setInterval(() => {}, 60_000)
} else {
  require(join(root, hmlChainMain))
}

function journal(event, more) {
  const line = { event, pid: process.pid, at: Date.now(), ...more }
  fs.appendFileSync(join(dir, 'journal'), JSON.stringify(line) + '\n')
}

/** The other processes that got HML's lock and didn't release it: those that use the data folder. */
function othersWithLock() {
  const file = join(dir, 'journal')
  const lines = fs.existsSync(file) ? fs.readFileSync(file, 'utf8').split('\n').filter(Boolean) : []
  const holders = new Set()
  for (const { event, got, pid } of lines.map((line) => JSON.parse(line))) {
    if (event === 'lock' && got) holders.add(pid)
    if (event === 'release') holders.delete(pid)
  }
  holders.delete(process.pid)
  // KarUI can't ask whether a process runs, but Windows removes its pipe with it.
  if (isWindows) {
    const pipes = new Set(fs.readdirSync(PIPES))
    return [...holders].filter((pid) => pipes.has(`hml-chain-${pid}`))
  }
  return [...holders].filter((pid) => {
    try {
      return !/^State:\s+[ZX]/m.test(fs.readFileSync(`/proc/${pid}/status`, 'utf8'))
    } catch {
      return false
    }
  })
}

function observe() {
  const { app, BrowserWindow, ipcMain, safeStorage } = require('electron')
  const engine = process.versions.karui === undefined ? 'electron' : 'karui'
  journal('start', { engine, version: app.getVersion(), argv: process.argv.slice(1), beside: othersWithLock() })

  // Whoever has the lock uses the data folder.
  const requestLock = app.requestSingleInstanceLock.bind(app)
  app.requestSingleInstanceLock = (...args) => {
    const got = requestLock(...args)
    journal('lock', { got, beside: othersWithLock() })
    return got
  }
  // After its last `quit` listener an app has done its writes, though it runs for some moments more.
  const { emit } = app
  app.emit = function (event, ...args) {
    const had = emit.call(this, event, ...args)
    if (event === 'quit') journal('release')
    return had
  }
  const releaseLock = app.releaseSingleInstanceLock.bind(app)
  app.releaseSingleInstanceLock = () => {
    journal('release')
    releaseLock()
  }
  // An `hml` command that has the lock until this file is there.
  const hold = process.argv.includes('--cli') && process.env.HML_CHAIN_HOLD
  if (hold) {
    const whenReady = app.whenReady.bind(app)
    app.whenReady = async () => {
      while (!fs.existsSync(hold)) await new Promise((done) => setTimeout(done, 25))
      return whenReady()
    }
  }
  app.on('second-instance', (_event, argv) => journal('second-instance', { argv }))
  app.on('will-quit', () => journal('will-quit'))

  // HML's answers to its page: calling one is what a click on its button does.
  const handlers = new Map()
  const handle = ipcMain.handle.bind(ipcMain)
  ipcMain.handle = (channel, handler) => {
    handlers.set(channel, handler)
    return handle(channel, handler)
  }
  // KarUI has no `browser-window-created`.
  const { loadFile } = BrowserWindow.prototype
  BrowserWindow.prototype.loadFile = function (...file) {
    const { webContents } = this
    webContents.on('did-finish-load', () => journal('loaded'))
    // Of HML's messages to its page only the kinds the cases wait for, without their text.
    const send = webContents.send.bind(webContents)
    webContents.send = (channel, ...args) => {
      const message = args[0]
      if (channel === 'hml:event' && message.type.startsWith('nexus-')) journal(message.type)
      if (typeof message?.status === 'string') journal('update', { status: message.status, version: message.version, message: message.message })
      return send(channel, ...args)
    }
    return loadFile.apply(this, file)
  }

  const requests = {
    invoke({ channel, args = [] }) {
      const handler = handlers.get(channel)
      if (!handler) throw new Error(`HML answers no ${channel}`)
      const frame = {}
      return handler({ sender: { mainFrame: frame }, senderFrame: frame }, ...args)
    },
    // Once the answer is gone: a `quit` handler can block this process, and on Windows its pipes with it.
    quit(_params, connection) {
      connection.once('close', () => app.quit())
    },
    relaunch(_params, connection) {
      app.relaunch()
      connection.once('close', () => app.quit())
    },
    /** From now on the process stays for `seconds` after its last `quit` handler. */
    delayExit({ seconds }) {
      app.on('quit', () => {
        journal('exit-delayed')
        // Windows' `timeout` needs a console. The first ping goes out at once. It can outlive the app, so
        // it must not run in the install folder.
        const [program, args] = isWindows ? ['ping.exe', ['-n', String(seconds + 1), '127.0.0.1']] : ['sleep', [String(seconds)]]
        require('node:child_process').execFileSync(program, args, { stdio: 'ignore', cwd: '/' })
      })
    },
    register({ scheme }) {
      return app.setAsDefaultProtocolClient(scheme)
    },
    /** Whether `host` can be reached from here. */
    reach({ host }) {
      return new Promise((done) => {
        const connection = require('node:net').connect({ host, port: 443, timeout: 5000 })
        const say = (reached) => (connection.destroy(), done(reached))
        connection.on('connect', () => say(true)).on('error', () => say(false)).on('timeout', () => say(false))
      })
    },
    storage() {
      return { available: safeStorage.isEncryptionAvailable(), backend: safeStorage.getSelectedStorageBackend() }
    },
    encrypt({ file, text }) {
      fs.writeFileSync(file, safeStorage.encryptString(text), { mode: 0o600 })
    },
    /** The SHA-256 of the secret in `file`; null when it can't be decrypted. */
    decrypt({ file }) {
      let text
      try {
        text = safeStorage.decryptString(fs.readFileSync(file))
      } catch {
        return null
      }
      return createHash('sha256').update(text).digest('hex')
    }
  }
  if (process.argv.includes('--cli')) return
  const server = require('node:net').createServer((connection) => {
    let text = ''
    connection.setEncoding('utf8')
    connection.on('error', () => {})
    connection.on('data', async (chunk) => {
      text += chunk
      if (!text.endsWith('\n')) return
      let answer
      try {
        const { request, ...params } = JSON.parse(text)
        answer = { value: (await requests[request](params, connection)) ?? null }
      } catch (error) {
        answer = { error: String(error?.message ?? error) }
      }
      connection.end(JSON.stringify(answer) + '\n')
    })
  })
  server.on('error', (error) => journal('hook-failed', { message: error.message }))
  const socket = isWindows ? `${PIPES}hml-chain-${process.pid}` : join(dir, `${process.pid}.sock`)
  // The Electron HML that KarUI's brings back can have its process id.
  if (!isWindows) fs.rmSync(socket, { force: true })
  server.listen(socket, () => journal('listening'))
}
