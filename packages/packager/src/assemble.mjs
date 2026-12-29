// Lays a KarUI app out as an installed one:
//   hml                       karui-rescue, which starts the host (Linux)
//   hml-host                  the host (Linux)
//   hml.exe                   the host (Windows)
//   hml-rescue.exe            karui-rescue, which the host starts (Windows)
//   *.dll                     the C++ runtime the host needs (Windows)
//   THIRD-PARTY-LICENSES.txt  the licences of what is in the host and in the page's runtime
//   lib/                      libraries of the host's and their licences (Linux)
//   resources/app/            package.json, LICENSE, out/, resources/, production node_modules
//   resources/karui-app.json  the name the host's own messages call the app by
//   resources/<...>           electron-builder.yml's extraResources
// electron-builder adds resources/app-update.yml when it wraps the folder.
import { chmodSync, cpSync, existsSync, mkdirSync, readFileSync, readdirSync, realpathSync, rmSync, writeFileSync } from 'node:fs'
import { basename, dirname, join, relative } from 'node:path'
import { executableName, productName } from './app-config.mjs'
import { isElf } from './glibc.mjs'

// libxkbcommon-x11 crashes with a libxkbcommon of another version, so the host must not get one of
// these from its lib/ and another from the system.
const XKB = ['libxkbcommon.so.0', 'libxkbcommon-x11.so.0', 'libxcb-xkb.so.1']

const LICENCES = 'THIRD-PARTY-LICENSES.txt'

function checkLibraries(lib) {
  const missing = XKB.filter((name) => !existsSync(join(lib, name)))
  if (missing.length) {
    throw new Error(`${lib} has no ${missing.join(', ')}, which the host needs: make the host with scripts/build-host-linux.sh`)
  }
}

/**
 * Puts the host and karui-rescue in `out`. The user starts the one called `name`: on Linux that is
 * karui-rescue, as the system may be too old to load the host. They find each other by these names.
 */
function placeHost(hostDir, out, name, platform) {
  if (!existsSync(join(hostDir, LICENCES))) {
    const script = platform === 'win' ? 'build-host-windows.ps1' : 'build-host-linux.sh'
    throw new Error(`${hostDir} has no ${LICENCES}, which has to come with the host: make the host with scripts/${script}`)
  }
  cpSync(join(hostDir, LICENCES), join(out, LICENCES))
  if (platform === 'win') {
    cpSync(join(hostDir, 'karui.exe'), join(out, `${name}.exe`))
    cpSync(join(hostDir, 'karui-rescue.exe'), join(out, `${name}-rescue.exe`))
    // Beside the program, where Windows looks first.
    for (const file of readdirSync(hostDir)) if (/\.dll$/i.test(file)) cpSync(join(hostDir, file), join(out, file))
  } else {
    for (const [from, to] of [['karui-rescue', name], ['karui', `${name}-host`]]) {
      cpSync(join(hostDir, from), join(out, to))
      chmodSync(join(out, to), 0o755)
    }
    const lib = join(hostDir, 'lib')
    checkLibraries(lib)
    cpSync(lib, join(out, 'lib'), { recursive: true })
  }
}

/**
 * The folders of the packages the app in `appDir` needs at run time, relative to it. A package is
 * looked up as Node does, from the one that needs it upwards, so nested versions keep their place.
 * Peer dependencies are not followed: npm's own are the app's to list.
 */
function productionModules(appDir) {
  const found = new Set()
  const visit = (dir) => {
    const { dependencies, optionalDependencies } = JSON.parse(readFileSync(join(dir, 'package.json'), 'utf8'))
    for (const name of Object.keys({ ...dependencies, ...optionalDependencies })) {
      let from = dir
      while (!existsSync(join(from, 'node_modules', name, 'package.json')) && from !== appDir) from = dirname(from)
      const module = join(from, 'node_modules', name)
      if (!existsSync(join(module, 'package.json'))) {
        if (optionalDependencies?.[name]) continue
        throw new Error(`${name}, which ${relative(appDir, dir) || 'the app'} depends on, is not installed`)
      }
      const path = relative(appDir, module)
      if (found.has(path)) continue
      found.add(path)
      visit(module)
    }
  }
  visit(appDir)
  return [...found]
}

// What electron-builder leaves out of packages (its excludedNames, excludedExts and
// NodeModuleCopyHelper), so that both engines ship the same files.
const NOT_SHIPPED = new Set(
  ('.git .hg .svn CVS RCS SCCS __pycache__ .DS_Store thumbs.db .gitignore .gitkeep .gitattributes .npmignore .idea .vs ' +
    '.flowconfig .jshintrc .eslintrc .circleci .yarn-integrity .yarn-metadata.json yarn-error.log yarn.lock ' +
    'package-lock.json npm-debug.log pnpm-lock.yaml bun.lock bun.lockb appveyor.yml .travis.yml circle.yml .nyc_output ' +
    '.husky .github electron-builder.env node_modules CHANGELOG.md ChangeLog changelog.md Changelog.md Changelog ' +
    'binding.gyp node_gyp_bins').split(' ')
)
const NOT_SHIPPED_EXTENSION = /\.(iml|hprof|orig|pyc|pyo|rbc|swp|csproj|sln|suo|xproj|cc|d\.ts|mk|a|o|obj|forge-meta|pdb)$/
const NOT_SHIPPED_AT_TOP = /^(readme(\.md|\.markdown)?|tests?|__tests__|powered-test|examples?|\.bin|\.coveralls\.yml|karma\.conf\.js)$/i

function copyModule(from, to, platform) {
  cpSync(from, to, {
    recursive: true,
    dereference: true,
    filter: (source) => {
      if (source === from) return true
      const name = basename(source)
      if (NOT_SHIPPED.has(name) || NOT_SHIPPED_EXTENSION.test(name)) return false
      if (platform !== 'win' && /\.(exe|dll)$/.test(name)) return false
      return !(dirname(source) === from && NOT_SHIPPED_AT_TOP.test(name))
    }
  })
}

/** Makes the Linux programs under `dir` executable: npm can unpack them without the bit, and an
 * app can't add it inside a read-only AppImage. */
function makeProgramsExecutable(dir) {
  for (const entry of readdirSync(dir, { recursive: true, withFileTypes: true })) {
    const file = join(entry.parentPath, entry.name)
    if (entry.isFile() && isElf(file)) chmodSync(file, 0o755)
  }
}

/** electron-builder.yml's extraResources, as [from, to] pairs. */
function extraResources({ builder }) {
  return [builder.extraResources ?? []].flat().map((entry) => {
    const { from, to = from, ...rest } = typeof entry === 'string' ? { from: entry } : entry
    if (Object.keys(rest).length || /[*$]/.test(from + to)) {
      throw new Error('extraResources with a filter, pattern or macro is not supported')
    }
    return [from, to]
  })
}

/**
 * Assembles the KarUI build in `built` (buildApp's) around the host in `hostDir`, in `out`, which
 * is replaced. Returns `out`.
 */
export function assemble({ built, hostDir, appConfig, out, platform }) {
  const { dir, pkg, version } = appConfig
  // KarUI names the data folder after productName, and installed apps' folder has the name.
  if (pkg.productName) throw new Error(`package.json must not have a productName: it would move the data folder from ${pkg.name}`)
  rmSync(out, { recursive: true, force: true })
  const app = join(out, 'resources/app')
  mkdirSync(app, { recursive: true })
  placeHost(hostDir, out, executableName(appConfig, platform), platform)

  const { scripts, devDependencies, ...shipped } = pkg
  writeFileSync(join(app, 'package.json'), JSON.stringify({ ...shipped, version }, null, 2) + '\n')
  if (existsSync(join(dir, 'LICENSE'))) cpSync(join(dir, 'LICENSE'), join(app, 'LICENSE'))
  cpSync(join(built, 'out'), join(app, 'out'), { recursive: true })
  // Its node_modules can be a link: resolved, so that what is found is relative to one root.
  const modules = realpathSync(join(built, 'node_modules'))
  for (const path of productionModules(built)) {
    copyModule(join(modules, relative('node_modules', path)), join(app, path), platform)
  }
  if (platform === 'linux') makeProgramsExecutable(join(app, 'node_modules'))

  const extra = extraResources(appConfig)
  for (const [from, to] of extra) cpSync(join(dir, from), join(out, 'resources', to), { recursive: true })
  writeFileSync(join(out, 'resources/karui-app.json'), JSON.stringify({ name: productName(appConfig) }) + '\n')
  // What the app loads from its own resources/ (`?asset` imports), less what went above.
  if (existsSync(join(dir, 'resources'))) {
    const moved = new Set(extra.map(([from]) => join(dir, from)))
    cpSync(join(dir, 'resources'), join(app, 'resources'), { recursive: true, filter: (source) => !moved.has(source) })
  }
  return out
}
