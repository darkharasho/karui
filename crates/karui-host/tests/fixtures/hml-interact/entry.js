// The main script of the interaction scenarios' app: HML's real main process with `fetch`
// answered from local fixtures, so no scenario touches the network. prepare.mjs writes this
// folder (this file, package.json, stage.json, readme.md, cover.png) next to the profile.
//
// - Thunderstore README requests get readme.md; changelogs are 404s.
// - Images (any URL whose path ends in an image extension) get cover.png, a solid colour, so
//   covers load and a game's accent colour is always the same.
// - Nexus Mods' GraphQL API, the GitHub API, raw README files and HML's Worker (GitHub catalog
//   and share codes) are answered from browse.json and github-readme.md; uploaded profiles are
//   kept in memory, so a share code round-trips.
// - Everything else is an unexpected request: it is printed (the scenario's run fails on the
//   line) and fails as fetch does offline. Node's own sockets and DNS are refused the same way.
// - Steam, game runners and desktop tools are never started (see `guard`).
'use strict'
const fs = require('node:fs')
const path = require('node:path')

const here = __dirname
const stage = JSON.parse(fs.readFileSync(path.join(here, 'stage.json'), 'utf8')).stage
const readme = fs.readFileSync(path.join(here, 'readme.md'), 'utf8')
const cover = fs.readFileSync(path.join(here, 'cover.png'))

const browse = JSON.parse(fs.readFileSync(path.join(here, 'browse.json'), 'utf8'))
const githubReadme = fs.readFileSync(path.join(here, 'github-readme.md'), 'utf8')

const WORKER = 'https://hml-share.project96.workers.dev/v1/'
const SHARE_CODE = 'KARV1TEST0'
const shares = new Map()

const json = (body, status = 200) =>
  new Response(JSON.stringify(body), { status, headers: { 'content-type': 'application/json' } })
const notFound = () => json({ message: 'Not Found' }, 404)

/** Says loudly that something tried to reach the network. */
function unexpected(what) {
  console.log(`karui-interact: unexpected-network ${what}`)
}

/** Nexus Mods' GraphQL queries (nexus/api.ts), or null for one the fixtures don't know. */
function nexus({ query }) {
  const { game, mods, files } = browse.nexus
  // Only the scenario that seeds `nexus-listed` has a game on Nexus Mods: a third source tab wraps
  // the Online toolbar (see hml_interact's toolbar scenario).
  if (/^\{ games\(/.test(query)) {
    const listed = fs.existsSync(`${process.env.KARUI_INTERACT_DATA}/nexus-listed`)
    return { games: { nodes: listed ? [game] : [] } }
  }
  if (query.startsWith(`{ game(domainName:"${game.domainName}")`)) return { game }
  if (query.startsWith('{ mods(filter:{gameDomainName:')) {
    return { mods: { totalCount: mods.length, nodes: mods } }
  }
  const one = /^\{ mods\(filter:\{gameId:.*modId:\[\{value:"(\d+)"/.exec(query)
  if (one) return { mods: { nodes: mods.filter((m) => String(m.modId) === one[1]) } }
  if (query.startsWith('query($modId: ID!, $gameId: ID!) { modFiles(')) return { modFiles: files }
  return null
}

/** The fixtures' answer to `url`, or undefined when there is none. */
function answer(url, method, body) {
  if (url === 'https://api.nexusmods.com/v2/graphql') {
    const data = nexus(JSON.parse(String(body)))
    return data ? json({ data }) : undefined
  }
  // The live listing laid over the cached package index: nothing has changed since.
  if (url.startsWith('https://thunderstore.io/api/cyberstorm/listing/lethal-company/?')) {
    return json({ count: 0, next: null, results: [] })
  }
  if (url === `${WORKER}catalog/lethal-company`) return json(browse.catalog)
  if (url === `${WORKER}catalog/blocklist`) return json({ entries: [] })
  if (url.startsWith(`${WORKER}catalog/status/`)) return notFound()
  if (url === `${WORKER}profiles` && method === 'POST') {
    shares.set(SHARE_CODE, new Uint8Array(body))
    return json({ code: SHARE_CODE })
  }
  if (url === `${WORKER}profiles/${SHARE_CODE}` && shares.has(SHARE_CODE)) {
    return new Response(shares.get(SHARE_CODE), { status: 200 })
  }
  if (url === browse.catalog.mods[0].readme) return new Response(githubReadme, { status: 200 })
  // HML downloads a release's zips to see which is a package: empty ones, so it asks.
  if (url.startsWith('https://github.com/KaruiTest/Choices/releases/download/v1.0.0/')) {
    const empty = new Uint8Array(22)
    empty.set([0x50, 0x4b, 0x05, 0x06])
    return new Response(empty, { status: 200 })
  }
  const gh = browse.github[url]
  if (gh) return json(gh)
  return undefined
}

const TS_DOC = /^https:\/\/thunderstore\.io\/api\/experimental\/package\/[^/]+\/[^/]+\/[^/]+\/(readme|changelog)\/$/
const IMAGE = /\.(png|jpe?g|webp|gif)$/i

globalThis.fetch = async function fixtureFetch(input, init) {
  const url = typeof input === 'string' ? input : String(input?.url ?? input)
  const method = String(init?.method ?? input?.method ?? 'GET').toUpperCase()
  const known = answer(url, method, init?.body)
  if (known) return known
  const doc = TS_DOC.exec(url)
  if (doc && doc[1] === 'readme') {
    return new Response(JSON.stringify({ markdown: readme }), {
      status: 200,
      headers: { 'content-type': 'application/json' }
    })
  }
  if (doc) return new Response('{"detail":"Not found."}', { status: 404 })
  let pathname = ''
  try {
    pathname = new URL(url).pathname
  } catch {
    // Not a URL: offline below.
  }
  if (IMAGE.test(pathname)) {
    return new Response(new Uint8Array(cover), {
      status: 200,
      headers: { 'content-type': 'image/png' }
    })
  }
  unexpected(`fetch ${method} ${url}`)
  throw new TypeError('fetch failed')
}

// The ways past fetch: Node's sockets, HTTP and DNS. A local socket (a path: HML's command line
// endpoint) is let through.
const isLocal = (args) =>
  typeof args[0] === 'string' ? Number.isNaN(Number(args[0])) : typeof args[0]?.path === 'string'
for (const [module, names] of [
  ['node:net', ['connect', 'createConnection']],
  ['node:tls', ['connect']],
  ['node:http', ['request', 'get']],
  ['node:https', ['request', 'get']],
  ['node:http2', ['connect']],
  ['node:dns', ['lookup', 'resolve']]
]) {
  let api
  try {
    api = require(module)
  } catch {
    continue // Not there: nothing to reach the network with.
  }
  for (const name of names) {
    const real = api[name]
    if (typeof real !== 'function') continue
    api[name] = (...args) => {
      if (module === 'node:net' && isLocal(args)) return real(...args)
      unexpected(`${module}.${name} ${JSON.stringify(args[0])}`)
      throw new Error('karui-interact: no network in scenarios')
    }
  }
}

// No scenario starts Steam, a game or a desktop tool, whatever HML finds: those commands are
// swapped for one that does not exist, so the call fails as a missing program does.
const childProcess = require('node:child_process')
const { promisify } = require('node:util')
const LAUNCHERS = /^(steam|flatpak|proton|wine|wine64|reg|xdg-open|xdg-mime)(\.exe)?$/i
const guard = (command) => {
  if (!LAUNCHERS.test(String(command).split(/[\\/]/).pop())) return command
  console.log(`karui-interact: blocked process ${command}`)
  return path.join(here, 'blocked-process')
}
for (const name of ['spawn', 'execFile']) {
  const real = childProcess[name]
  const guarded = (command, ...rest) => real(guard(command), ...rest)
  if (real[promisify.custom]) {
    guarded[promisify.custom] = (command, ...rest) => real[promisify.custom](guard(command), ...rest)
  }
  childProcess[name] = guarded
}

// On Windows HML also looks for Steam in its fixed install folder, which the empty home folder
// does not hide: that folder is not there, so a machine with Steam installed finds none either.
if (process.platform === 'win32') {
  const { promises: fsp } = require('node:fs')
  const realpath = fsp.realpath
  const steam = /^c:[\\/]program files \(x86\)[\\/]steam([\\/]|$)/i
  fsp.realpath = (p, ...rest) =>
    steam.test(String(p))
      ? Promise.reject(Object.assign(new Error(`ENOENT: ${p}`), { code: 'ENOENT' }))
      : realpath(p, ...rest)
}

// The main process's own errors, counted by zero_js_errors_across_all_scenarios. An uncaught
// exception keeps the app running here as Electron's default handler does (minus its error box).
const describe = (e) => (e && e.stack) || String(e)
process.on('uncaughtException', (e) => console.log(`karui-interact: main-error uncaught ${describe(e)}`))
process.on('unhandledRejection', (e) => console.log(`karui-interact: main-error unhandled rejection ${describe(e)}`))

// The parity run's preload (engine-preload.js), registered before HML makes its window.
if (process.versions.karui === undefined) {
  const { app, session } = require('electron')
  app.whenReady().then(() => {
    session.defaultSession.registerPreloadScript({ type: 'frame', filePath: path.join(here, 'engine-preload.js') })
  })
}

require(path.join(stage, 'out', 'main', 'index.js'))
