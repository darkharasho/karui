// The cases of linux.mjs. Each gets a session of its own with a user's data in it.
import assert from 'node:assert/strict'
import { chmodSync, constants, copyFileSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, statfsSync, writeFileSync } from 'node:fs'
import { execFile, execFileSync } from 'node:child_process'
import { randomBytes } from 'node:crypto'
import { createConnection } from 'node:net'
import { basename, dirname, join } from 'node:path'
import { FEED_PORT, PUBLISHED } from './builds.mjs'
import { PATIENCE, checkLicences, dataFolder, hashOf, hmlProcesses, isRunning, isolatedSession, karuiFiles, redact, serveFeed, sha256, snapshot, stepsBelow, strayRequests, waitFor } from './lib.mjs'
import { OWNER, newSecrets, seedProfile } from './seed-profile.mjs'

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

  /** Exactly one file is installed, `build`, by its own name or `name`. */
  checkInstalled(build, name = basename(build)) {
    assert.deepEqual(this.installed(), [name])
    assert.equal(hashOf(join(this.apps, name)), hashOf(build), `${name} is not ${build}`)
  }

  /** What there is to say about a case that waits in vain. */
  state(events = 12) {
    const running = hmlProcesses().map(({ pid, args }) => `${pid} ${args.join(' ')}`)
    const journal = this.session.journal().slice(-events).map((event) => JSON.stringify(event))
    // Before it is shortened: part of a secret would not be found.
    const output = redact(this.session.output(), this.confidential()).split('\n').filter((line) => !line.startsWith('karui: image ')).slice(-15).map((line) => line.slice(0, 300))
    return [`running: ${running.join(', ') || 'none'}`, `installed: ${this.installed().join(', ')}`, 'last events:', ...journal, 'last output:', ...output].join('\n    ')
  }

  /** The secrets of this session, and the wallet's keys. */
  confidential() {
    return [...this.secrets.map(({ text }) => text), ...this.session.walletState().entries.map((entry) => entry.password)]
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
      // One process can be KarUI's HML and then the Electron one it brought back.
      const last = events.findLastIndex(({ event }) => event === 'start')
      const start = events[last]
      return start?.engine === engine && start.version === version && events.slice(last).some(({ event }) => event === 'loaded') && running[0].pid
    }, what)
    if (engine === 'karui') {
      await this.waitFor(() => this.launches().running.length === 0, `the first frame of KarUI ${version}`)
      // It runs from the AppImage's own mount.
      checkLicences(dirname(hmlProcesses().find((process) => process.pid === pid).exe))
    }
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

  /** Starts `file` after an update on quit, which must not have started it: that may show only now. */
  async startAfterQuit(file, engine, version) {
    const pid = await this.start(file, engine, version)
    assert.equal(this.session.journal('start').filter((event) => event.version === version).length, 1, `the starts of ${version}, which the user quit to install`)
    return pid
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

  /** Has the running HML look in `feed`, whose update it can't get, and waits for the `expected` error. */
  async failedUpdate(pid, feed, expected) {
    // Whatever its own check at the start came to.
    await this.waitFor(() => ['none', 'error', 'downloaded'].includes(this.session.journal('update').findLast((event) => event.pid === pid)?.status), 'the first check')
    const known = this.session.journal('update').length
    this.feed.dir = feed
    this.feed.requests.length = 0
    await this.session.ask(pid, 'invoke', { channel: CHECK })
    const { message } = await this.waitFor(() => this.session.journal('update').slice(known).find(({ status }) => status === 'error'), 'the update to fail')
    assert.match(message, expected)
    assert.ok(this.feed.requests.some((name) => name.endsWith('.AppImage')), 'the update was not even asked for')
  }

  /** Waits until an app that was asked to restart has refused, or has ended. */
  settled(pid) {
    return this.waitFor(() => !isRunning(pid) || this.session.journal('update').findLast((event) => event.pid === pid)?.status === 'error', 'the update to be refused or done')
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
    this.secrets.push(...secrets)
    for (const { file, text } of secrets) await this.session.ask(pid, 'encrypt', { file, text })
  }

  /** The running HML can decrypt every secret, and tells its user that it has them. */
  async checkSecrets(pid) {
    const unread = []
    for (const { name, file, text } of this.secrets) {
      if ((await this.session.ask(pid, 'decrypt', { file })) !== sha256(text)) unread.push(name)
    }
    assert.deepEqual(unread, [], 'secrets that do not decrypt')
    for (const channel of ['hml:ghTokenStatus', 'hml:nxStatus']) {
      const { set, encryptionAvailable } = await this.session.ask(pid, 'invoke', { channel })
      assert.deepEqual({ set, encryptionAvailable }, { set: true, encryptionAvailable: true }, channel)
    }
  }

  /** Has HML use the owner key, offline: it must not give the shared profile up. */
  syncShared(pid) {
    return this.session.ask(pid, 'invoke', { channel: 'hml:syncNow', args: [OWNER.game, OWNER.profileId] })
  }

  /** What must be true of any session, whatever was done in it. */
  checkAlways({ dialogs = 0 } = {}) {
    const overlaps = this.session.journal('lock').filter(({ got, beside }) => got && beside.length)
    assert.equal(overlaps.length, 0, `an HML opened the data folder while another one used it\n    ${this.state(40)}`)
    assert.deepEqual(this.session.journal('hook-failed'), [])
    const shown = this.session.standIns().filter((line) => /^(kdialog|zenity|xmessage) /.test(line))
    assert.equal(shown.length, dialogs, `dialogs: ${shown.join('; ')}`)
    const said = this.session.output() + JSON.stringify(this.session.journal()) + this.session.standIns().join('\n')
    const told = this.confidential().filter((text) => said.includes(text))
    assert.equal(told.length, 0, 'a secret or key is in the output')
  }
}

/** How long an old app stays after it was told to quit, in the cases about that. */
const SLOW_EXIT = 5

export const CASES = {
  async 'restart-versioned'(open) {
    const chain = await open()
    const { first, second, published } = chain.builds
    let pid = await chain.start(chain.install(published), 'electron', PUBLISHED)
    pid = await chain.updateByRestart(pid, first, 'karui', '1.90.0')
    assert.deepEqual(chain.installed(), ['hml-1.90.0.AppImage'])
    pid = await chain.updateByRestart(pid, second, 'karui', '1.90.1')
    chain.checkInstalled(join(second, 'hml-1.90.1.AppImage'))
    // From the mount, which ends with the app that asks for it.
    await chain.session.ask(pid, 'relaunch')
    await chain.waitFor(() => !isRunning(pid), 'the old app to end')
    assert.notEqual(await chain.one('karui', '1.90.1'), pid)
    chain.checkAlways()
  },

  async 'quit-custom-name'(open) {
    const chain = await open()
    const { first, second, published } = chain.builds
    const file = chain.install(published, 'hml.appimage')
    const steps = [
      { feed: first, next: '1.90.0' },
      { feed: second, next: '1.90.1' }
    ]
    let pid = await chain.start(file, 'electron', PUBLISHED)
    for (const { feed, next } of steps) {
      await chain.download(pid, feed, next)
      await chain.quit(pid)
      chain.checkInstalled(join(feed, `hml-${next}.AppImage`), 'hml.appimage')
      pid = await chain.startAfterQuit(file, 'karui', next)
    }
    chain.checkAlways()
  },

  async overlap(open) {
    // From an old app that takes long to exit, to each engine that may follow it.
    // With the name it was published with, which the update changes, and with one of the user's.
    for (const [from, to, feed, name] of [
      ['published', 'karui', 'first', 'hml.appimage'],
      ['first', 'karui', 'second', 'hml-1.90.0.AppImage'],
      ['first', 'karui', 'second', 'hml.appimage'],
      ['first', 'electron', 'back', 'hml-1.90.0.AppImage'],
      ['first', 'electron', 'back', 'hml.appimage']
    ]) {
      const chain = await open()
      const { builds, session } = chain
      const [file, ...old] = from === 'published' ? [builds.published, 'electron', PUBLISHED] : [join(builds.first, 'hml-1.90.0.AppImage'), 'karui', '1.90.0']
      const version = feed === 'first' ? '1.90.0' : '1.90.1'
      const pid = await chain.start(chain.install(file, name), ...old)
      await makeEntries(session, pid)
      await chain.download(pid, builds[feed], version)
      await session.ask(pid, 'delayExit', { seconds: SLOW_EXIT })
      // Its answer may come only when the app is over.
      chain.restart(pid).catch(() => {})
      await chain.waitFor(() => session.journal('exit-delayed').length, 'the old app to be told to quit')
      if (from === 'first') {
        // Now, while the old app is on its way out, the user opens a link and runs a command.
        assert.ok(isRunning(pid), 'the old app still runs')
        const link = nxmLink(1)
        openLink(session, link)
        const games = runCommand(session, ['games'])
        // Awaited below, unless something else fails first.
        games.catch(() => {})
        assert.ok(isRunning(pid), 'the old app still runs')
        const next = await chain.one(to, version)
        await chain.waitFor(() => linksOf(chain, next).includes(link), 'the link to reach the new app')
        const answer = await games
        // Without the lock and before the new app answers, it can only say so.
        if (answer.code === 1) assert.match(answer.stderr, /^hml: HML is running but isn't answering commands/m)
        else checkGames(answer)
      }
      const next = await chain.one(to, version)
      const over = session.journal('exit-delayed')[0].at + SLOW_EXIT * 1000
      // The one the update started runs nothing before. A link's or command's may run up to the lock.
      const [updated] = session.journal('start').filter((event) => event.pid !== pid && !event.argv.length)
      assert.ok(updated && !updated.beside.includes(pid) && updated.at >= over, 'the updated app ran its code beside the old one')
      const locks = session.journal('lock').filter((event) => event.pid !== pid && event.got)
      assert.ok(locks.some((event) => event.pid === next) && locks.every(({ at }) => at >= over), 'a new app did not wait')
      const sock = join(dataFolder(session.home), 'cli.sock')
      await chain.waitFor(() => existsSync(sock), 'the new app to answer commands')
      checkGames(await runCommand(session, ['games']))
      chain.checkAlways()
    }
  },

  async entries(open) {
    for (const env of [{}, { APPIMAGE_EXTRACT_AND_RUN: '1' }]) {
      const chain = await open()
      const { builds, session } = chain
      Object.assign(session.env, env)
      let pid = await chain.start(chain.install(builds.published), 'electron', PUBLISHED)
      await makeEntries(session, pid)
      for (const [feed, engine, version] of [['first', 'karui', '1.90.0'], ['back', 'electron', '1.90.1']]) {
        pid = await chain.updateByRestart(pid, builds[feed], engine, version)
        const file = join(chain.apps, `hml-${version}.AppImage`)
        assert.deepEqual(chain.installed(), [basename(file)])
        pid = await useEntries(chain, pid, file, engine, version)
      }
      chain.checkAlways()
    }
    for (const [image, engine] of [['hml-1.90.0.AppImage', 'karui'], ['hml-electron-1.90.0.AppImage', 'electron']]) {
      for (const how of ['restart', 'quit']) await moveEntries(open, image, engine, how)
    }
  },

  async data(open) {
    for (const wallet of ['kwallet', 'secret-service']) {
      const chain = await open(wallet)
      const { published, first, second } = chain.builds
      let pid = await chain.start(chain.install(published), 'electron', PUBLISHED)
      await chain.writeSecrets(pid)
      const before = snapshot(chain.session.home)
      const entries = chain.session.walletState().entries
      assert.equal(Object.keys(before).length, 1 + 3 + 3 * 4, 'the files of the seeded profile')
      for (const [feed, version] of [[first, '1.90.0'], [second, '1.90.1']]) {
        pid = await chain.updateByRestart(pid, feed, 'karui', version)
        await chain.checkSecrets(pid)
        await chain.syncShared(pid)
        assert.deepEqual(snapshot(chain.session.home), before, `the files after the update to ${version}`)
      }
      assert.ok(sameKeys(chain.session.walletState().entries, entries), 'the key in the wallet changed')
      chain.checkAlways()
    }
  },

  async 'locked-wallet'(open) {
    for (const wallet of ['kwallet', 'secret-service']) {
      const chain = await open(wallet)
      const { session } = chain
      const { published, first } = chain.builds
      let pid = await chain.start(chain.install(published), 'electron', PUBLISHED)
      await chain.writeSecrets(pid)
      const before = snapshot(session.home)
      await session.restartWallet('--locked')
      const { entries, calls } = session.walletState()
      pid = await chain.updateByRestart(pid, first, 'karui', '1.90.0')
      assert.equal((await session.ask(pid, 'storage')).available, false)
      for (const { file } of chain.secrets) assert.equal(await session.ask(pid, 'decrypt', { file }), null)
      await assert.rejects(session.ask(pid, 'encrypt', { file: join(session.home, 'new.bin'), text: 'x' }), /not available/)
      await chain.syncShared(pid)
      assert.ok(sameKeys(session.walletState().entries, entries), 'the wallet changed while it was locked')
      const wrote = session.walletState().calls.slice(calls.length).filter((call) => /^(writePassword|createFolder|renameEntry|removeEntry|CreateItem|CreateCollection|Delete|SetSecret)\(/.test(call))
      assert.deepEqual(wrote, [], 'KarUI tried to write to the locked wallet')
      assert.deepEqual(snapshot(session.home), before, 'the files while the wallet was locked')

      await chain.quit(pid)
      await session.restartWallet()
      pid = await chain.start(join(chain.apps, 'hml-1.90.0.AppImage'), 'karui', '1.90.0')
      await chain.checkSecrets(pid)
      assert.deepEqual(snapshot(session.home), before, 'the files after the wallet was unlocked')
      chain.checkAlways()
    }
  },

  async 'back-by-offer'(open) {
    const accept = { KARUI_RESCUE_ANSWER: 'install' }
    const reasons = {
      async 'no Vulkan driver'(chain, file) {
        chain.session.start(file, [], { ...accept, VK_DRIVER_FILES: '/nonexistent' })
        return 'no working graphics driver'
      },
      async 'two undrawn launches'(chain, file) {
        for (const n of [1, 2]) {
          chain.session.start(file, [], { HML_CHAIN_STALL: '1' })
          const { pid } = await chain.waitFor(() => chain.session.journal('stalled')[n - 1], `launch ${n}, which draws nothing`)
          process.kill(pid, 'SIGKILL')
          await chain.waitFor(() => !isRunning(pid), 'it to end')
        }
        chain.session.start(file, [], accept)
        return 'it ended twice before its window opened'
      },
      async 'a host that cannot load'(chain, file) {
        copyFileSync(chain.builds.broken, file)
        chain.session.start(file, [], accept)
        return "it doesn't work with this system"
      }
    }
    for (const [reason, launch] of Object.entries(reasons)) {
      const chain = await open()
      const { builds, session } = chain
      let pid = await chain.start(chain.install(builds.published), 'electron', PUBLISHED)
      await chain.writeSecrets(pid)
      const before = snapshot(session.home)
      await chain.quit(pid)
      rmSync(join(chain.apps, `hml-${PUBLISHED}.AppImage`))
      const file = chain.install(join(builds.first, 'hml-1.90.0.AppImage'))
      chain.feed.dir = builds.first
      const said = await launch(chain, file)
      pid = await chain.one('electron', '1.90.0')
      assert.ok(session.output().includes(said), `${reason}: the offer says why`)
      chain.checkInstalled(join(builds.first, 'hml-electron-1.90.0.AppImage'), 'hml-1.90.0.AppImage')
      await chain.checkSecrets(pid)
      chain.feed.requests.length = 0
      pid = await chain.updateByRestart(pid, builds.second, 'electron', '1.90.1')
      assert.ok(chain.feed.requests.includes('electron-linux.yml') && !chain.feed.requests.includes('latest-linux.yml'), 'it follows the electron channel')
      chain.checkInstalled(join(builds.second, 'hml-electron-1.90.1.AppImage'))
      await chain.checkSecrets(pid)
      assert.deepEqual(snapshot(session.home), before)
      chain.checkAlways()
    }
  },

  // What everybody gets while Electron is the default: KarUI must not show in any of it.
  async 'stays-on-electron'(open) {
    for (const [wallet, ...ways] of [['kwallet', 'restart', 'quit'], ['secret-service', 'quit', 'restart']]) {
      const chain = await open(wallet)
      const { builds, feed, session } = chain
      let pid = await chain.start(chain.install(builds.published), 'electron', PUBLISHED)
      await makeEntries(session, pid)
      await chain.writeSecrets(pid)
      const before = snapshot(session.home)
      const { entries } = session.walletState()
      for (const [i, [name, version]] of [['plain', '1.90.0'], ['back', '1.90.1']].entries()) {
        const image = `hml-${version}.AppImage`
        const file = join(chain.apps, image)
        if (ways[i] === 'restart') {
          pid = await chain.updateByRestart(pid, builds[name], 'electron', version)
        } else {
          await chain.download(pid, builds[name], version)
          await chain.quit(pid)
          // The published one leaves this to the next start.
          if (name === 'back') assert.deepEqual(entriesOf(session), [file, file], 'the entries before the next start')
          pid = await chain.startAfterQuit(file, 'electron', version)
        }
        const where = `after the update to ${version} by ${ways[i]}`
        chain.checkInstalled(join(builds[name], image))
        assert.ok(feed.requests.includes(image), `${image} was not asked for`)
        await checkPlain(chain, pid)
        await chain.checkSecrets(pid)
        await chain.syncShared(pid)
        pid = await useEntries(chain, pid, file, 'electron', version)
        assert.deepEqual(snapshot(session.home), before, `the files ${where}`)
        assert.ok(sameKeys(session.walletState().entries, entries), `the key in the wallet changed ${where}`)
      }
      await checkPlain(chain, pid)
      chain.checkAlways()
    }
  },

  async 'by-hand'(open) {
    for (const [wallet, newFirst] of [['kwallet', false], ['secret-service', true]]) {
      const chain = await open(wallet)
      const { builds, session } = chain
      checkReadme(builds.readme)
      let old = chain.install(builds.published)
      let pid = await chain.start(old, 'electron', PUBLISHED)
      await makeEntries(session, pid)
      await chain.writeSecrets(pid)
      const before = snapshot(session.home)
      const { entries } = session.walletState()
      for (const engine of ['karui', 'electron']) {
        const build = join(builds.first, `hml-${engine}-1.90.0.AppImage`)
        const where = `after changing to ${engine}${newFirst ? ', with the new one started first' : ''}`
        pid = await changeByHand(chain, { pid, old, build, engine, newFirst })
        const file = join(chain.apps, basename(build))
        chain.checkInstalled(build)
        await chain.checkSecrets(pid)
        await chain.syncShared(pid)
        pid = await useEntries(chain, pid, file, engine, '1.90.0')
        assert.deepEqual(entriesNaming(session, basename(old)), [], `what still names the old file ${where}`)
        assert.equal(entriesNaming(session, basename(file)).length, 2, `the entries ${where}`)
        assert.deepEqual(snapshot(session.home), before, `the files ${where}`)
        assert.ok(sameKeys(session.walletState().entries, entries), `the key in the wallet changed ${where}`)
        old = file
      }
      chain.checkAlways()
    }
  },

  async 'back-secret'(open) {
    for (const wallet of ['kwallet', 'secret-service']) {
      // With a key that Electron made, and with one that KarUI made.
      for (const start of ['electron', 'karui']) {
        const chain = await open(wallet)
        const { published, first, back } = chain.builds
        let pid
        if (start === 'electron') {
          pid = await chain.start(chain.install(published), 'electron', PUBLISHED)
          await chain.writeSecrets(pid)
          pid = await chain.updateByRestart(pid, first, 'karui', '1.90.0')
          const file = join(chain.session.home, 'written-by-karui.bin')
          await chain.writeSecrets(pid, [{ name: "KarUI's secret", file, text: randomBytes(32).toString('hex') }])
        } else {
          pid = await chain.start(chain.install(join(first, 'hml-1.90.0.AppImage')), 'karui', '1.90.0')
          await chain.writeSecrets(pid)
        }
        const before = snapshot(chain.session.home)
        pid = await chain.updateByRestart(pid, back, 'electron', '1.90.1')
        await chain.checkSecrets(pid)
        assert.deepEqual(snapshot(chain.session.home), before)
        chain.checkAlways()
      }
    }
  },

  async 'back-for-all'(open) {
    // By then the default channel has Electron again, and the other two have what they always had.
    for (const [installed, engine, next] of [
      ['hml-1.90.0.AppImage', 'karui', 'electron'],
      ['hml-karui-1.90.0.AppImage', 'karui', 'karui'],
      ['hml-electron-1.90.0.AppImage', 'electron', 'electron']
    ]) {
      const chain = await open()
      const { first, back } = chain.builds
      const pid = await chain.start(chain.install(join(first, installed)), engine, '1.90.0')
      await chain.updateByRestart(pid, back, next, '1.90.1')
      chain.checkInstalled(join(back, installed.replace('1.90.0', '1.90.1')))
      chain.checkAlways()
    }
  },

  async 'bad-download'(open) {
    await spoilUpdates(open, {
      corrupted: {
        async spoil(chain, pid, feed) {
          chain.feed.damage = true
          await chain.failedUpdate(pid, feed, /sha512 checksum mismatch/)
          chain.feed.damage = false
        }
      },
      'full disk while downloading': {
        small: ['cache'],
        async spoil(chain, pid, feed) {
          fillDisk(20 << 20)
          await chain.failedUpdate(pid, feed, /ENOSPC/)
        }
      },
      // The usual layout: HML and the cache are on one disk.
      'full disk while installing': {
        small: ['cache', 'apps'],
        async spoil(chain, pid, feed, version) {
          await chain.download(pid, feed, version)
          fillDisk(1 << 20)
          await chain.restart(pid)
        }
      },
      'read-only folder': {
        async spoil(chain, pid, feed, version) {
          await chain.download(pid, feed, version)
          chmodSync(chain.apps, 0o555)
          await chain.restart(pid)
        }
      }
    })
    for (const [image, engine] of [['hml-1.90.0.AppImage', 'karui'], ['hml-electron-1.90.0.AppImage', 'electron']]) {
      for (const how of ['restart', 'quit']) await installWithoutRoom(open, image, engine, how)
    }
  },

  async nxm(open) {
    const chain = await open()
    const { session } = chain
    const file = chain.install(join(chain.builds.first, 'hml-1.90.0.AppImage'))
    let pid = await chain.start(file, 'karui', '1.90.0')
    await session.ask(pid, 'invoke', { channel: 'hml:nxRegisterHandler' })
    assert.deepEqual(handlerOf(session), [file, '%u'])
    const [running, closed] = [nxmLink(1), nxmLink(2)]
    openLink(session, running)
    await chain.waitFor(() => linksOf(chain, pid).includes(running), 'the link to reach the running HML')
    await chain.waitFor(() => session.journal('nexus-failed').length === 1, 'HML to take the link up')
    assert.equal(await chain.one('karui', '1.90.0'), pid)
    await chain.quit(pid)
    openLink(session, closed)
    pid = await chain.one('karui', '1.90.0')
    assert.ok(linksOf(chain, pid).includes(closed), 'the link starts HML')
    await chain.waitFor(() => session.journal('nexus-failed').length === 2, 'HML to take the link up')

    // When HML is closed and an `hml` command has the data folder: HML opens once that is done.
    await session.ask(pid, 'invoke', { channel: 'hml:installCli' })
    await chain.quit(pid)
    const [meanwhile, go] = [nxmLink(3), join(session.home, 'go')]
    const games = runCommand(session, ['games'], { HML_CHAIN_HOLD: go })
    games.catch(() => {})
    const isCommand = (event) => event.pid === session.journal('start').find(({ argv }) => argv.includes('--cli')).pid
    await chain.waitFor(() => session.journal('lock').some((event) => isCommand(event) && event.got), 'the command to run')
    openLink(session, meanwhile)
    await chain.waitFor(() => session.journal('second-instance').some(isCommand), 'the link to reach the command')
    writeFileSync(go, '')
    checkGames(await games)
    pid = await chain.one('karui', '1.90.0')
    assert.ok(linksOf(chain, pid).includes(meanwhile), 'the link that came during a command')

    // What an app gets that leaves the registration to KarUI.
    assert.equal(await session.ask(pid, 'register', { scheme: 'hml-chain' }), true)
    assert.equal(handlerOf(session, 'hml-chain')[0], file)
    const other = 'hml-chain://hello'
    openLink(session, other)
    await chain.waitFor(() => linksOf(chain, pid).includes(other), "a link by KarUI's own registration to reach HML")
    chain.checkAlways()

    await openAfterMove(open, 'hml-1.90.0.AppImage', 'karui')
    await openAfterMove(open, 'hml-electron-1.90.0.AppImage', 'electron')
  }
}

/** The file each of HML's two entries starts. */
const entriesOf = (session) => [handlerOf(session)[0], /^exec '(.*)' --cli/m.exec(readFileSync(commandOf(session), 'utf8'))[1]]

/** Has the running HML make both entries. */
async function makeEntries(session, pid) {
  for (const channel of ['hml:nxRegisterHandler', 'hml:installCli']) await session.ask(pid, 'invoke', { channel })
}

/**
 * Waits until both entries start `file`, whose HML runs as `pid`, and uses them: the command with HML
 * running and closed, then a link, which opens it. Returns the new process id.
 */
async function useEntries(chain, pid, file, engine, version) {
  const { session } = chain
  await chain.waitFor(() => entriesOf(session).every((program) => program === file), 'both entries to start the new file')
  for (const running of [true, false]) {
    if (!running) await chain.quit(pid)
    checkGames(await runCommand(session, ['games']), { unpacks: 'APPIMAGE_EXTRACT_AND_RUN' in session.env })
  }
  const link = nxmLink(version)
  openLink(session, link)
  const next = await chain.one(engine, version)
  await chain.waitFor(() => linksOf(chain, next).includes(link), 'the link to reach the new app')
  return next
}

/** HML's README on changing the engine by hand on Linux, a line each; `image` and `old` are its names for the files. */
const README_STEPS = (image, old) => [
  'Close HML.',
  `Download \`${image}\`.`,
  "Make it executable. In your file manager, right-click the file, open **Properties** and allow it to run as a program (the wording differs between desktops). Or run this in a terminal, in the file's folder: " + `\`chmod +x ${image}\``,
  `Delete ${old}.`,
  'Start the new one.'
]
const README_NEW_FIRST = 'So delete the old one first. If you started the new one first, close HML, delete the old file and start HML again.'

/** Fails if HML's README has other steps than `changeByHand` takes. */
function checkReadme(readme) {
  assert.deepEqual(stepsBelow(readme, '**Linux, to the beta:**'), README_STEPS('hml-karui-<version>.AppImage', 'your old HML AppImage'), "the README's steps to the beta")
  assert.deepEqual(stepsBelow(readme, '**Linux, back to Electron:**'), README_STEPS('hml-electron-<version>.AppImage', 'the KarUI AppImage'), "the README's steps back")
  assert.ok(readme.replace(/\s+/g, ' ').includes(README_NEW_FIRST), 'the README says something else about starting the new one first')
}

/**
 * Has the user change from the AppImage `old`, which runs as `pid`, to `build`, as HML's README says; or,
 * with `newFirst`, start the new one before the old one is deleted. Returns the new process id.
 */
async function changeByHand(chain, { pid, old, build, engine, newFirst }) {
  const { session } = chain
  // "Close HML."
  await chain.quit(pid)
  // "Download `hml-karui-<version>.AppImage`." A browser makes no file executable.
  const file = chain.install(build)
  chmodSync(file, 0o644)
  // "Make it executable. [...] run this in a terminal, in the file's folder: `chmod +x hml-karui-<version>.AppImage`"
  execFileSync('chmod', ['+x', basename(file)], { cwd: chain.apps })
  if (newFirst) {
    // "If you started the new one first, close HML,"
    const early = await chain.start(file, engine, '1.90.0')
    assert.deepEqual(entriesOf(session), [old, old], 'the entries while the old file is there')
    await chain.quit(early)
  }
  // "Delete your old HML AppImage."
  rmSync(old)
  // "Start the new one."
  return chain.start(file, engine, '1.90.0')
}

/** The files that desktops and shells look in, with the text `name` in them. */
function entriesNaming(session, name) {
  const { home } = session
  const files = ['.local/bin', '.local/share', '.config/autostart'].filter((folder) => existsSync(join(home, folder)))
    .flatMap((folder) => readdirSync(join(home, folder), { recursive: true, withFileTypes: true }))
    .filter((entry) => entry.isFile()).map((entry) => join(entry.parentPath, entry.name))
  return [...files, join(home, '.config/mimeapps.list')].filter((file) => readFileSync(file).includes(name))
}

/** The Electron HML that runs as `pid` has nothing of KarUI's in it, left nothing of it and follows the default channel. */
async function checkPlain(chain, pid) {
  const { feed, session } = chain
  const { exe } = hmlProcesses().find((process) => process.pid === pid)
  const files = readdirSync(dirname(exe), { recursive: true })
  assert.ok(files.includes('resources/app.asar'), 'these are not the files of the running HML')
  assert.deepEqual(karuiFiles(files), [], "KarUI's files in the installed HML")
  // Again if a folder goes away meanwhile.
  const left = await chain.waitFor(() => readdirSync(session.home, { recursive: true }), "the files in the user's folder")
  assert.deepEqual(karuiFiles(left), [], "KarUI's files in the user's folder")

  // What was asked by this version is not told from what the last one asked, so it has to ask again.
  const states = () => session.journal('update').filter((event) => event.pid === pid)
  await chain.waitFor(() => ['none', 'error'].includes(states().at(-1)?.status), 'the first check')
  assert.deepEqual(strayRequests(feed.requests), [], 'what else was asked of the feed until now')
  feed.requests.length = 0
  const known = states().length
  await session.ask(pid, 'invoke', { channel: CHECK })
  await chain.waitFor(() => states().slice(known).some(({ status }) => status === 'none'), 'the running HML to find no update')
  assert.deepEqual(feed.requests, ['latest-linux.yml'], 'what the running HML asks of the feed')
  assert.deepEqual(session.journal('start').filter(({ engine }) => engine !== 'electron'), [], 'KarUI ran')
}

/** An update that renames `image` of 1.90.0 changes both entries before the old HML has ended. */
async function moveEntries(open, image, engine, how) {
  const chain = await open()
  const { first, second } = chain.builds
  const { session } = chain
  const pid = await chain.start(chain.install(join(first, image)), engine, '1.90.0')
  await makeEntries(session, pid)
  await chain.download(pid, second, '1.90.1')
  const file = join(chain.apps, image.replace('1.90.0', '1.90.1'))
  if (how === 'restart') {
    await session.ask(pid, 'delayExit', { seconds: 2 })
    chain.restart(pid).catch(() => {})
    await chain.waitFor(() => session.journal('exit-delayed').length, 'the old app to be told to quit')
    const entries = entriesOf(session)
    assert.ok(isRunning(pid) && session.journal('start').length === 1, 'the old app is still the only one')
    assert.deepEqual(entries, [file, file])
  } else {
    await chain.quit(pid)
    assert.deepEqual(entriesOf(session), [file, file])
    checkGames(await runCommand(session, ['games']))
    const link = nxmLink(1)
    openLink(session, link)
    assert.ok(linksOf(chain, await chain.one(engine, '1.90.1')).includes(link), 'the link starts the new file')
  }
  chain.checkAlways()
}

/**
 * HML is opened while an `hml` command has the lock whose own AppImage an update removed meanwhile.
 * The command must open the new one, `image`, which it can't be told the path of by `electron`.
 */
async function openAfterMove(open, image, engine) {
  const chain = await open()
  const { session } = chain
  const { first } = chain.builds
  const old = chain.install(join(first, 'hml-1.90.0.AppImage'), 'old.AppImage')
  const pid = await chain.start(old, 'karui', '1.90.0')
  await makeEntries(session, pid)
  await chain.quit(pid)
  const go = join(session.home, 'go')
  const games = runCommand(session, ['games'], { HML_CHAIN_HOLD: go })
  games.catch(() => {})
  await chain.waitFor(() => session.journal('lock').filter(({ got }) => got).length === 2, 'the command to have the lock')
  const file = chain.install(join(first, image), 'new.AppImage')
  rmSync(old)
  // On KarUI the command is told. If not, it goes by the entry, as the update leaves it.
  if (engine === 'electron') writeFileSync(commandOf(session), readFileSync(commandOf(session), 'utf8').replace(old, file))
  const link = nxmLink(1)
  session.start(file, [link])
  await chain.waitFor(() => session.journal('second-instance').length, 'the link to reach the command')
  writeFileSync(go, '')
  checkGames(await games)
  assert.ok(linksOf(chain, await chain.one(engine, '1.90.0')).includes(link), 'the link that came during the command')
  chain.checkAlways()
}

const SMALL_DISK = '/tmp/small-disk'
/** What fills it. */
const BALLAST = join(SMALL_DISK, 'ballast')

/**
 * Updates the published HML to KarUI, and KarUI to KarUI, spoiling it in each of `ways`: `spoil` does
 * that, with HML (`apps`) or its `cache` on the small disk. A working HML must be left.
 */
async function spoilUpdates(open, ways) {
  for (const [from, feedName, version] of [['published', 'first', '1.90.0'], ['first', 'second', '1.90.1']]) {
    for (const [way, { small = [], spoil }] of Object.entries(ways)) {
      const chain = await open()
      const { builds, session } = chain
      const [image, ...old] = from === 'published' ? [builds.published, 'electron', PUBLISHED] : [join(builds.first, 'hml-1.90.0.AppImage'), 'karui', '1.90.0']
      emptyFolder(SMALL_DISK)
      if (small.includes('cache')) session.env.XDG_CACHE_HOME = SMALL_DISK
      if (small.includes('apps')) chain.apps = SMALL_DISK
      const pid = await chain.start(chain.install(image), ...old)
      await spoil(chain, pid, builds[feedName], version)
      const where = `${old.join(' ')}, ${way}`
      await chain.settled(pid)
      const left = chain.installed().filter((name) => /\.AppImage$/.test(name))
      assert.equal(left.length, 1, `${where}: no HML is left`)
      const works = [image, join(builds[feedName], `hml-${version}.AppImage`)].map(hashOf)
      assert.ok(works.includes(hashOf(join(chain.apps, left[0]))), `${where}: the installed file is damaged`)
      // The same app still runs, or the updated one, and what is installed can be started.
      await chain.quit(await (isRunning(pid) ? chain.one(...old) : chain.one('karui', version)))
      session.start(join(chain.apps, left[0]))
      await chain.waitFor(() => session.journal('loaded').length > 1 && hmlProcesses().length === 1, `${where}: HML to start again`)
      chain.checkAlways()
    }
  }
}

/**
 * Updates `image` of 1.90.0 on a full disk other than the cache's, where electron-updater would
 * delete HML and then fail to copy the new one. HML must refuse, and install once there is room,
 * without another download. The published 1.12.3 does not: docs/results/m4.md.
 */
async function installWithoutRoom(open, image, engine, how) {
  const chain = await open()
  const { feed, session } = chain
  const { first, second } = chain.builds
  const old = join(first, image)
  emptyFolder(SMALL_DISK)
  chain.apps = SMALL_DISK
  const file = chain.install(old)
  const isUntouched = () => assert.equal(hashOf(file), hashOf(old), `${engine}, ${how}: the installed HML`)
  let pid = await chain.start(file, engine, '1.90.0')
  await chain.download(pid, second, '1.90.1')
  fillDisk(1 << 20)
  feed.requests.length = 0
  if (how === 'restart') {
    await chain.restart(pid)
    const { status, message } = session.journal('update').at(-1)
    assert.equal(status, 'error')
    assert.match(message, /^There isn't enough space in \/tmp\/small-disk to install the update\. Free up \d+ MB and try again\.$/)
    assert.equal(await chain.one(engine, '1.90.0'), pid)
  } else {
    await chain.quit(pid)
    isUntouched()
    pid = await chain.start(file, engine, '1.90.0')
    await chain.download(pid, second, '1.90.1')
  }
  isUntouched()
  rmSync(BALLAST)
  if (how === 'restart') {
    await chain.restart(pid)
    await chain.one(engine, '1.90.1')
  } else {
    await chain.quit(pid)
  }
  chain.checkInstalled(join(second, image.replace('1.90.0', '1.90.1')))
  assert.deepEqual(feed.requests.filter((name) => name.endsWith('.AppImage')), [], `${engine}, ${how}: downloaded again`)
  chain.checkAlways()
}

/** A well-formed download link; `id` tells it from others. HML can't reach Nexus, and says so. */
const nxmLink = (id) => `nxm://lethalcompany/mods/${String(id).replaceAll('.', '')}/files/1?key=chain&expires=1&user_id=1`

/** The links HML with process id `pid` was started with or handed. */
const linksOf = (chain, pid) =>
  chain.session.journal().filter((event) => event.pid === pid && event.argv).flatMap(({ argv }) => argv).filter((arg) => arg.includes('://'))

const commandOf = (session) => join(session.home, '.local/bin/hml')

/** The command line that the desktop has for `scheme`, by the rules for `Exec` in desktop entries. */
function handlerOf(session, scheme = 'nxm') {
  const name = execFileSync('xdg-mime', ['query', 'default', `x-scheme-handler/${scheme}`], { env: session.env, encoding: 'utf8' }).trim()
  assert.ok(name, `nothing is registered for ${scheme}`)
  const entry = readFileSync(join(session.env.XDG_DATA_HOME, 'applications', name), 'utf8')
  const exec = /^Exec=(.*)$/m.exec(entry)[1].replace(/\\\\/g, '\\')
  return [...exec.matchAll(/"((?:\\.|[^"\\])*)"|(\S+)/g)].map(([, quoted, plain]) => (quoted === undefined ? plain : quoted.replace(/\\(.)/g, '$1')).replace(/%%/g, '%'))
}

/** Opens a link as a browser does. */
function openLink(session, link) {
  const [program, ...args] = handlerOf(session, link.split(':')[0])
  session.start(program, args.map((arg) => (arg === '%u' ? link : arg)))
}

/** Runs the `hml` command that HML installed. */
function runCommand(session, args, more = {}) {
  return new Promise((done, fail) => {
    execFile(commandOf(session), args, { env: { ...session.env, ...more }, cwd: session.home, timeout: PATIENCE }, (error, stdout, stderr) => {
      if (error && typeof error.code !== 'number') return fail(new Error(`hml ${args.join(' ')}: ${error.message}`))
      return done({ code: error?.code ?? 0, stdout, stderr })
    })
  })
}

/**
 * Fails unless `hml games` printed the seeded games. With APPIMAGE_EXTRACT_AND_RUN the AppImage
 * runtime, the same in every HML, prints the names of the files it unpacks in between.
 */
function checkGames({ code, stdout, stderr }, { unpacks = false } = {}) {
  assert.equal(code, 0, stderr)
  const games = ['lethal-company  Lethal Company', 'repo  R.E.P.O.']
  if (unpacks) assert.deepEqual(games.filter((line) => !stdout.includes(line)), [], 'games `hml games` left out')
  else assert.deepEqual(stdout.trim().split('\n').sort(), games)
}

/** Whether two states of a wallet have the same keys. Never says what they are. */
const sameKeys = (a, b) => JSON.stringify(a.filter(isKey)) === JSON.stringify(b.filter(isKey))
// Electron writes `Chrome Safe Storage Control` at every start.
const isKey = ({ name }) => name !== 'Chrome Safe Storage Control'

/** Leaves only `free` bytes on the small disk. */
function fillDisk(free) {
  const { bavail, bsize } = statfsSync(SMALL_DISK)
  writeFileSync(BALLAST, Buffer.alloc(Math.max(0, bavail * bsize - free)))
}

function emptyFolder(folder) {
  for (const name of readdirSync(folder)) rmSync(join(folder, name), { recursive: true })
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
  // What the feed has until a case says otherwise, so that no app updates before it should.
  const nothing = '/tmp/no-release'
  mkdirSync(nothing)
  const context = { builds, fakes, count: { sessions: 0 }, feed: await serveFeed(nothing, FEED_PORT) }
  let failed = 0
  for (const name of only) {
    const start = Date.now()
    // One session at a time: opening the next one closes the last.
    let chain
    const close = async () => {
      await chain?.session.close()
      chain = undefined
      Object.assign(context.feed, { dir: nothing, damage: false, requests: [] })
    }
    const open = async (wallet) => {
      await close()
      chain = await Chain.open(context, wallet)
      return chain
    }
    let failure, message
    try {
      await CASES[name](open)
    } catch (error) {
      failure = error
      try {
        message = redact(error.message, chain?.confidential() ?? [])
      } catch {
        message = 'the reason is not shown, as its secrets are not known'
      }
    }
    try {
      await close()
    } catch (error) {
      failure ??= error
      message ??= error.message
    }
    const seconds = ((Date.now() - start) / 1000).toFixed(1)
    console.log(`${failure ? 'FAIL' : 'ok'} ${name} (${seconds} s)`)
    if (failure) {
      failed += 1
      console.log(`  ${message}`)
      console.log(failure.stack.split('\n').filter((line) => /^\s+at .*cases\.mjs/.test(line)).slice(0, 4).join('\n'))
    }
  }
  context.feed.close()
  return failed === 0
}
