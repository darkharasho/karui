#!/usr/bin/env node
// HML's update chain on Windows with real installers: the published Electron HML, KarUI builds and
// the way back, each step through the app's own updater. ONLY FOR A WINDOWS THAT IS THROWN AWAY: it
// installs HML for the real user. It does nothing without KARUI_DISPOSABLE_WINDOWS=1, or where
// there is an HML already.
//
//   node scripts/update-chain/windows.mjs --host <folder> [--hml <checkout>] [--signed <folder>] [--only <case>[,<case>]]
//
// `--host` is what scripts/build-host-windows.ps1 makes. `--hml` is an HML checkout of its karui
// branch with its packages installed, else $HML_DIR; its committed state is packed. It has to run
// as an administrator, on a desktop: it blocks HML's way to the network, and for `back-by-offer`,
// where karui-rescue takes only a signed installer, it signs one with a certificate that this
// machine trusts until the end. `cannot-be-ended` stands for an HML that runs as administrator while
// the installer doesn't: a CI user is an administrator already, so there it is another protection
// that the installer can't get past. Pictures of the screen are left in target/update-chain/pictures.
//
// `--signed` is the `karui` folder of what karui-release makes with --sign, of a version above the
// published one, with the `electron` folder beside it. The cases `signed` and `signed-back` need them, and
// are left out without `--signed`; with it, a missing folder is an error. Their files name the publisher,
// a person, so nothing here may print what they, or a program that refuses them, say about that.
// `signed-back` prints only whether it passed, and where it failed, and takes no pictures.
import assert from 'node:assert/strict'
import { execFile } from 'node:child_process'
import { cpSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, symlinkSync } from 'node:fs'
import { homedir } from 'node:os'
import { dirname, join, resolve, win32 } from 'node:path'
import { parseArgs, promisify } from 'node:util'
import { FEED_PORT, PUBLISHED, target, yaml } from './builds.mjs'
import { checkLicences, karuiFiles, redact, serveFeed, sha256, snapshot, strayRequests, waitFor } from './lib.mjs'
import { OWNER, newSecrets, seedProfile } from './seed-profile.mjs'
import { CHAIN_DIR, describeAgain, followFeed, hookKarui, hookPublished, prepare } from './windows-builds.mjs'
import {
  SIGNER, blockNetwork, checkMachine, chooseCases, endOwn, failureLines, forget, forgetHandler, handlerOf, installRecord, installers, isRunning, keyHash, mainProcesses, openChain, openLink,
  ownProcesses, placesOf, powershell, processes, protect, signForTest, signedFolders, summary, takePicture, unblockNetwork, withoutDebug
} from './windows-session.mjs'

const CHECK = 'hml:update:check'
const RESTART = 'hml:update:restart'
/** For an installer and the start of what it installed, on a slow runner. */
const PATIENCE = 240_000
/** How long an old app stays after it was told to quit, in the case about that. */
const SLOW_EXIT = 5
const PICTURES = join(target, 'pictures')
/** The cases of which nothing is shown but whether they passed, and where they failed. */
const QUIET = ['signed-back']

/** How long the installer waits for an app that is closing: KARUI_CLOSING_MS in installer.nsh. */
const CLOSING = 30

const HOME = homedir()
/** Where HML is installed: by itself, or with `/D=`. */
const PLACES = placesOf(HOME)
const OTHER_PLACES = join(target, 'places')
const LINK = join(OTHER_PLACES, 'link')
const LINKED = placesOf(HOME, { install: join(LINK, 'hml'), real: join(OTHER_PLACES, 'real/hml') })
const ODD = placesOf(HOME, { install: join(OTHER_PLACES, "It's a caf\u00e9", 'hml') })

/** One case's HML, the user's data for it, and what is done with it. */
class Chain {
  static async open(context, places) {
    const chain = Object.assign(new Chain(), context, { places, secrets: [], record: undefined, links: 0, taken: {} })
    // Whatever was there is the last case's, which removed it; the folder of a link has to be made.
    if (places === LINKED) {
      mkdirSync(dirname(places.real), { recursive: true })
      symlinkSync(dirname(places.real), LINK, 'junction')
    }
    chain.session = openChain(CHAIN_DIR)
    seedProfile(chain.places.home)
    return chain
  }

  get program() {
    return join(this.places.install, 'hml.exe')
  }

  /** Removes HML and everything of its user. */
  async clean() {
    const { places } = this
    await endOwn(places)
    if (existsSync(join(places.install, 'Uninstall HML.exe'))) await this.uninstall()
    for (const folder of [places.install, places.data, places.updater, places.karui, places.games, OTHER_PLACES]) {
      rmSync(folder, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 })
    }
  }

  async uninstall() {
    const { install } = this.places
    // It goes on in a copy of itself.
    await promisify(execFile)(join(install, 'Uninstall HML.exe'), ['/currentuser', '/S'])
    await waitFor(async () => !existsSync(install) && !(await installRecord(install)).entries.length, PATIENCE, 'HML to be uninstalled')
  }

  /** Runs the installer `setup` as a user does, but without its window, and without starting HML. */
  async install(setup) {
    // NSIS takes the rest of the line as the folder, without quotes.
    const folder = this.places === PLACES ? [] : [`/D=${win32.normalize(this.places.install)}`]
    await promisify(execFile)(setup, ['/S', ...folder], { windowsVerbatimArguments: true })
    if (setup === this.builds.published) {
      await hookPublished(this.hml, this.places.install, join(target, 'hooking'))
      this.publisher = followFeed(this.hml, this.places.install)
    }
    this.record = await installRecord(this.places.install)
  }

  /** The files of the installed HML. */
  files() {
    const entries = readdirSync(this.places.install, { recursive: true, withFileTypes: true })
    return entries.filter((entry) => entry.isFile()).map((entry) => join(entry.parentPath, entry.name).slice(this.places.install.length + 1)).sort()
  }

  /** One HML is installed, `engine`'s `version`, where Windows had the first one of the case. */
  async checkInstalled(engine, version) {
    await this.waitFor(async () => !installers(await processes(), this.places).length, 'the installer to end')
    const record = await installRecord(this.places.install)
    assert.equal(record.entries.length, 1, 'the entries under installed apps')
    assert.equal(record.entries[0].version, version)
    const lasting = ({ entries, shortcuts }) => ({ entries: entries.map(({ key, name, uninstall }) => ({ key, name, uninstall })), shortcuts })
    assert.deepEqual(lasting(record), lasting(this.record), 'the entry and the shortcuts')
    // Nothing of the other engine's is left.
    const files = this.files()
    const own = (name) => /(^|\\)(app\.asar|ffmpeg\.dll|[^\\]+\.pak)$/.test(name)
    if (engine === 'karui') assert.deepEqual(files.filter(own), [], "Electron's files")
    else assert.deepEqual(files.filter((name) => /^(hml-rescue\.exe|resources\\app\\.*)$/.test(name)), [], "KarUI's files")
    assert.ok(files.includes(engine === 'karui' ? 'hml-rescue.exe' : 'resources\\app.asar'), `${engine} is not what is installed`)
  }

  /** What there is to say about a case that failed. */
  async state(events = 12) {
    const all = await processes().catch(() => [])
    // The second is Windows' question which app to use.
    const running = [...ownProcesses(all, this.places), ...all.filter(({ exe }) => /\\OpenWith\.exe$/i.test(exe))].map(({ pid, command }) => `${pid} ${command}`)
    const now = Date.now()
    const ago = (at) => `${((now - at) / 1000).toFixed(1)} s ago`
    const asked = this.session.asked.slice(-5).map(({ at, pid, request, channel }) => `${request}${channel ? ` ${channel}` : ''} of ${pid}, ${ago(at)}`)
    // An updater that refuses a signature says all that is in it.
    const journal = this.session.journal().slice(-events).map((event) => `${ago(event.at)}: ${JSON.stringify({ ...event, message: event.message?.replace(/publisherNames:.*/s, '...') })}`)
    const lines = [
      `running: ${running.join(', ') || 'none'}`,
      `asked of the feed: ${this.feed.requests.slice(-10).join(', ') || 'nothing'}`,
      `asked of HML: ${asked.join('; ') || 'nothing'}`,
      'last events:', ...journal
    ]
    if (this.name === 'signed' || QUIET.includes(this.name)) return lines.join('\n    ')
    // Before it is shortened: part of a secret would not be found.
    const output = redact(this.session.output(), this.confidential()).split('\n').filter((line) => !line.startsWith('karui: image ')).slice(-15).map((line) => line.slice(0, 300))
    return [...lines, 'last output:', ...output].join('\n    ')
  }

  confidential() {
    return this.secrets.map(({ text }) => text)
  }

  async waitFor(fn, what) {
    try {
      return await waitFor(fn, PATIENCE, what)
    } catch (error) {
      throw new Error(`${error.message}\n    ${await this.state()}`)
    }
  }

  /** Waits until exactly one HML runs, that of `engine` and `version`, with its page loaded. */
  async one(engine, version) {
    const what = `one running HML, ${engine} ${version}`
    const running = async () => mainProcesses(await processes(), this.places).map(({ pid }) => pid)
    const isLoaded = (pid) => {
      const events = this.session.journal().filter((event) => event.pid === pid)
      const last = events.findLastIndex(({ event }) => event === 'start')
      return events[last]?.engine === engine && events[last].version === version && events.slice(last).some(({ event }) => event === 'loaded')
    }
    const pid = await this.waitFor(async () => {
      // Asking Windows takes long; the journal says when it is worth it.
      if (!this.session.journal('loaded').some((event) => isLoaded(event.pid))) return false
      const pids = await running()
      return pids.length === 1 && isLoaded(pids[0]) && pids[0]
    }, what)
    if (engine === 'karui') {
      await this.waitFor(() => this.launches().running.length === 0, `the first frame of KarUI ${version}`)
      checkLicences(this.places.install)
    }
    assert.deepEqual(await running(), [pid], what)
    await this.picture(`${this.name}-${engine}-${version}`)
    return pid
  }

  /** What KarUI has on record about its launches. */
  launches() {
    return JSON.parse(readFileSync(join(this.places.karui, 'hml/launch.json'), 'utf8'))
  }

  async picture(name) {
    if (QUIET.includes(this.name)) return
    mkdirSync(PICTURES, { recursive: true })
    await takePicture(join(PICTURES, `${name}.png`)).catch((error) => console.log(`  no picture of ${name}: ${error.message}`))
  }

  async start(engine, version, { file, args, env } = { file: this.program }) {
    this.session.start(file, args, env)
    const pid = await this.one(engine, version)
    assert.equal(await this.session.ask(pid, 'reach', { host: 'github.com' }), false, 'HML can reach the network')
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

  /** Has the running HML look in `feed`, whose update it must not take, and waits for the `expected` error. */
  async failedUpdate(pid, feed, expected) {
    // Whatever its own check at the start came to.
    await this.waitFor(() => ['none', 'error', 'downloaded'].includes(this.session.journal('update').findLast((event) => event.pid === pid)?.status), 'the first check')
    const known = this.session.journal('update').length
    this.feed.dir = feed
    this.feed.requests.length = 0
    await this.session.ask(pid, 'invoke', { channel: CHECK })
    const { message } = await this.waitFor(() => this.session.journal('update').slice(known).find(({ status }) => status === 'error'), 'the update to fail')
    assert.match(message, expected)
    assert.ok(this.feed.requests.some((name) => name.endsWith('.exe')), 'the update was not even asked for')
  }

  /** "Restart to update", as the button does it. */
  async updateByRestart(pid, feed, engine, version) {
    await this.download(pid, feed, version)
    // Its answer may come only when the app is over.
    this.session.ask(pid, 'invoke', { channel: RESTART }).catch(() => {})
    const next = await this.one(engine, version)
    assert.notEqual(next, pid)
    await this.checkInstalled(engine, version)
    return next
  }

  /** Has the user quit, which installs `version` from `feed`, and starts it. Returns its process id. */
  async updateByQuit(pid, feed, engine, version) {
    await this.download(pid, feed, version)
    await this.quit(pid)
    await this.waitFor(async () => (await installRecord(this.places.install)).entries[0]?.version === version, `${version} to be installed`)
    await this.checkInstalled(engine, version)
    const next = await this.start(engine, version)
    // The update must not have started it. That may show only now.
    assert.equal(this.session.journal('start').filter((event) => event.version === version).length, 1, `the starts of ${version}, which the user quit to install`)
    return next
  }

  /** Two launches that never draw, after which the next one offers the Electron version. */
  async failToDraw() {
    const { session } = this
    for (const n of [1, 2]) {
      session.start(this.program, [], { HML_CHAIN_STALL: '1' })
      const stalled = await this.waitFor(() => session.journal('stalled')[n - 1], `launch ${n}, which draws nothing`)
      process.kill(stalled.pid, 'SIGKILL')
      await this.waitFor(() => !isRunning(stalled.pid), 'it to end')
    }
  }

  /** Starts HML, whose rescue program then makes its offer, and answers "install". */
  acceptOffer() {
    this.session.start(this.program, [], { KARUI_RESCUE_ANSWER: 'install' })
  }

  /** Has the installed KarUI `version` name `other` as its publisher: its rescue program refuses the feed's installer. */
  async refuseOffer(version, other) {
    const { feed, places, session } = this
    followFeed(this.hml, places.install, { publisherName: other })
    const files = this.files()
    this.acceptOffer()
    const refused = /couldn't be installed: the installer is signed by somebody else\. .* You can download it from (\S+)/
    const [, page] = await this.waitFor(() => session.output().match(refused), 'the installer to be refused')
    assert.equal(page, `${feed.url}/`)
    await this.waitFor(async () => !ownProcesses(await processes(), places).length, 'the rescue to end')
    await this.checkInstalled('karui', version)
    assert.deepEqual(this.files(), files, 'the installed files')
    assert.deepEqual(readdirSync(places.karui).filter((name) => name.endsWith('.exe')), [], 'the refused installer')
  }

  /** None of the publishers `names` is in anything that the programs said or wrote down. */
  checkUnnamed(names) {
    const { session } = this
    const said = session.output() + JSON.stringify(session.journal()) + JSON.stringify(this.launches())
    for (const name of names) assert.ok(!said.includes(name), 'the output or a log has the name of a signer')
  }

  /** Windows finds the installed programs called `names` signed. */
  async checkSignatures(names) {
    const programs = names.map((name) => win32.join(win32.normalize(this.places.install), name))
    const statuses = await powershell('foreach ($file in $job.programs) { [string](Get-AuthenticodeSignature -LiteralPath $file).Status }', { programs })
    assert.deepEqual(statuses.trim().split(/\r?\n/), programs.map(() => 'Valid'), 'the signatures of the installed programs')
  }

  async quit(pid) {
    await this.session.ask(pid, 'quit')
    await this.waitFor(async () => !isRunning(pid) && !mainProcesses(await processes(), this.places).length, 'HML to quit')
  }

  /** Has the running HML encrypt new secrets where HML keeps them. */
  async writeSecrets(pid) {
    this.secrets.push(...newSecrets(this.places.home))
    for (const { file, text } of this.secrets) await this.session.ask(pid, 'encrypt', { file, text })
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

  /** The hash of the key that the secrets need. Electron writes a new one up to 10 s after it made it. */
  keyHash() {
    return this.waitFor(() => keyHash(join(this.places.data, 'Local State')), 'the key of the secrets')
  }

  /** What HML says of whether nxm links come to it. */
  async linkStatus(pid) {
    return (await this.session.ask(pid, 'invoke', { channel: 'hml:nxStatus' })).handler
  }

  /** "Register" for nxm links, as HML's button does it. */
  async registerLinks(pid) {
    assert.deepEqual([await handlerOf('nxm'), await this.linkStatus(pid)], [null, 'not-registered'], 'before HML is registered')
    await this.session.ask(pid, 'invoke', { channel: 'hml:nxRegisterHandler' })
    await this.checkLinks(pid)
  }

  /** nxm links open the installed HML, and the running one says so. */
  async checkLinks(pid) {
    assert.deepEqual(await handlerOf('nxm'), { command: `"${win32.normalize(this.program)}" "%1"`, isUrl: true })
    assert.equal(await this.linkStatus(pid), 'registered')
  }

  /**
   * Windows opens an nxm link, and exactly one HML, `engine`'s `version`, runs then and has it: the one
   * with process id `running`, or else a new one. Returns its process id.
   */
  async followLink(engine, version, running) {
    const link = `nxm://lethalcompany/mods/${++this.links}/files/1?key=chain&expires=1&user_id=1`
    const has = (pid) => this.session.journal().some((event) => event.pid === pid && event.argv?.includes(link))
    await openLink(link)
    if (running) await this.waitFor(() => has(running), 'the link to reach the running HML')
    const pid = await this.one(engine, version)
    if (running) assert.equal(pid, running)
    assert.ok(has(pid), 'the HML that the link started was not given it')
    // It is no real link, and HML says so.
    await this.waitFor(() => this.session.journal('nexus-failed').filter((event) => event.pid === pid).length > (this.taken[pid] ?? 0), 'HML to take the link up')
    this.taken[pid] = (this.taken[pid] ?? 0) + 1
    return pid
  }

  /** What must be true of any case, whatever was done in it. */
  async checkAlways() {
    const overlaps = this.session.journal('lock').filter(({ got, beside }) => got && beside.length)
    assert.equal(overlaps.length, 0, `an HML opened the data folder while another one used it\n    ${await this.state(40)}`)
    assert.deepEqual(this.session.journal('hook-failed'), [])
    const said = this.session.output() + JSON.stringify(this.session.journal())
    assert.ok(!this.confidential().some((text) => said.includes(text)), 'a secret is in the output')
  }
}

const setupOf = (feed, name) => join(feed, `${name}-setup.exe`)

/**
 * Updates the published HML to 1.90.0 and that to 1.90.1. Each old HML would end `exit` seconds after
 * it was told to, and is over after `ended` seconds, as the installer waits or ends it. Returns the last one.
 */
async function updateSlowly(chain, { exit = SLOW_EXIT, ended = exit } = {}) {
  const { builds, session } = chain
  await chain.install(builds.published)
  let pid = await chain.start('electron', PUBLISHED)
  for (const [feed, version] of [[builds.first, '1.90.0'], [builds.second, '1.90.1']]) {
    // The installer must not touch the old one, nor start the new one, before it is over.
    await session.ask(pid, 'delayExit', { seconds: exit })
    pid = await chain.updateByRestart(pid, feed, 'karui', version)
    const { at } = session.journal('exit-delayed').at(-1)
    const start = session.journal('start').find((event) => event.pid === pid && event.version === version)
    if (ended < exit) {
      // The installer may start to count a little before HML says that it was told.
      const waited = (start.at - at) / 1000
      assert.ok(waited > ended - 1 && waited < exit, `the updated HML started after ${waited} s`)
    } else {
      assert.ok(start.at >= at + exit * 1000, 'the updated HML ran beside the old one')
    }
  }
  return pid
}

const CASES = {
  async 'install-shape'(open) {
    const chain = await open()
    const { builds, places } = chain
    await chain.install(builds.published)
    const { entries, shortcuts } = chain.record
    assert.equal(entries.length, 1)
    assert.match(entries[0].key, /^HKEY_CURRENT_USER\\/)
    assert.deepEqual(shortcuts.map(({ place, target: to }) => [place, to.toLowerCase()]).sort(), ['Desktop', 'Programs'].map((place) => [place, chain.program.replaceAll('/', '\\').toLowerCase()]))
    // As the user does who downloads the new installer.
    const lasting = chain.record
    await chain.install(setupOf(builds.first, 'hml-1.90.0'))
    chain.record = lasting
    await chain.checkInstalled('karui', '1.90.0')
    const updated = chain.files()
    for (const { place, file } of shortcuts) {
      await powershell('Start-Process -FilePath $job.file', { file })
      const pid = await chain.one('karui', '1.90.0')
      await chain.quit(pid)
      console.log(`  started from ${place}`)
    }
    await chain.checkAlways()
    const data = snapshot(places.home)
    await chain.uninstall()
    assert.deepEqual((await installRecord(places.install)).shortcuts, [], 'shortcuts that are left')
    assert.deepEqual(snapshot(places.home), data, "the user's data after HML was uninstalled")
    await chain.install(setupOf(builds.first, 'hml-1.90.0'))
    assert.deepEqual(updated, chain.files(), 'an update installs what the installer alone does')
  },

  async restart(open) {
    const chain = await open()
    const { session } = chain
    const pid = await updateSlowly(chain)
    await session.ask(pid, 'relaunch')
    await chain.waitFor(() => !isRunning(pid), 'the old app to end')
    assert.notEqual(await chain.one('karui', '1.90.1'), pid)
    await chain.checkAlways()
  },

  // Where a program's path is not the one that the installer knows.
  async 'behind-a-link'(open) {
    const chain = await open(LINKED)
    await updateSlowly(chain)
    await chain.checkAlways()
  },

  async 'odd-folder'(open) {
    const chain = await open(ODD)
    await updateSlowly(chain)
    await chain.checkAlways()
  },

  async hangs(open) {
    const chain = await open()
    await updateSlowly(chain, { exit: 4 * CLOSING, ended: CLOSING })
    await chain.checkAlways()
  },

  async 'cannot-be-ended'(open) {
    for (const [from, engine, version, feed, next] of [['published', 'electron', PUBLISHED, 'first', '1.90.0'], ['first', 'karui', '1.90.0', 'second', '1.90.1']]) {
      const chain = await open()
      const { builds, places, session } = chain
      await chain.install(from === 'published' ? builds.published : setupOf(builds.first, 'hml-1.90.0'))
      const files = chain.files()
      let pid = await chain.start(engine, version, withoutDebug(chain.program))
      await chain.download(pid, builds[feed], next)
      // For as long as the installer may take: it waits, tries to end the app, and gives up.
      await session.ask(pid, 'delayExit', { seconds: 3 * CLOSING })
      await protect(pid)
      // An update when HML is closed has no windows, so nobody is asked.
      await session.ask(pid, 'quit')
      const running = async () => installers(await processes(), places).length > 0
      await chain.waitFor(running, 'the installer to start')
      await chain.waitFor(async () => !(await running()), 'the installer to give up')
      assert.ok(isRunning(pid), 'the old HML was ended after all')
      await chain.waitFor(() => !isRunning(pid), 'the old HML to end')
      await chain.checkInstalled(engine, version)
      assert.deepEqual(chain.files(), files, 'the installed files')
      // It still works, and the update is only late.
      pid = await chain.start(engine, version)
      await chain.download(pid, builds[feed], next)
      await chain.quit(pid)
      await chain.waitFor(async () => (await installRecord(places.install)).entries[0]?.version === next, `${next} to be installed`)
      await chain.checkInstalled('karui', next)
      await chain.checkAlways()
    }
  },

  async quit(open) {
    const chain = await open()
    const { builds } = chain
    await chain.install(builds.published)
    let pid = await chain.start('electron', PUBLISHED)
    for (const [feed, version] of [[builds.first, '1.90.0'], [builds.second, '1.90.1']]) pid = await chain.updateByQuit(pid, feed, 'karui', version)
    await chain.checkAlways()
  },

  async data(open) {
    // From KarUI on to a later KarUI, and back to Electron: both are 1.90.1, so each way starts afresh.
    for (const [last, engine] of [['second', 'karui'], ['back', 'electron']]) {
      const chain = await open()
      const { builds, places, session } = chain
      await chain.install(builds.published)
      let pid = await chain.start('electron', PUBLISHED)
      await chain.writeSecrets(pid)
      const [before, key] = [snapshot(places.home), await chain.keyHash()]
      assert.equal(Object.keys(before).length, 1 + 3 + 3 * 4, 'the files of the seeded profile')
      for (const [feed, next, version] of [[builds.first, 'karui', '1.90.0'], [builds[last], engine, '1.90.1']]) {
        const where = `after the update to ${next} ${version}`
        pid = await chain.updateByRestart(pid, feed, next, version)
        await chain.checkSecrets(pid)
        // Offline: HML must not give the shared profile up.
        await session.ask(pid, 'invoke', { channel: 'hml:syncNow', args: [OWNER.game, OWNER.profileId] })
        assert.deepEqual(snapshot(places.home), before, `the files ${where}`)
        assert.equal(await chain.keyHash(), key, `the key ${where}`)
      }
      await chain.checkAlways()
      console.log(`  data and secrets kept: ${PUBLISHED}, karui 1.90.0, ${engine} 1.90.1`)
    }
  },

  // What everybody gets while Electron is the default: KarUI must not show in any of it.
  async 'stays-on-electron'(open) {
    for (const ways of [['restart', 'quit'], ['quit', 'restart']]) {
      const chain = await open()
      const { builds, feed, places, session } = chain
      const checkPlain = async (pid) => {
        assert.deepEqual(karuiFiles(chain.files()), [], "KarUI's files in the installed HML")
        for (const folder of [places.data, places.updater]) {
          // Again if a folder goes away meanwhile.
          const left = await chain.waitFor(() => readdirSync(folder, { recursive: true }), `the files in ${folder}`)
          assert.deepEqual(karuiFiles(left), [], `KarUI's files in ${folder}`)
        }
        assert.ok(!existsSync(places.karui), 'KarUI ran')

        // What was asked by this version is not told from what the last one asked, so it has to ask again.
        const states = () => session.journal('update').filter((event) => event.pid === pid)
        await chain.waitFor(() => ['none', 'error'].includes(states().at(-1)?.status), 'the first check')
        assert.deepEqual(strayRequests(feed.requests), [], 'what else was asked of the feed until now')
        feed.requests.length = 0
        const known = states().length
        await session.ask(pid, 'invoke', { channel: CHECK })
        await chain.waitFor(() => states().slice(known).some(({ status }) => status === 'none'), 'the running HML to find no update')
        assert.deepEqual(feed.requests, ['latest.yml'], 'what the running HML asks of the feed')
        assert.deepEqual(session.journal('start').filter(({ engine }) => engine !== 'electron'), [], 'KarUI ran')
      }
      try {
        await chain.install(builds.published)
        let pid = await chain.start('electron', PUBLISHED)
        await chain.registerLinks(pid)
        await chain.writeSecrets(pid)
        const [before, key] = [snapshot(places.home), await chain.keyHash()]
        for (const [i, [name, version]] of [['plain', '1.90.0'], ['back', '1.90.1']].entries()) {
          const where = `after the update to ${version} by ${ways[i]}`
          if (ways[i] === 'restart') {
            pid = await chain.updateByRestart(pid, builds[name], 'electron', version)
          } else {
            pid = await chain.updateByQuit(pid, builds[name], 'electron', version)
          }
          const setup = `hml-${version}-setup.exe`
          assert.ok(feed.requests.includes(setup), `${setup} was not asked for`)
          await checkPlain(pid)
          await chain.checkSecrets(pid)
          // Offline: HML must not give the shared profile up.
          await session.ask(pid, 'invoke', { channel: 'hml:syncNow', args: [OWNER.game, OWNER.profileId] })
          await chain.checkLinks(pid)
          await chain.followLink('electron', version, pid)
          await chain.quit(pid)
          pid = await chain.followLink('electron', version)
          assert.deepEqual(snapshot(places.home), before, `the files ${where}`)
          assert.equal(await chain.keyHash(), key, `the key ${where}`)
        }
        await checkPlain(pid)
        await chain.checkAlways()
      } finally {
        await forgetHandler('nxm')
      }
    }
  },

  // The packages as users get them, taken by updaters that check who signed them.
  async signed(open) {
    const chain = await open()
    const { builds, feed, hml, places, signed } = chain
    const { version } = yaml(hml).load(readFileSync(join(signed, 'karui.yml'), 'utf8'))
    await chain.install(builds.published)
    // The one that the published HML has built in.
    assert.ok(chain.publisher?.length, 'the published HML checks no publisher')
    followFeed(hml, places.install, { channel: 'karui', publisherName: chain.publisher })
    let pid = await chain.start('electron', PUBLISHED)
    await chain.download(pid, signed, version)
    await chain.quit(pid)
    await chain.waitFor(async () => (await installRecord(places.install)).entries[0]?.version === version, `${version} to be installed`)
    await chain.checkInstalled('karui', version)
    await chain.checkSignatures(['hml.exe', 'hml-rescue.exe', 'Uninstall HML.exe'])

    // KarUI's turn to check one: it says that it is older, so the same installer is an update.
    const older = '1.89.0'
    hookKarui(places.install, older)
    const publisher = followFeed(hml, places.install)
    assert.ok(publisher?.length && String(publisher) === String(chain.publisher), 'KarUI expects another publisher than the published HML')
    followFeed(hml, places.install, { publisherName: publisher })
    // It is the installer that installed this HML, which left itself there: with that nothing would be
    // downloaded but the lists of its parts.
    rmSync(places.updater, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 })
    feed.requests.length = 0
    pid = await chain.start('karui', older)
    await chain.download(pid, signed, version)
    assert.ok(feed.requests.some((name) => name.endsWith('.exe')), 'the update was not downloaded')
    await chain.quit(pid)
    await chain.waitFor(() => !existsSync(join(places.install, 'resources/app/hook.cjs')) && existsSync(chain.program), `${version} to be installed again`)
    await chain.checkInstalled('karui', version)
    hookKarui(places.install, version)
    await chain.start('karui', version)
    await chain.checkAlways()
  },

  // The way back with the packages as users get them: karui-rescue takes the signed Electron installer
  // by the publisher that the signed KarUI came with, and no other.
  async 'signed-back'(open) {
    const chain = await open()
    const { feed, hml, places } = chain
    const { karui, electron } = signedFolders(chain.signed)
    const read = (file) => yaml(hml).load(readFileSync(file, 'utf8'))
    const { path, version } = read(join(karui, 'karui.yml'))
    assert.equal(read(join(electron, 'electron.yml')).version, version)
    await chain.install(join(karui, path))
    const publisher = followFeed(hml, places.install)
    assert.ok(publisher?.length, 'the signed KarUI names no publisher')
    hookKarui(places.install, version)
    await chain.quit(await chain.start('karui', version))
    feed.dir = electron
    await chain.failToDraw()
    const other = 'Somebody else'
    await chain.refuseOffer(version, other)

    followFeed(hml, places.install, { publisherName: publisher })
    chain.acceptOffer()
    await chain.waitFor(() => existsSync(join(places.install, 'resources/app.asar')), 'the installer to be accepted')
    await chain.checkInstalled('electron', version)
    // The installer starts it. It has no hook, but a page shows that it got as far as a window.
    const hasPage = async () => {
      const all = await processes()
      return mainProcesses(all, places).length === 1 && ownProcesses(all, places).some(({ command }) => / --type=renderer\b/.test(command))
    }
    await chain.waitFor(hasPage, 'the Electron HML to run')
    await chain.checkSignatures(['hml.exe', 'Uninstall HML.exe'])
    chain.checkUnnamed([publisher, other].flat())
    await chain.checkAlways()
  },

  async 'back-by-offer'(open) {
    const chain = await open()
    const { builds, feed, places, session } = chain
    // karui-rescue installs only what Windows finds signed, by who the installed HML names.
    const signed = join(target, 'signed')
    rmSync(signed, { recursive: true, force: true })
    cpSync(builds.first, signed, { recursive: true })
    const thumbprint = await signForTest(setupOf(signed, 'hml-electron-1.90.0'), { trust: true })
    try {
      await describeAgain(chain.hml, signed, 'electron.yml')
      await chain.install(setupOf(builds.first, 'hml-1.90.0'))
      let pid = await chain.start('karui', '1.90.0')
      await chain.writeSecrets(pid)
      const before = snapshot(places.home)
      await chain.quit(pid)
      feed.dir = signed
      await chain.failToDraw()
      // What the user is asked, for a picture; nobody answers.
      session.start(chain.program)
      const rescue = await chain.waitFor(async () => (await processes()).find(({ exe }) => exe.toLowerCase().endsWith('\\hml-rescue.exe')), 'the offer')
      await chain.waitFor(async () => (await powershell('[int64](Get-Process -Id $job.pid).MainWindowHandle', { pid: rescue.pid })).trim() !== '0', "the offer's window")
      await chain.picture('back-by-offer-question')
      await endOwn(places)

      const other = 'Somebody else'
      await chain.refuseOffer('1.90.0', other)
      followFeed(chain.hml, places.install, { publisherName: SIGNER })
      chain.acceptOffer()
      pid = await chain.one('electron', '1.90.0')
      await chain.checkInstalled('electron', '1.90.0')
      await chain.checkSecrets(pid)
      feed.requests.length = 0
      pid = await chain.updateByRestart(pid, builds.second, 'electron', '1.90.1')
      assert.ok(feed.requests.includes('electron.yml') && !feed.requests.includes('latest.yml'), 'it follows the electron channel')
      await chain.checkSecrets(pid)
      assert.deepEqual(snapshot(places.home), before)
      chain.checkUnnamed([SIGNER, other])
      await chain.checkAlways()
    } finally {
      await forget(thumbprint)
    }
  },

  async 'back-for-all'(open) {
    // By then the default channel has Electron again, and the other two have what they always had.
    for (const [name, engine, next] of [['hml', 'karui', 'electron'], ['hml-karui', 'karui', 'karui'], ['hml-electron', 'electron', 'electron']]) {
      const chain = await open()
      const { back, first } = chain.builds
      await chain.install(setupOf(first, `${name}-1.90.0`))
      const pid = await chain.start(engine, '1.90.0')
      await chain.updateByRestart(pid, back, next, '1.90.1')
      const installer = `${name}-1.90.1-setup.exe`
      assert.deepEqual([...new Set(chain.feed.requests.filter((file) => /-1\.90\.1-setup\.exe$/.test(file)))], [installer], 'what it downloaded')
      await chain.checkAlways()
    }
  },

  async 'bad-download'(open) {
    const ways = {
      corrupted: { spoil: (chain) => (chain.feed.damage = true), says: () => /sha512 checksum mismatch/ },
      // Which is what the packages for users ask for.
      // The published HML names the publisher in its error; the later ones must not.
      'signed by nobody': { spoil: (chain) => followFeed(chain.hml, chain.places.install, { publisherName: ['Somebody'] }), says: (from) => (from === 'published' ? /not signed by the application owner/ : /^The update isn't signed by HML's publisher, so it wasn't installed\.$/) }
    }
    for (const [from, engine, version, next] of [['published', 'electron', PUBLISHED, 'first'], ['first', 'karui', '1.90.0', 'second']]) {
      for (const [way, { spoil, says }] of Object.entries(ways)) {
        const chain = await open()
        const { builds } = chain
        const where = `${engine} ${version}, ${way}`
        await chain.install(from === 'published' ? builds.published : setupOf(builds.first, 'hml-1.90.0'))
        const files = chain.files()
        spoil(chain)
        const pid = await chain.start(engine, version)
        await chain.failedUpdate(pid, builds[next], says(from))
        assert.equal(await chain.one(engine, version), pid, where)
        await chain.quit(pid)
        await chain.checkInstalled(engine, version)
        assert.deepEqual(chain.files(), files, `${where}: the installed files`)
        await chain.start(engine, version)
        await chain.checkAlways()
      }
    }
  },

  // Windows starts the one program that is registered for a kind of link without asking. If it did ask
  // which app to use, no HML would get the link and this would fail, which is then right.
  async nxm(open) {
    /** The uninstaller of either engine may leave the entry or not; it is only said. */
    const uninstall = async (chain, pid, name) => {
      await chain.quit(pid)
      await chain.uninstall()
      console.log(`  the uninstaller of ${name} ${(await handlerOf('nxm')) ? 'leaves' : 'removes'} the entry for nxm links`)
      await forgetHandler('nxm')
    }
    try {
      let chain = await open(ODD)
      const { builds } = chain
      await chain.install(setupOf(builds.first, 'hml-1.90.0'))
      let pid = await chain.start('karui', '1.90.0')
      await chain.registerLinks(pid)
      await chain.followLink('karui', '1.90.0', pid)
      await chain.quit(pid)
      pid = await chain.followLink('karui', '1.90.0')
      await chain.checkLinks(pid)
      await chain.checkAlways()
      await uninstall(chain, pid, 'KarUI 1.90.0')

      // Registered by Electron, and never again.
      chain = await open()
      await chain.install(builds.published)
      pid = await chain.start('electron', PUBLISHED)
      await chain.registerLinks(pid)
      for (const [feed, engine, version] of [[builds.first, 'karui', '1.90.0'], [builds.back, 'electron', '1.90.1']]) {
        pid = await chain.updateByRestart(pid, feed, engine, version)
        await chain.checkLinks(pid)
        await chain.followLink(engine, version, pid)
        await chain.quit(pid)
        pid = await chain.followLink(engine, version)
      }
      await chain.checkAlways()
      await uninstall(chain, pid, 'Electron 1.90.1')

      chain = await open()
      await chain.install(builds.published)
      pid = await chain.start('electron', PUBLISHED)
      await chain.registerLinks(pid)
      await chain.checkAlways()
      await uninstall(chain, pid, `the published ${PUBLISHED}`)
    } finally {
      await forgetHandler('nxm')
    }
  }
}

/** Runs the cases called `only`; returns those that failed. */
async function runCases({ only, hml, builds, signed }) {
  // What the feed has until a case says otherwise, so that no app updates before it should.
  const nothing = join(target, 'no-release')
  mkdirSync(nothing, { recursive: true })
  rmSync(PICTURES, { recursive: true, force: true })
  const context = { hml, builds, signed, feed: await serveFeed(nothing, FEED_PORT) }
  const failed = []
  let chain
  await blockNetwork([PLACES, LINKED, ODD].flatMap(({ install, real }) => [...new Set([install, real])]))
  try {
    for (const name of only) {
      const start = Date.now()
      let failure, state
      try {
        await CASES[name](async (places = PLACES) => {
          await chain?.clean()
          Object.assign(context.feed, { dir: nothing, damage: false, requests: [] })
          chain = await Chain.open({ ...context, name }, places)
          return chain
        })
      } catch (error) {
        failure = error
        if (chain && !error.message.includes('last events:')) state = await chain.state().catch(() => undefined)
        await chain?.picture(`${name}-failed`)
      }
      // The next case removes this one's HML first. Should that fail, it is told under the next one's name.
      const quiet = [name, chain?.name].some((of) => QUIET.includes(of))
      if (quiet) chain?.session.forgetOutput()
      console.log(`${failure ? 'FAIL' : 'ok'} ${name} (${((Date.now() - start) / 1000).toFixed(1)} s)`)
      if (failure) {
        failed.push(name)
        for (const line of failureLines({ error: failure, state, secrets: chain?.confidential() ?? [], quiet })) console.log(line)
      }
    }
  } finally {
    context.feed.close()
    await chain?.clean()
    await unblockNetwork()
  }
  return failed
}

function readOptions() {
  const text = { type: 'string' }
  const { values } = parseArgs({ options: { only: text, hml: text, host: text, signed: text } })
  const signed = values.signed === undefined ? undefined : resolve(values.signed)
  const only = chooseCases({ all: Object.keys(CASES), only: values.only?.split(','), signed })
  const hml = values.hml ?? process.env.HML_DIR
  if (!hml || !values.host) throw new Error('--host and --hml are needed')
  return { only, hml: resolve(hml), host: resolve(values.host), signed }
}

try {
  checkMachine({ env: process.env, platform: process.platform, places: PLACES })
  const { only, hml, host, signed } = readOptions()
  const { versions, ...builds } = prepare({ hml, host })
  console.log(`update-chain: HML ${versions.hml}, KarUI ${versions.karui}, host ${versions.host}`)
  const failed = await runCases({ only, hml, builds, signed })
  for (const line of summary({ all: Object.keys(CASES), only, failed, signed })) console.log(line)
  process.exitCode = failed.length ? 1 : 0
} catch (error) {
  console.error(`update-chain: ${error.message}`)
  process.exitCode = 1
}
