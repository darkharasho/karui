// Puts an HML user's data in a home folder: settings, two games, three mods in three profiles, and
// one secret of each kind HML keeps. Everything is written as HML writes it, so that HML has no
// reason to change it.
import { randomBytes } from 'node:crypto'
import { mkdirSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { dataFolder, sha256 } from './lib.mjs'

const GAMES = ['lethal-company', 'repo']
/** The sync code of the profile whose owner key is among the secrets. */
export const SYNC_CODE = 'TESTC0DE2345'
export const OWNER = { game: 'repo', profileId: 'shared' }

const mod = (name, version) => ({ id: name, name, version, enabled: true })

/** Writes everything but the secrets, which only an app can encrypt. */
export function seedProfile(home) {
  const folder = dataFolder(home)
  const write = (path, content) => {
    mkdirSync(dirname(join(folder, path)), { recursive: true })
    writeFileSync(join(folder, path), typeof content === 'object' && !Buffer.isBuffer(content) ? JSON.stringify(content, null, 2) : content)
  }
  for (const game of GAMES) mkdirSync(join(home, 'Games', game), { recursive: true })
  write('settings.json', {
    gamePathOverrides: Object.fromEntries(GAMES.map((game) => [game, join(home, 'Games', game)])),
    steamRootOverride: null,
    lastGame: 'repo',
    lastProfile: { repo: 'main', 'lethal-company': 'default' },
    nexusDomainOverrides: {},
    manualLoaderKept: ['repo'],
    gameColors: false,
    updateNotifications: false,
    favoriteGames: ['lethal-company'],
    nexusPagesInBrowser: false,
    trustedCatalogOwners: ['darkharasho']
  })

  const profile = (game, id, name, mods, more = {}) => {
    const profileFolder = `games/${game}/profiles/${id}`
    const installed = mods.map(({ enabled, ...about }) => {
      const files = [`BepInEx/plugins/${about.id}/${about.id}.dll`, `BepInEx/plugins/${about.id}/données.json`]
      write(`${profileFolder}/${files[0]}`, randomBytes(20_000))
      write(`${profileFolder}/${files[1]}`, { about: about.name })
      return {
        ...about,
        source: { kind: 'local', fileName: `${about.id}.zip`, sha256: sha256(about.id) },
        enabled,
        files,
        disableable: [files[0]],
        installedAt: '2026-11-02T10:00:00.000Z'
      }
    })
    write(`${profileFolder}/BepInEx/config/settings.cfg`, '[General]\nVolume = 0.5\n')
    write(`${profileFolder}/hml-profile.json`, { formatVersion: 1, id, name, game, createdAt: '2026-11-01T10:00:00.000Z', mods: installed, ...more })
  }
  profile('lethal-company', 'default', 'Default', [mod('MoreSuits', '1.4.1')])
  profile('repo', 'main', 'Main', [mod('QueueUp', '0.3.0')])
  // Its last publish is still due, as after a day offline. HML tries again with the owner key: if it
  // couldn't read that, it would write here that the profile is orphaned.
  profile(OWNER.game, OWNER.profileId, 'Shared', [mod('BiggerCart', '2.0.0')], {
    sync: { role: 'owner', code: SYNC_CODE, revision: 3, digest: sha256('an older revision'), pending: true }
  })
}

/** New secrets, by the path HML keeps each at. */
export function newSecrets(home) {
  const folder = join(dataFolder(home), 'secrets')
  mkdirSync(folder, { recursive: true })
  const text = (bytes) => randomBytes(bytes).toString('base64url')
  return [
    { name: 'GitHub token', file: join(folder, 'github-token.bin'), text: `ghp_${text(27)}` },
    { name: 'Nexus sign-in', file: join(folder, 'nexus-key.bin'), text: text(48) },
    { name: 'owner key', file: join(folder, `sync-${SYNC_CODE}.bin`), text: text(32) }
  ]
}
