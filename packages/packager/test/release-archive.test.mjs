import { spawnSync } from 'node:child_process'
import { chmodSync, existsSync, readFileSync, readlinkSync, rmSync, symlinkSync, utimesSync } from 'node:fs'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { describe, expect, it } from 'vitest'
import { writeArchive } from '../../../scripts/build-release-archive.mjs'
import { linkPackages } from '../src/build-app.mjs'
import { fixtureHost, fixtureHostWin, LICENCES, tempDir, write } from './fixture-app.mjs'

const script = fileURLToPath(new URL('../../../scripts/build-release-archive.mjs', import.meta.url))

function tree(mode) {
  const dir = tempDir('tree')
  // Written in another order, and unpacked with other modes, as from a CI artifact.
  const files = ['host/karui', 'package.json', 'node_modules/a/index.js']
  for (const name of mode === 0o600 ? files.reverse() : files) write(join(dir, name), name, mode)
  return dir
}

// GNU tar makes the archives, on Linux only.
describe.skipIf(process.platform !== 'linux')('writeArchive', () => {
  it('gives the same bytes for the same files', () => {
    const [a, b] = [tree(0o644), tree(0o600)]
    utimesSync(join(b, 'package.json'), 1, 1)
    chmodSync(join(b, 'host'), 0o700)
    const out = tempDir('out')
    writeArchive({ dir: a, file: join(out, 'a.tar.gz'), time: 1_700_000_000 })
    writeArchive({ dir: b, file: join(out, 'b.tar.gz'), time: 1_700_000_000 })
    expect(readFileSync(join(out, 'a.tar.gz')).equals(readFileSync(join(out, 'b.tar.gz')))).toBe(true)
    const list = spawnSync('tar', ['-tvzf', join(out, 'a.tar.gz')], { encoding: 'utf8' }).stdout
    expect(list).toMatch(/^-rwxr-xr-x 0\/0 .* \.\/host\/karui$/m)
    expect(list).toMatch(/^-rw-r--r-- 0\/0 .* \.\/package\.json$/m)
  })

  it('refuses a link, which Windows may not unpack', () => {
    const dir = tree(0o644)
    symlinkSync('package.json', join(dir, 'link'))
    const file = join(tempDir('out'), 'a.tar.gz')
    expect(() => writeArchive({ dir, file, time: 0 })).toThrow(/link is a link or/)
    expect(existsSync(file)).toBe(false)
  })
})

describe('build-release-archive', () => {
  it.each([['linux', fixtureHost], ['win', fixtureHostWin]])('refuses a %s host without the licences', (platform, host) => {
    const dir = host()
    rmSync(join(dir, LICENCES))
    for (const name of ['msvcp140.dll', 'vcruntime140_1.dll']) write(join(dir, name), name)
    const run = spawnSync(process.execPath, [script, '--host', dir, '--platform', platform, '--version', '1.2.3', '--out', tempDir('out')], { encoding: 'utf8' })
    expect(run.stderr).toMatch(/has no THIRD-PARTY-LICENSES\.txt/)
    expect(run.status).toBe(1)
  })
})

describe('linkPackages', () => {
  it("makes npm's links in an unpacked archive, once", () => {
    const repo = tempDir('repo')
    for (const name of ['react-dom', 'vite-plugin']) write(join(repo, 'packages', name, 'package.json'), name)
    write(join(repo, 'node_modules/js-yaml/package.json'), '{}')
    linkPackages(repo)
    linkPackages(repo)
    for (const name of ['react-dom', 'vite-plugin']) {
      expect(readFileSync(join(repo, 'node_modules/@karui', name, 'package.json'), 'utf8')).toBe(name)
      expect(readlinkSync(join(repo, 'node_modules/@karui', name))).toContain(name)
    }
  })
})
