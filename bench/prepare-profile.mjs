// Seeds a fresh HML profile for one bench run: <appDataDir>/hml (userData) plus an empty Steam root.
import { cp, mkdir, readFile, writeFile, rm } from 'node:fs/promises'
import { resolve, join } from 'node:path'
import { pathToFileURL } from 'node:url'

export async function prepareProfile(fixtureDir, appDataDir, now) {
  const appData = resolve(appDataDir)
  const userData = join(appData, 'hml')
  const steamEmpty = join(appData, 'steam-empty')
  await rm(userData, { recursive: true, force: true })
  await cp(resolve(fixtureDir), userData, { recursive: true })
  await rm(join(userData, 'README.md'), { force: true })
  await rm(steamEmpty, { recursive: true, force: true })
  await mkdir(steamEmpty, { recursive: true })

  const settingsPath = join(userData, 'settings.json')
  const settings = JSON.parse(await readFile(settingsPath, 'utf8'))
  settings.steamRootOverride = steamEmpty
  await writeFile(settingsPath, JSON.stringify(settings, null, 2) + '\n')

  const ecoPath = join(userData, 'cache', 'ecosystem.json')
  const eco = JSON.parse(await readFile(ecoPath, 'utf8'))
  eco.fetchedAt = now.toISOString()
  await writeFile(ecoPath, JSON.stringify(eco))
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const args = process.argv.slice(2)
  const i = args.indexOf('--now')
  let now = new Date()
  if (i !== -1) {
    now = new Date(args[i + 1])
    if (Number.isNaN(now.getTime())) {
      console.error(`prepare-profile: invalid --now ${args[i + 1]}`)
      process.exit(2)
    }
    args.splice(i, 2)
  }
  if (args.length !== 2) {
    console.error('usage: node bench/prepare-profile.mjs <fixtureDir> <appDataDir> [--now <iso>]')
    process.exit(2)
  }
  await prepareProfile(args[0], args[1], now)
}
