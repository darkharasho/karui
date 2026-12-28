// Builds an app's main process and its renderer for Electron and for KarUI, from its checkout.
//
// The checkout is only ever read. electron-vite writes a temp copy of its config next to the config
// file, so the builds run from a copy of the app's sources (<out>/.src) with the checkout's
// node_modules linked, and a guard fails the build if the checkout changed.
import { spawnSync } from 'node:child_process'
import { constants, cpSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, statSync, symlinkSync } from 'node:fs'
import { dirname, isAbsolute, join, relative } from 'node:path'
import { fileURLToPath } from 'node:url'
import { realPath } from './folders.mjs'
import { withoutSecrets } from './sign-win.mjs'

const repo = realPath(join(dirname(fileURLToPath(import.meta.url)), '../../..'))

/** What the caller asked for can't be done, as opposed to a build that failed. */
export class UsageError extends Error {}

/** spawnSync without the signing secrets: nothing here signs. */
const spawn = (cmd, args, { env, ...opts }) => spawnSync(cmd, args, { ...opts, env: withoutSecrets(env) })

function run(cmd, args, opts = {}) {
  const r = spawn(cmd, args, { stdio: 'inherit', ...opts })
  if (r.status !== 0) throw new Error(`${cmd} ${args.join(' ')} failed (${r.status ?? r.signal})`)
}

export const isInside = (parent, child) => {
  const rel = relative(parent, child)
  return rel === '' || (!rel.startsWith('..') && !isAbsolute(rel))
}

/**
 * What a write to the checkout would change: git's view (tracked, untracked, ignored), plus the
 * mtimes of the root and of node_modules and its cache dirs, which `git status --ignored`
 * collapses.
 */
function fingerprint(app) {
  const s = spawn('git', ['-C', app, 'status', '--porcelain', '--ignored'], { encoding: 'utf8' })
  if (s.status !== 0) throw new Error(`git status failed in ${app}: ${s.stderr || s.error}`)
  const mtimes = ['', 'node_modules', 'node_modules/.vite', 'node_modules/.vite-temp', 'node_modules/.cache']
    .map((p) => (existsSync(join(app, p)) ? statSync(join(app, p)).mtimeMs : 'absent'))
  return `${s.stdout}\n${mtimes.join(' ')}`
}

/** Runs `work` and fails if it changed the checkout `app`. */
export function leavingUnchanged(app, work) {
  const before = fingerprint(app)
  const result = work()
  if (fingerprint(app) !== before) {
    throw new Error(`${app} changed (git status --ignored or node_modules mtimes); it must stay read-only`)
  }
  return result
}

/** The commit `ref` (default HEAD) names in the checkout. */
export function resolveCommit(app, ref) {
  const commit = spawn('git', ['-C', app, 'rev-parse', '--verify', '--quiet', `${ref ?? 'HEAD'}^{commit}`], {
    encoding: 'utf8'
  })
  if (commit.status !== 0) {
    if (ref) throw new UsageError(`no commit ${ref} in ${app}`)
    throw new Error(`cannot read the commit of ${app}`)
  }
  return commit.stdout.trim()
}

/** Writes the tree at `commit` under `dir` through a temporary index (the checkout's own is untouched). */
function exportCommit(app, commit, dir) {
  const index = `${dir}.index`
  const env = { ...process.env, GIT_INDEX_FILE: index }
  try {
    run('git', ['-C', app, 'read-tree', commit], { env })
    run('git', ['-C', app, 'checkout-index', '--all', '--force', `--prefix=${dir.replaceAll('\\', '/')}/`], { env })
  } finally {
    rmSync(index, { force: true })
  }
  const lock = (p) => (existsSync(p) ? readFileSync(p, 'utf8') : '')
  if (lock(join(dir, 'package-lock.json')) !== lock(join(app, 'package-lock.json'))) {
    console.warn(`warning: package-lock.json at ${commit.slice(0, 7)} differs from the checkout's; node_modules is the checkout's`)
  }
}

// What the builds need of a checkout's working tree. worker/src is imported by HML's src/shared (a
// relative ../../worker path); the last three are for packaging.
const SOURCES = [
  'src', 'worker/src', 'resources', 'electron.vite.config.ts', 'package.json', 'tsconfig.json', 'tsconfig.node.json',
  'tsconfig.web.json', 'LICENSE', 'electron-builder.yml', 'build'
]

/**
 * Copies the app's sources, at `commit` or else as they are in the working tree, to `src`.
 * `copyModules` copies the packages in node_modules too, instead of linking them.
 */
function copySources(app, commit, src, copyModules) {
  rmSync(src, { recursive: true, force: true })
  mkdirSync(src, { recursive: true })
  if (commit) {
    exportCommit(app, commit, src)
  } else {
    for (const name of SOURCES.filter((name) => existsSync(join(app, name)))) {
      mkdirSync(dirname(join(src, name)), { recursive: true })
      cpSync(join(app, name), join(src, name), { recursive: true })
    }
  }
  // A real node_modules, of per-entry links or copies, so Vite's cache (node_modules/.vite) and temp config
  // files land in the copy and never reach the checkout through a directory link.
  mkdirSync(join(src, 'node_modules'))
  for (const entry of readdirSync(join(app, 'node_modules'))) {
    if (entry === '.vite' || entry === '.vite-temp' || entry === '.cache') continue
    const [from, to] = [join(app, 'node_modules', entry), join(src, 'node_modules', entry)]
    if (copyModules) {
      cpSync(from, to, { recursive: true, verbatimSymlinks: true, mode: constants.COPYFILE_FICLONE })
    } else {
      // A junction on Windows (no privilege needed); a plain symlink elsewhere.
      symlinkSync(from, to, 'junction')
    }
  }
}

/**
 * Makes npm's links to this repo's packages in an unpacked release archive, which holds no links.
 * Junctions on Windows, as npm's are, need no privilege. Exported for the tests.
 */
export function linkPackages(root) {
  const scope = join(root, 'node_modules/@karui')
  if (existsSync(scope) || !existsSync(join(root, 'node_modules'))) return
  mkdirSync(scope)
  for (const name of ['react-dom', 'vite-plugin']) symlinkSync(join(root, 'packages', name), join(scope, name), 'junction')
}

/** A new folder for one engine's build: the app's package.json and a link to its node_modules. */
function prepare(app, src, dir) {
  rmSync(dir, { recursive: true, force: true })
  mkdirSync(dir, { recursive: true })
  cpSync(join(src, 'package.json'), join(dir, 'package.json'))
  symlinkSync(join(app, 'node_modules'), join(dir, 'node_modules'), 'junction')
  return dir
}

/**
 * Builds the app in the checkout `app` (at `ref`, or its working tree) for each of `engines`, and
 * returns their folders, { karui, electron }: package.json, out/ and a node_modules link each. The
 * two differ only in out/renderer; KarUI's is built with this repo's apps/<name>/vite.config.ts.
 * `edit` is called with the copy of the sources before the build.
 *
 * With `forPackaging` the app is built inside its sources, as its own releases are, so that what it
 * loads by path (`?asset` imports lead to ../../resources) is found once it's installed. They stay,
 * as `source`, which is then also the `electron` folder.
 */
export function buildApp({ app, ref, out, engines = ['karui', 'electron'], edit, forPackaging = false }) {
  app = realPath(app)
  out = realPath(out)
  if (isInside(app, out)) throw new UsageError(`${out} is inside ${app}, which is read-only`)
  const commit = ref && resolveCommit(app, ref)
  const src = join(out, '.src')
  // electron-builder asks npm what to ship, and npm loses packages behind links.
  const copyModules = forPackaging && engines.includes('electron')
  const built = {}
  try {
    return leavingUnchanged(app, () => {
      copySources(app, commit, src, copyModules)
      edit?.(src)
      const mainBuild = forPackaging ? src : prepare(app, src, join(out, 'electron'))
      // Not by its .cmd on Windows, which needs a shell: that would take a space in a path for its end.
      const electronVite = join(src, 'node_modules/electron-vite/bin/electron-vite.js')
      run(process.execPath, [electronVite, 'build', '--outDir', join(mainBuild, 'out')], { cwd: src })
      if (forPackaging) built.source = src
      if (engines.includes('electron')) built.electron = mainBuild

      if (engines.includes('karui')) {
        const { name } = JSON.parse(readFileSync(join(src, 'package.json'), 'utf8'))
        const config = join(repo, 'apps', name, 'vite.config.ts')
        if (!existsSync(config)) throw new UsageError(`no KarUI build config for ${name} (${config})`)
        built.karui = prepare(app, src, join(out, 'karui'))
        // Main and preload are the same build; only the renderer differs.
        cpSync(join(mainBuild, 'out'), join(built.karui, 'out'), { recursive: true })
        rmSync(join(built.karui, 'out/renderer'), { recursive: true, force: true })
        linkPackages(repo)
        run(process.execPath, [join(dirname(config), 'node_modules/vite/bin/vite.js'), 'build', '--config', config], {
          cwd: repo,
          env: { ...process.env, HML_DIR: src, KARUI_OUT: join(built.karui, 'out/renderer') }
        })
      }
      return built
    })
  } finally {
    if (!forPackaging) rmSync(src, { recursive: true, force: true })
  }
}
