import { test } from 'node:test'
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { mkdtempSync, mkdirSync, writeFileSync, readFileSync, existsSync, readdirSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, dirname } from 'node:path'
import { fileURLToPath } from 'node:url'
import { prepareProfile } from '../prepare-profile.mjs'

const here = dirname(fileURLToPath(import.meta.url))
const script = join(here, '..', 'prepare-profile.mjs')

// A tiny stand-in fixture, so the test does not depend on the recorded catalog's size.
function makeFixture() {
  const dir = mkdtempSync(join(tmpdir(), 'karui-fixture-'))
  mkdirSync(join(dir, 'cache'))
  writeFileSync(
    join(dir, 'settings.json'),
    JSON.stringify({ steamRootOverride: null, favoriteGames: ['lethal-company', 'repo', 'valheim'] })
  )
  writeFileSync(join(dir, 'cache', 'ecosystem.json'), JSON.stringify({ games: [], fetchedAt: '2020-01-01T00:00:00.000Z' }))
  writeFileSync(join(dir, 'README.md'), 'x')
  return dir
}
const readJson = (p) => JSON.parse(readFileSync(p, 'utf8'))

test('refreshes_and_points_steam_inside', async () => {
  const fixture = makeFixture()
  const appData = mkdtempSync(join(tmpdir(), 'karui-appdata-'))
  try {
    const now = new Date('2026-12-20T12:34:56.000Z')
    await prepareProfile(fixture, appData, now)
    const eco = readJson(join(appData, 'hml', 'cache', 'ecosystem.json'))
    assert.equal(eco.fetchedAt, now.toISOString())
    const settings = readJson(join(appData, 'hml', 'settings.json'))
    assert.ok(settings.steamRootOverride.startsWith(appData))
    assert.deepEqual(readdirSync(settings.steamRootOverride), [])
    assert.deepEqual(settings.favoriteGames, ['lethal-company', 'repo', 'valheim'])
    // The fixture itself is never modified.
    assert.equal(readJson(join(fixture, 'cache', 'ecosystem.json')).fetchedAt, '2020-01-01T00:00:00.000Z')
  } finally {
    rmSync(fixture, { recursive: true, force: true })
    rmSync(appData, { recursive: true, force: true })
  }
})

test('cli_prepares_profile', () => {
  const fixture = makeFixture()
  const appData = mkdtempSync(join(tmpdir(), 'karui-appdata-'))
  try {
    execFileSync('node', [script, fixture, appData, '--now', '2026-12-20T01:02:03.000Z'], { stdio: 'pipe' })
    assert.equal(readJson(join(appData, 'hml', 'cache', 'ecosystem.json')).fetchedAt, '2026-12-20T01:02:03.000Z')
    const settings = readJson(join(appData, 'hml', 'settings.json'))
    assert.ok(settings.steamRootOverride.startsWith(appData))
    assert.ok(existsSync(settings.steamRootOverride))
  } finally {
    rmSync(fixture, { recursive: true, force: true })
    rmSync(appData, { recursive: true, force: true })
  }
})

test('recorded_fixture_has_expected_settings', () => {
  const dir = join(here, '..', 'fixtures', 'hml-profile')
  const s = readJson(join(dir, 'settings.json'))
  assert.deepEqual(s.favoriteGames, ['lethal-company', 'repo', 'valheim'])
  assert.equal(s.lastGame, 'repo')
  assert.equal(s.updateNotifications, false)
  assert.ok(Array.isArray(readJson(join(dir, 'cache', 'ecosystem.json')).games))
})
