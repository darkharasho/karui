// A small app shaped like HML, and a host dir whose host is a real ELF file that does nothing.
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

/** A host dir, with `libraries` in lib/ besides libextra. */
export function fixtureHost(libraries = []) {
  const dir = tempDir('host')
  copyFileSync(stubElf, join(dir, 'karui'))
  // npm's and CI's archives can lose the executable bit.
  write(join(dir, 'karui-rescue'), Buffer.concat([readFileSync(stubElf), Buffer.from('rescue')]))
  mkdirSync(join(dir, 'lib'))
  for (const name of ['libextra.so.1', ...libraries]) copyFileSync(stubElf, join(dir, 'lib', name))
  return dir
}
