// The cases of linux.mjs. Each gets a session of its own with a user's data in it.
import assert from 'node:assert/strict'
import { constants, copyFileSync, existsSync, mkdirSync, readFileSync, readdirSync, realpathSync } from 'node:fs'
import { createConnection } from 'node:net'
import { basename, dirname, join } from 'node:path'
import { FEED_PORT, PUBLISHED } from './builds.mjs'
import { dataFolder, hashOf, hmlProcesses, isolatedSession, serveFeed, sha256, snapshot, waitFor } from './lib.mjs'
import { newSecrets, seedProfile } from './seed-profile.mjs'

const CHECK = 'hml:update:check'
const RESTART = 'hml:update:restart'

/** One case's session, the user's data in it, and what is done in it. */
class Chain {
  static async open(context, wallet) {
    const chain = new Chain()
    Object.assign(chain, context)
    chain.session = await isolatedSession({ root: `/tmp/${++context.count.sessions}`, wallet, fakes: context.fakes })
    chain.apps = join(chain.session.home, 'Apps')
    mkdirSync(chain.apps)
    seedProfile(chain.session.home)
    chain.secrets = []
    return chain
  }

  /** Puts the AppImage `from` in the user's folder as `name`, or its own. */
  install(from, name = basename(from)) {
    const file = join(this.apps, name)
    copyFileSync(from, file, constants.COPYFILE_FICLONE)
    return file
  }

  installed() {
    return readdirSync(this.apps).sort()
  }

  /** What there is to say about a case that waits in vain. */
  state() {
    const running = hmlProcesses().map(({ pid, args }) => `${pid} ${basename(args[0])} ${args.slice(1).join(' ')}`)
    const journal = this.session.journal().slice(-12).map(({ at, ...event }) => JSON.stringify(event))
    const output = this.session.output().split('\n').slice(-15)
    return [`running: ${running.join(', ') || 'none'}`, `installed: ${this.installed().join(', ')}`, 'last events:', ...journal, 'last output:', ...output].join('\n    ')
  }

  waitFor(fn, what, ms) {
    return waitFor(fn, ms, () => `${what}\n    ${this.state()}`)
  }

  /** Waits until exactly one HML runs, that of `engine` and `version`, with its page loaded. */
  async one(engine, version) {
    const what = `one running HML, ${engine} ${version}`
    const pid = await this.waitFor(() => {
      const running = hmlProcesses()
      if (running.length !== 1) return false
      const events = this.session.journal().filter((event) => event.pid === running[0].pid)
      const start = events.find(({ event }) => event === 'start')
      return start?.engine === engine && start.version === version && events.some(({ event }) => event === 'loaded') && running[0].pid
    }, what)
    if (engine === 'karui') await this.waitFor(() => this.launches().running.length === 0, `the first frame of KarUI ${version}`)
    assert.deepEqual(hmlProcesses().map((process) => process.pid), [pid], what)
    return pid
  }

  /** What KarUI has on record about its launches. */
  launches() {
    return JSON.parse(readFileSync(join(this.session.env.XDG_CACHE_HOME, 'karui/hml/launch.json'), 'utf8'))
  }

  async start(file, engine, version, args, env) {
    this.session.start(file, args, env)
    return this.one(engine, version)
  }

  /** Has the running HML find `version` in the feed's folder `feed` and download it. */
  async download(pid, feed, version) {
    this.feed.dir = feed
    const downloaded = () => this.session.journal('update').find((event) => event.pid === pid && event.status === 'downloaded')
    // Its own check at the start may be under way or over.
    await this.waitFor(async () => {
      const last = this.session.journal('update').findLast((event) => event.pid === pid)
      if (!last || ['none', 'error'].includes(last.status)) await this.session.ask(pid, 'invoke', { channel: CHECK })
      return downloaded()
    }, `HML to download ${version}`)
    assert.equal(downloaded().version, version)
  }

  /** "Restart to update", as the button does it. */
  restart(pid) {
    return this.session.ask(pid, 'invoke', { channel: RESTART })
  }

  async updateByRestart(pid, feed, engine, version) {
    await this.download(pid, feed, version)
    await this.restart(pid)
    const next = await this.one(engine, version)
    assert.notEqual(next, pid)
    return next
  }

  async quit(pid) {
    await this.session.ask(pid, 'quit')
    await this.waitFor(() => hmlProcesses().length === 0, 'HML to quit')
  }

  /** Has the running HML encrypt new secrets where HML keeps them. */
  async writeSecrets(pid, secrets = newSecrets(this.session.home)) {
    for (const { file, text } of secrets) await this.session.ask(pid, 'encrypt', { file, text })
    this.secrets.push(...secrets)
  }

  /** The running HML can decrypt every secret, and says so to its user. */
  async checkSecrets(pid) {
    const unread = []
    for (const { name, file, text } of this.secrets) {
      if ((await this.session.ask(pid, 'decrypt', { file })) !== sha256(text)) unread.push(name)
    }
    assert.deepEqual(unread, [], 'secrets that do not decrypt')
  }

  /** What must be true of any session, whatever was done in it. */
  checkAlways({ dialogs = 0 } = {}) {
    const overlaps = this.session.journal('lock').filter(({ got, beside }) => got && beside.length)
    assert.deepEqual(overlaps, [], 'an HML opened the data folder while another one used it')
    assert.deepEqual(this.session.journal('hook-failed'), [])
    const shown = this.session.standIns().filter((line) => /^(kdialog|zenity|xmessage) /.test(line))
    assert.equal(shown.length, dialogs, `dialogs: ${shown.join('; ')}`)
    const said = this.session.output() + JSON.stringify(this.session.journal()) + this.session.standIns().join('\n')
    const password = this.session.walletState().entries.map((entry) => entry.password)
    const told = [...this.secrets.map(({ text }) => text), ...password].filter((text) => said.includes(text))
    assert.equal(told.length, 0, 'a secret or key is in the output')
  }
}

export const CASES = {
  async 'restart-versioned'(open) {
    const chain = await open()
    const { first, second, published } = chain.builds
    let pid = await chain.start(chain.install(published), 'electron', PUBLISHED)
    pid = await chain.updateByRestart(pid, first, 'karui', '1.90.0')
    assert.deepEqual(chain.installed(), ['hml-1.90.0.AppImage'])
    pid = await chain.updateByRestart(pid, second, 'karui', '1.90.1')
    assert.deepEqual(chain.installed(), ['hml-1.90.1.AppImage'])
    assert.equal(hashOf(join(chain.apps, 'hml-1.90.1.AppImage')), hashOf(join(second, 'hml-1.90.1.AppImage')))
    // From the mount, which ends with the app that asks for it.
    await chain.session.ask(pid, 'relaunch')
    await chain.waitFor(() => !hmlProcesses().some((process) => process.pid === pid), 'the old app to end')
    assert.notEqual(await chain.one('karui', '1.90.1'), pid)
    chain.checkAlways()
  }
}

/** Fails unless this runs in the sandbox, where neither the network nor the user's files are. */
async function checkSandbox(realHome) {
  const devices = readFileSync('/proc/net/dev', 'utf8').split('\n').slice(2).map((line) => line.split(':')[0].trim()).filter(Boolean)
  assert.deepEqual(devices, ['lo'], 'the network devices')
  for (const host of ['1.1.1.1', 'github.com', 'thunderstore.io']) {
    const reached = await new Promise((done) => {
      const connection = createConnection({ host, port: 443, timeout: 5000 })
      connection.on('connect', () => done(true)).on('error', () => done(false)).on('timeout', () => done(false))
    })
    assert.equal(reached, false, `${host} can be reached`)
  }
  for (const name of ['.config', '.cache', '.local/share/applications', '.local/bin', 'AppImages']) {
    assert.ok(!existsSync(join(realHome, name)), `${name} of the real home folder is there`)
  }
  assert.deepEqual(readdirSync('/run/user'), [], 'the real session')
}

/** Runs the cases called `only`; whether all passed. */
export async function runCases({ only, builds, fakes, realHome }) {
  await checkSandbox(realHome)
  const context = { builds, fakes, count: { sessions: 0 }, feed: await serveFeed(builds.first, FEED_PORT) }
  let failed = 0
  for (const name of only) {
    const start = Date.now()
    const opened = []
    const open = async (wallet) => {
      const chain = await Chain.open(context, wallet)
      opened.push(chain)
      return chain
    }
    let failure
    try {
      await CASES[name](open)
    } catch (error) {
      failure = error
    }
    try {
      for (const { session } of opened) await session.close()
    } catch (error) {
      failure ??= error
    }
    Object.assign(context.feed, { dir: builds.first, damage: false, requests: [] })
    const seconds = ((Date.now() - start) / 1000).toFixed(1)
    console.log(`${failure ? 'FAIL' : 'ok'} ${name} (${seconds} s)`)
    if (failure) {
      failed += 1
      console.log(`  ${failure.message}`)
      console.log(failure.stack.split('\n').filter((line) => line.includes('cases.mjs')).slice(0, 4).join('\n'))
    }
  }
  context.feed.close()
  return failed === 0
}
