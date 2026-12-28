'use strict'
// Lets linux.mjs drive a real HML AppImage. builds.mjs puts this file in a copy of one and has it
// run before HML's own main script, which it then loads. It is never part of a normal package, and
// without HML_CHAIN_DIR it does nothing.
//
// It writes what happens to <HML_CHAIN_DIR>/journal, one JSON line each, and answers requests on
// <HML_CHAIN_DIR>/<pid>.sock: one JSON line in, one out. A secret never goes to either; they get
// its SHA-256.
const { createHash } = require('node:crypto')
const fs = require('node:fs')
const { join } = require('node:path')
const { hmlChainMain } = require('./package.json')

const dir = process.env.HML_CHAIN_DIR
if (dir) observe()
if (dir && process.env.HML_CHAIN_STALL) {
  // An app that never gets as far as a window.
  journal('stalled')
  setInterval(() => {}, 60_000)
} else {
  require(hmlChainMain)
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
    quit() {
      setImmediate(() => app.quit())
    },
    relaunch() {
      app.relaunch()
      setImmediate(() => app.quit())
    },
    /** From now on the process stays for `seconds` after its last `quit` handler. */
    delayExit({ seconds }) {
      app.on('quit', () => {
        journal('exit-delayed')
        require('node:child_process').execFileSync('sleep', [String(seconds)])
      })
    },
    register({ scheme }) {
      return app.setAsDefaultProtocolClient(scheme)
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
        answer = { value: (await requests[request](params)) ?? null }
      } catch (error) {
        answer = { error: String(error?.message ?? error) }
      }
      connection.end(JSON.stringify(answer) + '\n')
    })
  })
  server.on('error', (error) => journal('hook-failed', { message: error.message }))
  const socket = join(dir, `${process.pid}.sock`)
  // The Electron HML that KarUI's brings back can have its process id.
  fs.rmSync(socket, { force: true })
  server.listen(socket, () => journal('listening'))
}
