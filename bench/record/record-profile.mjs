// Records the bench's HML profile: runs HML's staged Electron build against an empty user data dir,
// waits for it to fetch the catalog from Thunderstore, and copies the result into the fixture.
// usage: node bench/record/record-profile.mjs --hml <hml checkout>
import { spawn } from 'node:child_process'
import { existsSync, mkdtempSync, mkdirSync, copyFileSync, writeFileSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, resolve, dirname } from 'node:path'
import { fileURLToPath } from 'node:url'

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..', '..')
const fixture = join(root, 'bench', 'fixtures', 'hml-profile')
const stage = join(root, 'target', 'stage', 'electron')

const args = process.argv.slice(2)
const hi = args.indexOf('--hml')
if (hi === -1 || !args[hi + 1]) {
  console.error('usage: node bench/record/record-profile.mjs --hml <hml checkout>')
  process.exit(2)
}
const hml = resolve(args[hi + 1])
const electron = join(hml, 'node_modules', 'electron', 'dist', 'electron')
if (!existsSync(electron)) throw new Error(`no Electron binary at ${electron}`)
if (!existsSync(join(stage, 'package.json'))) {
  throw new Error('target/stage/electron is missing; run: node scripts/stage-hml.mjs --hml <hml checkout>')
}

// HML's defaults (src/shared/types.ts Settings, store/settings.ts defaultSettings) with the bench's choices.
const settings = {
  gamePathOverrides: {},
  steamRootOverride: null,
  lastGame: 'repo',
  lastProfile: {},
  nexusDomainOverrides: {},
  manualLoaderKept: [],
  gameColors: true,
  updateNotifications: false,
  favoriteGames: ['lethal-company', 'repo', 'valheim'],
  nexusPagesInBrowser: false,
  trustedCatalogOwners: []
}

const tmp = mkdtempSync(join(tmpdir(), 'karui-record-'))
const cache = join(tmp, 'hml', 'cache', 'ecosystem.json')
// Keep HML off the real profile: it reads <XDG_CONFIG_HOME>/hml.
mkdirSync(join(tmp, 'hml'), { recursive: true })
writeFileSync(join(tmp, 'hml', 'settings.json'), JSON.stringify(settings, null, 2) + '\n')

const child = spawn(electron, [stage], {
  env: { ...process.env, XDG_CONFIG_HOME: tmp },
  detached: true,
  stdio: 'ignore'
})
const killGroup = () => {
  try { process.kill(-child.pid, 'SIGKILL') } catch { /* already gone */ }
}
try {
  const deadline = Date.now() + 60_000
  while (!existsSync(cache)) {
    if (Date.now() > deadline) throw new Error('HML did not write cache/ecosystem.json within 60 s')
    await new Promise((r) => setTimeout(r, 500))
  }
  await new Promise((r) => setTimeout(r, 1000)) // the write is atomic; this only lets it settle
} finally {
  killGroup()
}

mkdirSync(join(fixture, 'cache'), { recursive: true })
writeFileSync(join(fixture, 'settings.json'), JSON.stringify(settings, null, 2) + '\n')
copyFileSync(cache, join(fixture, 'cache', 'ecosystem.json'))
rmSync(tmp, { recursive: true, force: true })
console.log(`recorded ${fixture}`)
