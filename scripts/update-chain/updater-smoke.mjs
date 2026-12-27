// Drives the real electron-updater, from HML's node_modules, on a packaged KarUI app: a fixture
// app folder around a debug `karui`, and an update feed on a local port. Linux only (it uses
// electron-updater's AppImage updater, on a file that is no AppImage); nothing is ever installed.
//
//   node scripts/update-chain/updater-smoke.mjs [--karui <host binary>] [--hml <HML checkout>]
//
// The host binary is `debug/karui` in cargo's target folder unless given
// (`cargo build -p karui-host`). Everything else is in a temporary folder.
import assert from 'node:assert/strict'
import { spawn, spawnSync } from 'node:child_process'
import { createHash, randomBytes } from 'node:crypto'
import { constants, copyFileSync, cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:http'
import { homedir, tmpdir } from 'node:os'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { deflateRawSync } from 'node:zlib'

const here = dirname(fileURLToPath(import.meta.url))
const args = process.argv.slice(2)
const option = (name, fallback) => (args.includes(name) ? resolve(args[args.indexOf(name) + 1]) : fallback)
const target = process.env.CARGO_TARGET_DIR ?? join(here, '../../target')
const karui = option('--karui', join(target, 'debug/karui'))
const hml = option('--hml', join(homedir(), 'Documents/GitHub/hml'))
for (const needed of [karui, join(hml, 'node_modules/electron-updater')]) {
  if (existsSync(needed)) continue
  console.error(`updater-smoke: ${needed} is missing`)
  process.exit(2)
}

const BLOCK = 64 * 1024
const LAST_CHUNK = 16 * 1024
const APP_TIMEOUT = 60_000
const root = mkdtempSync(join(tmpdir(), 'karui-updater-smoke-'))
const sha512 = (data) => createHash('sha512').update(data).digest('base64')

/** `data` as electron-builder ends an AppImage: its block map, deflated, and that one's size. */
function withBlockMap(data) {
  const blocks = Array.from({ length: Math.ceil(data.length / BLOCK) }, (_, i) => data.subarray(i * BLOCK, (i + 1) * BLOCK))
  const files = [{ name: 'file', offset: 0, checksums: blocks.map(sha512), sizes: blocks.map((b) => b.length) }]
  const map = deflateRawSync(JSON.stringify({ version: '2', files }))
  const size = Buffer.alloc(4)
  size.writeUInt32BE(map.length)
  return { file: Buffer.concat([data, map, size]), blockMapSize: map.length }
}

const oldData = randomBytes(8 * 1024 * 1024)
const newData = Buffer.from(oldData)
// Two changes far apart, so that a differential download needs two ranges of the data.
for (const block of [10, 90]) randomBytes(BLOCK).copy(newData, block * BLOCK)
const oldFile = withBlockMap(oldData).file
const { file: newFile, blockMapSize } = withBlockMap(newData)
const FILE_NAME = 'Fixture-2.0.0.AppImage'

/** What the servers do, and what was asked of them; `scenario` sets it. */
let feed

/** Sends the first half of `body` and drops the connection. */
function sendHalf(request, response, body) {
  response.write(body.subarray(0, body.length / 2), () => setTimeout(() => request.socket.destroy(), 100))
}

function sendFile(request, response) {
  const { range } = request.headers
  feed.ranges.push(range)
  if (range === undefined) {
    response.writeHead(200, { 'Content-Length': newFile.length, 'Accept-Ranges': 'bytes' })
    if (feed.cuts-- > 0) return sendHalf(request, response, newFile)
    feed.sent += newFile.length
    // The end on its own, so that it is one chunk for the app.
    response.write(newFile.subarray(0, -LAST_CHUNK), () => setTimeout(() => response.end(newFile.subarray(-LAST_CHUNK)), 100))
    return
  }
  const pieces = range.slice('bytes='.length).split(', ').map((r) => r.split('-').map(Number))
  const contentRange = ([from, to]) => `bytes ${from}-${to}/${newFile.length}`
  const data = pieces.map(([from, to]) => newFile.subarray(from, to + 1))
  for (const piece of data) feed.sent += piece.length
  if (pieces.length === 1) {
    response.writeHead(206, { 'Content-Range': contentRange(pieces[0]), 'Content-Length': data[0].length })
    response.end(data[0])
    return
  }
  const head = (piece) => `\r\n--part\r\nContent-Type: application/octet-stream\r\nContent-Range: ${contentRange(piece)}\r\n\r\n`
  const body = Buffer.concat([...pieces.flatMap((piece, i) => [Buffer.from(head(piece)), data[i]]), Buffer.from('\r\n--part--\r\n')])
  response.writeHead(206, { 'Content-Type': 'multipart/byteranges; boundary=part', 'Content-Length': body.length })
  if (feed.cuts-- > 0) return sendHalf(request, response, body)
  response.end(body)
}

function listen(handler) {
  const server = createServer(handler)
  return new Promise((done) => server.listen(0, '127.0.0.1', () => done({ server, origin: `http://127.0.0.1:${server.address().port}` })))
}

// Where a redirect leads, as GitHub's to its file host.
const files = await listen(sendFile)
const main = await listen((request, response) => {
  const { pathname } = new URL(request.url, 'http://localhost')
  if (pathname === '/feed/latest-linux.yml') {
    const sum = feed.wrongSum ? sha512('something else') : sha512(newFile)
    const lines = [`version: 2.0.0`, `files:`, `  - url: ${FILE_NAME}`, `    sha512: ${sum}`, `    size: ${newFile.length}`]
    if (feed.differential) lines.push(`    blockMapSize: ${blockMapSize}`)
    lines.push(`path: ${FILE_NAME}`, `sha512: ${sum}`, `releaseDate: '2026-01-01T00:00:00.000Z'`)
    response.end(`${lines.join('\n')}\n`)
  } else if (pathname === `/feed/${FILE_NAME}` && feed.redirect) {
    response.writeHead(302, { Location: `${files.origin}/${FILE_NAME}` }).end()
  } else if (pathname === `/feed/${FILE_NAME}`) {
    sendFile(request, response)
  } else {
    response.writeHead(404).end()
  }
})

/** The app folder, laid out as an installed one (the M4 design's 5.1). */
function install() {
  const dir = join(root, 'app')
  const app = join(dir, 'resources/app')
  cpSync(join(here, 'fixture-app'), app, { recursive: true })
  mkdirSync(join(app, 'node_modules'))
  symlinkSync(join(hml, 'node_modules/electron-updater'), join(app, 'node_modules/electron-updater'))
  copyFileSync(karui, join(dir, 'fixture'), constants.COPYFILE_FICLONE)
  return dir
}
const appFolder = install()
const appImage = join(root, 'Fixture-1.0.0.AppImage')
writeFileSync(appImage, oldFile)

// Runs the rest of its arguments with a disk of $DISK_SIZE bytes at $DISK, in a user and mount
// namespace of their own.
const ON_SMALL_DISK = ['unshare', '--user', '--map-root-user', '--mount', 'sh', '-c', 'mount -t tmpfs -o size="$DISK_SIZE" tmpfs "$DISK" && exec "$@"', 'sh']
function hasNamespaces() {
  const [command, ...rest] = ON_SMALL_DISK
  return spawnSync(command, [...rest, 'true'], { env: { PATH: process.env.PATH, DISK: root, DISK_SIZE: '4096' } }).status === 0
}

/**
 * Runs the app against `feed` with a home of its own; resolves to its events. `diskSize` is the
 * room for the updater's downloads.
 */
function runApp(name, { checks = 1, multipleRanges = true, diskSize }) {
  const home = join(root, name)
  const folder = (sub) => {
    mkdirSync(join(home, sub), { recursive: true, mode: 0o700 })
    return join(home, sub)
  }
  const config = [`provider: generic`, `url: ${main.origin}/feed`, `updaterCacheDirName: fixture-updater`, `useMultipleRangeRequest: ${multipleRanges}`]
  writeFileSync(join(appFolder, 'resources/app-update.yml'), `${config.join('\n')}\n`)
  const env = {
    PATH: process.env.PATH,
    LANG: 'C.UTF-8',
    HOME: folder('home'),
    XDG_CONFIG_HOME: folder('config'),
    XDG_DATA_HOME: folder('data'),
    XDG_CACHE_HOME: folder('cache'),
    XDG_RUNTIME_DIR: folder('run'),
    // Never the user's session bus.
    DBUS_SESSION_BUS_ADDRESS: 'unix:path=/nonexistent',
    APPIMAGE: appImage,
    APPDIR: appFolder,
    UPDATE_FIXTURE_CHECKS: String(checks),
  }
  const command = [join(appFolder, 'fixture'), '--headless']
  if (diskSize !== undefined) {
    Object.assign(env, { DISK: folder('cache/fixture-updater'), DISK_SIZE: String(diskSize) })
    command.unshift(...ON_SMALL_DISK)
  }
  const child = spawn(command[0], command.slice(1), { env, cwd: home, stdio: ['ignore', 'pipe', 'pipe'], timeout: APP_TIMEOUT, killSignal: 'SIGKILL' })
  let [stdout, stderr] = ['', '']
  child.stdout.setEncoding('utf8').on('data', (text) => (stdout += text))
  child.stderr.setEncoding('utf8').on('data', (text) => (stderr += text))
  return new Promise((done, fail) => {
    child.on('error', fail)
    child.on('close', (code, signal) => {
      if (code !== 0) return fail(new Error(`${name}: the app ended with ${code ?? signal}\n${stdout}\n${stderr}`))
      const events = stdout.split('\n').filter((line) => line.startsWith('{')).map((line) => JSON.parse(line))
      return done({ events, stderr, pending: join(env.XDG_CACHE_HOME, 'fixture-updater/pending') })
    })
  })
}

async function scenario(name, settings, check) {
  feed = { cuts: 0, sent: 0, ranges: [], wrongSum: false, differential: false, redirect: false, ...settings.feed }
  const run = await runApp(name, settings)
  const names = run.events.map(({ event }) => event).filter((event, i, all) => event !== all[i - 1])
  try {
    check(run, names)
  } catch (err) {
    throw new Error(`${name}: ${err.message}\nevents: ${JSON.stringify(run.events)}\nstderr: ${run.stderr}`)
  }
  assert.ok(readFileSync(appImage).equals(oldFile), `${name}: the installed file changed`)
  console.log(`updater-smoke: ${name}`)
}

function assertDownloaded({ events, pending }) {
  const { downloadedFile, version } = events.findLast(({ event }) => event === 'update-downloaded')
  assert.equal(version, '2.0.0')
  assert.equal(downloadedFile, join(pending, FILE_NAME))
  assert.equal(sha512(readFileSync(downloadedFile)), sha512(newFile))
}
const DOWNLOADED = ['update-available', 'download-progress', 'update-downloaded', 'checked']

try {
  await scenario('full', {}, (run, names) => {
    assert.deepEqual(names, DOWNLOADED)
    const last = run.events.findLast(({ event }) => event === 'download-progress')
    assert.deepEqual([last.percent, last.transferred, last.total], [100, newFile.length, newFile.length])
    assertDownloaded(run)
  })
  await scenario('redirected', { feed: { redirect: true } }, (run, names) => {
    assert.deepEqual(names, DOWNLOADED)
    assertDownloaded(run)
  })
  await scenario('wrong-sha512', { feed: { wrongSum: true } }, ({ events, pending }, names) => {
    assert.deepEqual(names.filter((n) => n !== 'download-progress'), ['update-available', 'error', 'checked'])
    assert.equal(events.find(({ event }) => event === 'error').code, 'ERR_CHECKSUM_MISMATCH')
    assert.ok(!existsSync(join(pending, FILE_NAME)))
  })
  // The app outlives the failure and the next check gets the update.
  await scenario('dropped-halfway', { checks: 2, feed: { cuts: 1 } }, (run, names) => {
    const [first, second] = [names.slice(0, names.indexOf('checked') + 1), names.slice(names.indexOf('checked') + 1)]
    assert.deepEqual(first.filter((n) => n !== 'download-progress'), ['update-available', 'error', 'checked'])
    assert.equal(run.events.find(({ event }) => event === 'error').message, 'net::ERR_CONTENT_LENGTH_MISMATCH')
    assert.deepEqual(second, DOWNLOADED)
    assertDownloaded(run)
  })
  // Only the blocks that changed are downloaded, in one request for all or one for each.
  for (const multipleRanges of [true, false]) {
    const name = multipleRanges ? 'differential-multipart' : 'differential-single-ranges'
    await scenario(name, { multipleRanges, feed: { differential: true, redirect: !multipleRanges } }, (run) => {
      assertDownloaded(run)
      assert.ok(!run.stderr.includes('Cannot download differentially'))
      assert.ok(!feed.ranges.includes(undefined), 'a full download')
      assert.equal(feed.ranges.some((range) => range.includes(',')), multipleRanges)
      assert.ok(feed.sent < newFile.length / 10, `${feed.sent} bytes sent`)
    })
  }
  // Dropped while its ranges come in, it falls back to the whole file.
  await scenario('differential-dropped', { feed: { differential: true, cuts: 1 } }, (run) => {
    assertDownloaded(run)
    assert.match(run.stderr, /Cannot download differentially.*ERR_CONTENT_LENGTH_MISMATCH/)
    assert.equal(feed.ranges.at(-1), undefined)
  })
  // The disk fills up: in the middle of the last chunk, and halfway.
  const lastPage = Math.floor((newFile.length - 1) / 4096) * 4096
  for (const [name, diskSize] of Object.entries({ 'disk-full-at-the-end': lastPage, 'disk-full-halfway': 4 * 1024 * 1024 })) {
    if (!hasNamespaces()) {
      console.log(`updater-smoke: ${name} SKIPPED: no unprivileged user and mount namespaces here`)
      continue
    }
    await scenario(name, { diskSize }, ({ events }, names) => {
      assert.deepEqual(names.filter((n) => n !== 'download-progress'), ['update-available', 'error', 'checked'])
      assert.equal(events.find(({ event }) => event === 'error').code, 'ENOSPC')
      // Not from a later write, once the file had passed for complete and got its name.
      assert.ok(!events.at(-1).pending.includes(FILE_NAME), 'the cut file was taken for the update')
    })
  }
  console.log('updater-smoke: ok')
} catch (err) {
  console.error(err)
  process.exitCode = 1
} finally {
  for (const { server } of [files, main]) {
    server.close()
    server.closeAllConnections()
  }
  rmSync(root, { recursive: true, force: true })
}
