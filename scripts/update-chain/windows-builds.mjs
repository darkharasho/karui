// The installers of windows.mjs, each made once and kept in target/update-chain: HML's published
// Electron 1.12.3, and what karui-release makes of an HML checkout as 1.90.0 and 1.90.1. An installer
// can't be changed afterwards, so these get hook.cjs and the local feed's address in the checkout,
// and the published one once it is installed.
import { cpSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, statSync, symlinkSync, unlinkSync, writeFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { basename, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { FEED_PORT, PUBLISHED, RELEASES, addHook, hasHook, hashOf, hook, hookArchive, once, read, run, sha512, target, yaml } from './builds.mjs'
import { hashOf as hashOfFile } from './lib.mjs'

const repo = fileURLToPath(new URL('../..', import.meta.url))

/** Where the hooks write. An installer starts HML without our environment, so it is in the packages. */
export const CHAIN_DIR = join(target, 'session')

const FEED = { provider: 'generic', url: `http://127.0.0.1:${FEED_PORT}` }

/** HML's published installer. The only contact with its real releases. */
export function published(hml) {
  const folder = once(`published-windows-${PUBLISHED}`, (part) => {
    for (const name of [`hml-${PUBLISHED}-setup.exe`, 'latest.yml']) {
      run('curl', ['--fail', '--location', '--silent', '--show-error', '--proto', '=https', '--output', join(part, name), `${RELEASES}/v${PUBLISHED}/${name}`])
    }
  })
  const setup = join(folder, `hml-${PUBLISHED}-setup.exe`)
  const info = yaml(hml).load(readFileSync(join(folder, 'latest.yml'), 'utf8'))
  if (info.version !== PUBLISHED || info.sha512 !== sha512(setup)) {
    throw new Error(`${folder} is not the published ${PUBLISHED}: its SHA-512 is not latest.yml's. Delete the folder to download it again`)
  }
  return setup
}

/** Makes the checkout `app` one of `version` with hook.cjs in front and the local feed. */
export function instrumentCheckout({ hml, app, version }) {
  const [pkgFile, builderFile] = [join(app, 'package.json'), join(app, 'electron-builder.yml')]
  const pkg = JSON.parse(readFileSync(pkgFile, 'utf8'))
  // Both engines' packages have the checkout's `resources`.
  cpSync(hook, join(app, 'resources/hook.cjs'))
  writeFileSync(pkgFile, JSON.stringify({ ...pkg, version, main: './resources/hook.cjs', hmlChainMain: pkg.main, hmlChainDir: CHAIN_DIR }, null, 2))
  const { load, dump } = yaml(hml)
  writeFileSync(builderFile, dump({ ...load(readFileSync(builderFile, 'utf8')), publish: [FEED] }))
}

/** What karui-release makes of HML's commit as `version`: every file of a release, side by side. */
function release({ hml, host, version, defaultEngine }) {
  const commit = read('git', ['-C', hml, 'rev-parse', 'HEAD'])
  const sources = ['packages', 'apps', 'package-lock.json'].map((name) => join(repo, name))
  const key = hashOf([host, hook, fileURLToPath(import.meta.url), ...sources], `${commit} ${version} ${defaultEngine} ${FEED_PORT} ${CHAIN_DIR}`)
  return once(`windows-${version}-${defaultEngine}-${key}`, (part) => {
    const [app, out, config] = [join(part, 'app'), join(part, 'out'), join(part, 'karui.json')]
    run('git', ['clone', '--quiet', '--shared', hml, app])
    run('git', ['-C', app, '-c', 'advice.detachedHead=false', 'checkout', '--quiet', commit])
    const modules = join(app, 'node_modules')
    symlinkSync(join(hml, 'node_modules'), modules, 'junction')
    try {
      instrumentCheckout({ hml, app, version })
      writeFileSync(config, JSON.stringify({ defaultEngine, karuiChannelEngine: 'karui' }))
      const cli = join(repo, 'packages/packager/src/release-cli.mjs')
      run(process.execPath, [cli, '--app', app, '--config', config, '--host', host, '--out', out, '--platform', 'win'], { stdio: ['ignore', 'ignore', 'inherit'] })
    } finally {
      // The link alone, before anything removes what is in `app`.
      unlinkSync(modules)
    }
    for (const entry of readdirSync(out, { recursive: true, withFileTypes: true })) {
      if (entry.isFile()) cpSync(join(entry.parentPath, entry.name), join(part, entry.name))
    }
    for (const name of [app, out, config]) rmSync(name, { recursive: true, force: true })
  })
}

/**
 * Has the installed HML in `folder` follow the local feed, on its own channel, or `more` in its file.
 * Returns the publisher it took updates from until now, if any. Never print it.
 */
export function followFeed(hml, folder, more = {}) {
  const file = join(folder, 'resources/app-update.yml')
  const { load, dump } = yaml(hml)
  let config
  try {
    config = load(readFileSync(file, 'utf8'))
  } catch {
    // The parser's own error quotes the text, and so the publisher.
    throw new Error(`${file} is not YAML`)
  }
  const { channel, updaterCacheDirName, publisherName } = config
  // Without a publisher's name, as nobody signed what is in the feed.
  writeFileSync(file, dump({ ...FEED, ...(channel && { channel }), updaterCacheDirName, ...more }))
  return publisherName
}

/** Puts hook.cjs in the published HML installed in `folder`, by way of the new folder `work`. */
export async function hookPublished(hml, folder, work) {
  const resources = join(folder, 'resources')
  if (hasHook(resources)) throw new Error(`${resources} has the tests' hook.cjs in it, and must not`)
  try {
    await hookArchive(hml, join(resources, 'app.asar'), work)
  } finally {
    rmSync(work, { recursive: true, force: true })
  }
  if (!hasHook(resources)) throw new Error('the check for hook.cjs does not find it')
}

/** Puts hook.cjs in the KarUI HML installed in `folder`, which then says that it is `version`. */
export function hookKarui(folder, version) {
  const app = join(folder, 'resources/app')
  if (hasHook(app)) throw new Error(`${app} has the tests' hook.cjs in it, and must not`)
  addHook(app)
  const file = join(app, 'package.json')
  writeFileSync(file, JSON.stringify({ ...JSON.parse(readFileSync(file, 'utf8')), version }))
}

/** Has the update file `yml` in `feed`, and the blockmap, say what its installer is like now. */
export async function describeAgain(hml, feed, yml) {
  const { load, dump } = yaml(hml)
  const info = load(readFileSync(join(feed, yml), 'utf8'))
  if (info.files.length !== 1 || info.files[0].url !== info.path) throw new Error(`${yml} doesn't name one file`)
  const setup = join(feed, info.path)
  // electron-builder's own.
  const { buildBlockMap } = createRequire(join(hml, 'package.json'))('app-builder-lib/out/targets/blockmap/blockmap')
  await buildBlockMap(setup, 'gzip', `${setup}.blockmap`)
  const hash = sha512(setup)
  writeFileSync(join(feed, yml), dump({ ...info, files: [{ ...info.files[0], sha512: hash, size: statSync(setup).size }], sha512: hash }))
}

/**
 * Makes what is missing, and returns:
 * - `published`: the published installer;
 * - `first`, `second`, `plain`, `back`: the folders the feed serves. 1.90.0 and 1.90.1 with KarUI on
 *   the default channel, and both with Electron there;
 * - `versions`: what to say about them in a report.
 */
export function prepare({ hml, host }) {
  if (!existsSync(join(hml, 'node_modules/electron-updater'))) throw new Error(`${hml} is no HML checkout with its packages installed`)
  if (!existsSync(join(host, 'karui.exe'))) throw new Error(`${host} has no karui.exe: run scripts/build-host-windows.ps1`)
  mkdirSync(target, { recursive: true })
  const make = (version, defaultEngine) => release({ hml, host, version, defaultEngine })
  const builds = {
    published: published(hml),
    first: make('1.90.0', 'karui'),
    second: make('1.90.1', 'karui'),
    plain: make('1.90.0', 'electron'),
    back: make('1.90.1', 'electron')
  }
  // What was made of older sources.
  const used = Object.values(builds).map((path) => basename(path))
  for (const name of readdirSync(target)) if (/^windows-/.test(name) && !used.includes(name)) rmSync(join(target, name), { recursive: true })
  return {
    ...builds,
    versions: {
      hml: read('git', ['-C', hml, 'rev-parse', '--short', 'HEAD']),
      karui: read('git', ['-C', repo, 'rev-parse', '--short', 'HEAD']),
      host: `sha256 ${hashOfFile(join(host, 'karui.exe')).slice(0, 16)}`
    }
  }
}
