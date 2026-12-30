// The AppImages of the update chain, each made once and kept in target/update-chain:
// HML's published Electron 1.12.3, and what karui-release makes of an HML checkout as 1.90.0 and
// 1.90.1. Every one gets hook.cjs and the local feed's address, after a check that it had no hook.
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { chmodSync, cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, renameSync, rmSync, statSync, symlinkSync, writeFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { basename, dirname, join, resolve } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'

const here = dirname(fileURLToPath(import.meta.url))
const repo = resolve(here, '../..')
export const hook = join(here, 'hook.cjs')
export const target = join(repo, 'target/update-chain')

/** Where the feed is in the sandbox: the port is free there, and the packages have it built in. */
export const FEED_PORT = 18990
export const PUBLISHED = '1.12.3'
export const RELEASES = 'https://github.com/darkharasho/hml/releases/download'

export const run = (command, args, options) => execFileSync(command, args, { stdio: ['ignore', 'inherit', 'inherit'], ...options })
export const read = (command, args) => execFileSync(command, args, { encoding: 'utf8' }).trim()

/** A folder to make something in. Its name has our process id, for `removeStale`. */
const partFolder = () => mkdtempSync(join(target, `.part-${process.pid}-`))

/** Removes what runs that were killed left in `target`: folders called `prefix`, a process id and more. */
export function removeStale(prefix) {
  for (const name of readdirSync(target)) {
    if (!name.startsWith(prefix)) continue
    const pid = /^\d+(?=-)/.exec(name.slice(prefix.length))?.[0]
    if (!pid || !existsSync(`/proc/${pid}`)) rmSync(join(target, name), { recursive: true, force: true })
  }
}

/** Makes the folder `name` with `make(folder)` unless it is there already; an unfinished one never is. */
export function once(name, make) {
  const folder = join(target, name)
  if (existsSync(folder)) return folder
  console.log(`update-chain: making ${name}`)
  mkdirSync(target, { recursive: true })
  const part = partFolder()
  try {
    make(part)
    renameSync(part, folder)
  } finally {
    rmSync(part, { recursive: true, force: true })
  }
  return folder
}

/** A short hash of files and folders by path below this repo or as given, and of `more`. */
export function hashOf(paths, more = '') {
  const hash = createHash('sha256').update(more)
  const add = (path, name) => {
    if (['node_modules', 'target', 'test', 'README.md'].includes(name)) return
    if (statSync(path).isDirectory()) return readdirSync(path).sort().forEach((child) => add(join(path, child), child))
    hash.update(`${path.replace(repo, '')}\0`).update(readFileSync(path))
  }
  for (const path of paths) add(path, basename(path))
  return hash.digest('hex').slice(0, 16)
}

/** Fails if the host in `dir` is older than the sources it is built from. */
function checkHost(dir) {
  const host = join(dir, 'karui')
  if (!existsSync(host)) throw new Error(`${host} is missing: run scripts/build-host-linux.sh`)
  const built = statSync(host).mtimeMs
  const sources = read('git', ['-C', repo, 'ls-files', '--', 'crates/*/src', 'crates/*/js', 'crates/*/build.rs', 'Cargo.lock'])
  const newer = sources.split('\n').find((file) => existsSync(join(repo, file)) && statSync(join(repo, file)).mtimeMs > built)
  if (newer) throw new Error(`${host} is older than ${newer}: run scripts/build-host-linux.sh`)
}

export const sha512 = (file) => createHash('sha512').update(readFileSync(file)).digest('base64')

export function yaml(hml) {
  return createRequire(join(hml, 'package.json'))('js-yaml')
}

/** HML's published AppImage and its update file. The only contact with its real releases. */
function published(hml) {
  const folder = once(`published-${PUBLISHED}`, (part) => {
    for (const name of [`hml-${PUBLISHED}.AppImage`, 'latest-linux.yml']) {
      run('curl', ['--fail', '--location', '--silent', '--show-error', '--proto', '=https', '--output', join(part, name), `${RELEASES}/v${PUBLISHED}/${name}`])
    }
    chmodSync(join(part, `hml-${PUBLISHED}.AppImage`), 0o755)
  })
  const info = yaml(hml).load(readFileSync(join(folder, 'latest-linux.yml'), 'utf8'))
  if (info.version !== PUBLISHED || info.sha512 !== sha512(join(folder, `hml-${PUBLISHED}.AppImage`))) {
    throw new Error(`${folder} is not the published ${PUBLISHED}: its SHA-512 is not latest-linux.yml's. Delete the folder to download it again`)
  }
  return folder
}

/** What karui-release makes of HML's commit as `version`, with the local feed. */
function release({ hml, host, version, defaultEngine }) {
  const commit = read('git', ['-C', hml, 'rev-parse', 'HEAD'])
  const packer = ['packages', 'apps', 'package-lock.json'].map((name) => join(repo, name))
  const key = hashOf([host, ...packer], `${commit} ${version} ${defaultEngine} ${FEED_PORT}`)
  return once(`release-${version}-${defaultEngine}-${key}`, (part) => {
    const app = join(part, 'app')
    run('git', ['clone', '--quiet', '--shared', hml, app])
    run('git', ['-C', app, 'checkout', '--quiet', commit])
    symlinkSync(join(hml, 'node_modules'), join(app, 'node_modules'))
    const [pkg, builder] = [join(app, 'package.json'), join(app, 'electron-builder.yml')]
    writeFileSync(pkg, JSON.stringify({ ...JSON.parse(readFileSync(pkg, 'utf8')), version }, null, 2))
    const { load, dump } = yaml(hml)
    const publish = [{ provider: 'generic', url: `http://127.0.0.1:${FEED_PORT}` }]
    writeFileSync(builder, dump({ ...load(readFileSync(builder, 'utf8')), publish }))
    const config = join(part, 'karui.json')
    writeFileSync(config, JSON.stringify({ defaultEngine, karuiChannelEngine: 'karui' }))
    const cli = join(repo, 'packages/packager/src/release-cli.mjs')
    run(process.execPath, [cli, '--app', app, '--config', config, '--host', host, '--out', join(part, 'out'), '--platform', 'linux'], {
      stdio: ['ignore', 'ignore', 'inherit']
    })
    rmSync(app, { recursive: true, force: true })
  })
}

/** Whether a file below `folder`, or in an asar archive there, is hook.cjs or has its text. */
export function hasHook(folder) {
  const mark = Buffer.from('HML_CHAIN_DIR')
  return readdirSync(folder, { recursive: true, withFileTypes: true }).some(
    (entry) => entry.isFile() && (entry.name === 'hook.cjs' || readFileSync(join(entry.parentPath, entry.name)).includes(mark))
  )
}

/** Puts hook.cjs in front of the main script of the app in `folder`. */
export function addHook(folder) {
  const file = join(folder, 'package.json')
  const pkg = JSON.parse(readFileSync(file, 'utf8'))
  cpSync(hook, join(folder, 'hook.cjs'))
  writeFileSync(file, JSON.stringify({ ...pkg, main: './hook.cjs', hmlChainMain: pkg.main }, null, 2))
}

/** The paths of an asar archive's files that are kept beside it. */
function unpackedFiles(asar, archive) {
  const found = []
  const visit = (node, path) => {
    for (const [name, child] of Object.entries(node.files ?? {})) visit(child, `${path}/${name}`)
    if (node.unpacked && !node.files) found.push(path)
  }
  visit(asar.getRawHeader(archive).header, '')
  return found.sort()
}

/** Puts hook.cjs in the app of the asar `archive`, by way of the new folder `work`. */
export async function hookArchive(hml, archive, work) {
  const asar = await import(pathToFileURL(createRequire(join(hml, 'package.json')).resolve('@electron/asar')))
  const before = unpackedFiles(asar, archive)
  // An installer leaves out what its unpacker can't read, like the 7-Zip for ARM. HML doesn't need it here.
  for (const path of before) {
    const file = join(`${archive}.unpacked`, path)
    if (existsSync(file)) continue
    mkdirSync(dirname(file), { recursive: true })
    writeFileSync(file, '')
  }
  asar.extractAll(archive, work)
  addHook(work)
  rmSync(`${archive}.unpacked`, { recursive: true })
  const unpackDir = `{${[...new Set(before.map((path) => (path.startsWith('/node_modules/') ? path.split('/').slice(1, 3) : path.split('/').slice(1, 2)).join('/')))].join(',')}}`
  await asar.createPackageWithOptions(work, archive, { unpackDir })
  if (unpackedFiles(asar, archive).join() !== before.join()) throw new Error(`${archive}: other files are unpacked than before`)
}

/**
 * Writes the AppImage `from` to `to` with hook.cjs in it, following the local feed. Fails if it
 * already had the hook. `breakHost` makes its KarUI host need a glibc that no system has. Returns the
 * update file's fields.
 */
async function instrument({ hml, from, to, breakHost = false }) {
  const fromHml = createRequire(join(hml, 'package.json'))
  const work = partFolder()
  try {
    const folder = join(work, 'app')
    const offset = Number(read(from, ['--appimage-offset']))
    run('unsquashfs', ['-quiet', '-no-progress', '-offset', String(offset), '-dest', folder, from])
    if (hasHook(folder)) throw new Error(`${from} has the tests' hook.cjs in it, and must not`)

    const resources = join(folder, 'resources')
    const archive = join(resources, 'app.asar')
    if (existsSync(archive)) {
      await hookArchive(hml, archive, join(work, 'asar'))
    } else {
      addHook(join(resources, 'app'))
    }
    // The published one follows GitHub.
    const config = join(resources, 'app-update.yml')
    const { load, dump } = yaml(hml)
    const { channel, updaterCacheDirName } = load(readFileSync(config, 'utf8'))
    writeFileSync(config, dump({ provider: 'generic', url: `http://127.0.0.1:${FEED_PORT}`, ...(channel && { channel }), updaterCacheDirName }))
    if (!hasHook(folder)) throw new Error('the check for hook.cjs does not find it')

    if (breakHost) {
      const host = join(folder, 'hml-host')
      const bytes = readFileSync(host)
      const [real, none] = [Buffer.from('GLIBC_2.34\0'), Buffer.from('GLIBC_2.94\0')]
      let count = 0
      for (let at = bytes.indexOf(real); at !== -1; at = bytes.indexOf(real, at)) count += none.copy(bytes, at) && 1
      if (!count) throw new Error('hml-host needs no GLIBC_2.34')
      writeFileSync(host, bytes)
    }

    const files = join(work, 'files')
    run('mksquashfs', [folder, files, '-root-owned', '-noappend', '-no-xattrs', '-quiet', '-no-progress', '-comp', 'gzip', '-b', '131072'], { stdio: ['ignore', 'ignore', 'inherit'] })
    const image = join(work, 'image')
    writeFileSync(image, Buffer.concat([readFileSync(from).subarray(0, offset), readFileSync(files)]))
    // electron-builder's own, for differential downloads.
    const { appendBlockmap } = fromHml('app-builder-lib/out/targets/differentialUpdateInfoBuilder')
    const info = await appendBlockmap(image)
    chmodSync(image, 0o755)
    renameSync(image, to)
    return { sha512: info.sha512, size: info.size, blockMapSize: info.blockMapSize }
  } finally {
    rmSync(work, { recursive: true, force: true })
  }
}

/** Every file of a release for one GitHub release page, side by side, instrumented. */
async function feedOf({ hml, from }) {
  const name = `feed-${basename(from)}-${hashOf([hook, fileURLToPath(import.meta.url)])}`
  const folder = join(target, name)
  if (existsSync(folder)) return folder
  console.log(`update-chain: making ${name}`)
  const part = partFolder()
  try {
    const out = existsSync(join(from, 'out')) ? join(from, 'out') : from
    const files = readdirSync(out, { recursive: true, withFileTypes: true }).filter((entry) => entry.isFile())
    const { load, dump } = yaml(hml)
    for (const { parentPath, name: file } of files.filter((entry) => entry.name.endsWith('.yml'))) {
      const info = load(readFileSync(join(parentPath, file), 'utf8'))
      const made = await instrument({ hml, from: join(parentPath, info.path), to: join(part, info.path) })
      if (info.files.length !== 1 || info.files[0].url !== info.path) throw new Error(`${file} doesn't name one file`)
      writeFileSync(join(part, file), dump({ ...info, files: [{ ...info.files[0], ...made }], sha512: made.sha512 }))
    }
    renameSync(part, folder)
  } finally {
    rmSync(part, { recursive: true, force: true })
  }
  return folder
}

/**
 * Makes what is missing, and returns:
 * - `published`, `broken`: the published AppImage, and KarUI 1.90.0 with a host that can't load;
 * - `first`, `second`, `plain`, `back`: the folders the feed serves. 1.90.0 and 1.90.1 with KarUI on
 *   the default channel, and both with Electron there;
 * - `readme`: HML's README, whose steps the case `by-hand` takes;
 * - `versions`: what to say about them in a report.
 */
export async function prepare({ hml, host, checkSources }) {
  if (!existsSync(join(hml, 'node_modules/electron-updater'))) throw new Error(`${hml} is no HML checkout with its packages installed`)
  if (checkSources) checkHost(host)
  mkdirSync(target, { recursive: true })
  removeStale('.part-')
  const release_ = (version, defaultEngine) => release({ hml, host, version, defaultEngine })
  const old = join(await feedOf({ hml, from: published(hml) }), `hml-${PUBLISHED}.AppImage`)
  const [first, second, plain, back] = [release_('1.90.0', 'karui'), release_('1.90.1', 'karui'), release_('1.90.0', 'electron'), release_('1.90.1', 'electron')]
  const feeds = {}
  for (const [name, from] of Object.entries({ first, second, plain, back })) feeds[name] = await feedOf({ hml, from })
  const broken = join(feeds.first, 'cannot-load.AppImage')
  if (!existsSync(broken)) await instrument({ hml, from: join(first, 'out/latest/hml-1.90.0.AppImage'), to: broken, breakHost: true })
  // What was made of older sources.
  const used = [old, first, second, plain, back, ...Object.values(feeds)]
  for (const name of readdirSync(target)) {
    if (/^(feed|release)-/.test(name) && !used.some((path) => path.startsWith(join(target, name)))) rmSync(join(target, name), { recursive: true })
  }
  return {
    published: old,
    broken,
    ...feeds,
    readme: read('git', ['-C', hml, 'show', 'HEAD:README.md']),
    versions: {
      hml: read('git', ['-C', hml, 'rev-parse', '--short', 'HEAD']),
      karui: read('git', ['-C', repo, 'rev-parse', '--short', 'HEAD']),
      host: `sha256 ${createHash('sha256').update(readFileSync(join(host, 'karui'))).digest('hex').slice(0, 16)}`
    }
  }
}
