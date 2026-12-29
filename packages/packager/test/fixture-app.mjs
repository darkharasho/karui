// A small app shaped like HML, and a host dir whose host is a real ELF file that does nothing.
import { spawnSync } from 'node:child_process'
import { chmodSync, copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { afterAll } from 'vitest'

export const stubElf = join(dirname(fileURLToPath(import.meta.url)), 'fixtures/needs-glibc-2.17.so')
const ELF = Buffer.from([0x7f, 0x45, 0x4c, 0x46, 2, 1, 1, 0])

const root = mkdtempSync(join(tmpdir(), 'karui-packager-'))
afterAll(() => rmSync(root, { recursive: true, force: true }))

/** An empty folder of the calling test file's own. */
export const tempDir = (name) => mkdtempSync(join(root, `${name}-`))

/** The folder's path with short names (LONGNA~1) in it, or as it was on a drive that has none. Windows only. */
export function shortPath(path) {
  const script = '(New-Object -ComObject Scripting.FileSystemObject).GetFolder($env:LONG_PATH).ShortPath'
  const run = spawnSync('pwsh.exe', ['-NoProfile', '-Command', script], { env: { ...process.env, LONG_PATH: path }, encoding: 'utf8' })
  if (run.status !== 0) throw new Error(`no short path of ${path}: ${run.stderr}`)
  return run.stdout.trim()
}

export function write(file, content, mode = 0o644) {
  mkdirSync(dirname(file), { recursive: true })
  writeFileSync(file, content)
  chmodSync(file, mode)
}

const BUILDER_YML = `appId: com.example.hml
productName: HML
directories:
  buildResources: build
extraResources:
  - from: resources/ecosystem-snapshot.json
    to: ecosystem-snapshot.json
publish:
  - provider: github
    owner: someone
    repo: hml
    releaseType: draft
win:
  executableName: hml
nsis:
  artifactName: \${name}-\${version}-setup.\${ext}
linux:
  target:
    - AppImage
  maintainer: someone
  category: Utility
appImage:
  artifactName: \${name}-\${version}.\${ext}
npmRebuild: false
`

/** The app's sources, with its KarUI build's output beside them, as buildApp leaves both. */
export function fixtureApp({ packageJson = {} } = {}) {
  const dir = tempDir('app')
  const json = (file, value) => write(join(dir, file), JSON.stringify(value))
  const pkg = (path, value) => json(`node_modules/${path}/package.json`, { version: '1.0.0', ...value })
  json('package.json', {
    name: 'hml',
    version: '1.2.3',
    description: 'A fixture',
    author: 'someone',
    main: './out/main/index.js',
    scripts: { postinstall: 'exit 1' },
    dependencies: { zustand: '^5.0.0', '7zip-bin': '^5.0.0' },
    devDependencies: { vitest: '^5.0.0', electron: '^44.0.0' },
    ...packageJson
  })
  write(join(dir, 'electron-builder.yml'), BUILDER_YML)
  write(join(dir, 'LICENSE'), 'the licence')
  write(join(dir, 'out/main/index.js'), 'main')
  write(join(dir, 'out/renderer/index.html'), 'renderer')
  write(join(dir, 'resources/icon.png'), 'icon')
  write(join(dir, 'resources/ecosystem-snapshot.json'), '{"games":[]}')
  // zustand -> shared@2 (nested) -> deep (hoisted); shared@1, at the top, is only vitest's.
  pkg('zustand', { name: 'zustand', dependencies: { shared: '2' }, optionalDependencies: { absent: '1' } })
  write(join(dir, 'node_modules/zustand/index.js'), 'zustand')
  write(join(dir, 'node_modules/zustand/README.md'), 'read me')
  pkg('zustand/node_modules/shared', { name: 'shared', version: '2.0.0', dependencies: { deep: '1' } })
  pkg('deep', { name: 'deep' })
  pkg('shared', { name: 'shared' })
  pkg('vitest', { name: 'vitest', dependencies: { shared: '1' } })
  pkg('electron', { name: 'electron' })
  pkg('7zip-bin', { name: '7zip-bin' })
  // npm can unpack it without its executable bit.
  write(join(dir, 'node_modules/7zip-bin/linux/x64/7za'), ELF)
  write(join(dir, 'node_modules/7zip-bin/win/x64/7za.exe'), 'MZ')
  return dir
}

/** The licences of what is in the host. */
export const LICENCES = 'THIRD-PARTY-LICENSES.txt'

/** The libraries a Linux host comes with. */
export const XKB = ['libxcb-xkb.so.1', 'libxkbcommon-x11.so.0', 'libxkbcommon.so.0']

/** A host dir, with `libraries` in lib/ besides libextra. */
export function fixtureHost(libraries = XKB) {
  const dir = tempDir('host')
  copyFileSync(stubElf, join(dir, 'karui'))
  // npm's and CI's archives can lose the executable bit.
  write(join(dir, 'karui-rescue'), Buffer.concat([readFileSync(stubElf), Buffer.from('rescue')]))
  write(join(dir, LICENCES), 'the licences')
  mkdirSync(join(dir, 'lib'))
  for (const name of ['libextra.so.1', ...libraries]) copyFileSync(stubElf, join(dir, 'lib', name))
  return dir
}

/** A 64-bit Windows program that does nothing but need `libraries`. */
export function stubExe(libraries = []) {
  const [sectionAt, section] = [0x1000, 0x200]
  const exe = Buffer.alloc(0x400)
  exe.write('MZ')
  exe.writeUInt32LE(0x40, 0x3c)
  exe.write('PE\0\0', 0x40, 'latin1')
  exe.writeUInt16LE(0x8664, 0x44)
  exe.writeUInt16LE(1, 0x46) // sections
  exe.writeUInt16LE(0xf0, 0x54) // size of the optional header
  exe.writeUInt16LE(0x0022, 0x56)
  const optional = 0x58
  exe.writeUInt16LE(0x20b, optional)
  exe.writeUInt32LE(0x1000, optional + 32) // section alignment
  exe.writeUInt32LE(0x200, optional + 36) // file alignment
  exe.writeUInt32LE(0x2000, optional + 56) // image size
  exe.writeUInt32LE(0x200, optional + 60) // headers' size
  exe.writeUInt16LE(3, optional + 68)
  exe.writeUInt32LE(16, optional + 108)
  if (libraries.length) exe.writeUInt32LE(sectionAt, optional + 120) // the import table
  const header = optional + 0xf0
  exe.write('.rdata', header)
  for (const [at, value] of [[8, 0x200], [12, sectionAt], [16, 0x200], [20, section], [36, 0x40000040]]) {
    exe.writeUInt32LE(value, header + at)
  }
  libraries.forEach((library, i) => {
    const name = 0x100 + i * 32
    exe.writeUInt32LE(sectionAt + name, section + i * 20 + 12)
    exe.write(library, section + name, 'latin1')
  })
  return exe
}

/** A Windows host dir, whose host needs `libraries`, and the library beside it `runtime`. */
export function fixtureHostWin({ libraries = ['VCRUNTIME140.dll', 'KERNEL32.dll'], rescue = ['KERNEL32.dll'], runtime = ['KERNEL32.dll'] } = {}) {
  const dir = tempDir('host-win')
  write(join(dir, 'karui.exe'), stubExe(libraries))
  write(join(dir, 'karui-rescue.exe'), Buffer.concat([stubExe(rescue), Buffer.from('rescue')]))
  write(join(dir, 'vcruntime140.dll'), stubExe(runtime))
  write(join(dir, LICENCES), 'the licences')
  return dir
}
