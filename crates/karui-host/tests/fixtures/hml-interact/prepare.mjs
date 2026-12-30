// Seeds one interaction scenario's world: the bench's HML profile, plus a Lethal Company profile
// with one Thunderstore mod (a disableable plugin, a BepInEx config file, a loader log and a
// cached package index entry), a zip to drop, and the app folder that runs HML's real main with
// fixture-answered fetch (entry.js, browse.json, github-readme.md).
//
//   node prepare.mjs <appDataDir> <stageDir>
//
// Layout under <appDataDir>: hml/ (userData), steam-empty/, app/ (--app-dir), drop/DropMod.zip.
import { copyFile, mkdir, readFile, writeFile } from 'node:fs/promises'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { crc32, deflateSync } from 'node:zlib'
import { prepareProfile } from '../../../../../bench/prepare-profile.mjs'

const here = dirname(fileURLToPath(import.meta.url))
const repo = resolve(here, '../../../../..')

export const GAME = 'lethal-company'
export const PROFILE = 'default'
export const MOD = 'KaruiTest-TableMod'
const PLUGIN = `BepInEx/plugins/${MOD}/TableMod.dll`

/** A PNG of one colour. */
function solidPng(width, height, [r, g, b]) {
  const chunk = (type, data) => {
    const head = Buffer.alloc(8)
    head.writeUInt32BE(data.length, 0)
    head.write(type, 4, 'ascii')
    const crc = Buffer.alloc(4)
    crc.writeUInt32BE(crc32(Buffer.concat([Buffer.from(type, 'ascii'), data])) >>> 0, 0)
    return Buffer.concat([head, data, crc])
  }
  const ihdr = Buffer.alloc(13)
  ihdr.writeUInt32BE(width, 0)
  ihdr.writeUInt32BE(height, 4)
  ihdr[8] = 8 // bit depth
  ihdr[9] = 2 // RGB
  const row = Buffer.alloc(1 + width * 3)
  for (let x = 0; x < width; x++) row.set([r, g, b], 1 + x * 3)
  const raw = Buffer.concat(Array.from({ length: height }, () => row))
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk('IHDR', ihdr),
    chunk('IDAT', deflateSync(raw)),
    chunk('IEND', Buffer.alloc(0))
  ])
}

/** A zip of stored (uncompressed) entries. */
function storedZip(entries) {
  const locals = []
  const centrals = []
  let offset = 0
  for (const [name, text] of entries) {
    const data = Buffer.from(text)
    const nameBuf = Buffer.from(name)
    const crc = crc32(data) >>> 0
    const local = Buffer.alloc(30)
    local.writeUInt32LE(0x04034b50, 0)
    local.writeUInt16LE(20, 4)
    local.writeUInt32LE(crc, 14)
    local.writeUInt32LE(data.length, 18)
    local.writeUInt32LE(data.length, 22)
    local.writeUInt16LE(nameBuf.length, 26)
    const central = Buffer.alloc(46)
    central.writeUInt32LE(0x02014b50, 0)
    central.writeUInt16LE(20, 4)
    central.writeUInt16LE(20, 6)
    central.writeUInt32LE(crc, 16)
    central.writeUInt32LE(data.length, 20)
    central.writeUInt32LE(data.length, 24)
    central.writeUInt16LE(nameBuf.length, 28)
    central.writeUInt32LE(offset, 42)
    locals.push(local, nameBuf, data)
    centrals.push(central, nameBuf)
    offset += local.length + nameBuf.length + data.length
  }
  const dir = Buffer.concat(centrals)
  const end = Buffer.alloc(22)
  end.writeUInt32LE(0x06054b50, 0)
  end.writeUInt16LE(entries.length, 8)
  end.writeUInt16LE(entries.length, 10)
  end.writeUInt32LE(dir.length, 12)
  end.writeUInt32LE(offset, 16)
  return Buffer.concat([...locals, dir, end])
}

async function put(file, data) {
  await mkdir(dirname(file), { recursive: true })
  await writeFile(file, data)
}

const CONFIG = `## Settings file was created by plugin TableMod v1.0.0
## Plugin GUID: KaruiTest.TableMod

[General]

## Draws a glow around the table.
# Setting type: Boolean
# Default value: true
Glow = true
`

export function logLines(from, to) {
  let out = ''
  for (let i = from; i <= to; i++) out += `[Info   :TableMod] log line ${i}\n`
  return out
}

export async function prepare(appDataDir, stageDir, now = new Date()) {
  const appData = resolve(appDataDir)
  const stage = resolve(stageDir)
  await prepareProfile(join(repo, 'bench/fixtures/hml-profile'), appData, now)
  const userData = join(appData, 'hml')

  const profileDir = join(userData, 'games', GAME, 'profiles', PROFILE)
  const mod = {
    id: MOD,
    name: 'TableMod',
    version: '1.0.0',
    source: { kind: 'thunderstore', fullName: MOD },
    enabled: true,
    files: [PLUGIN],
    disableable: [PLUGIN],
    installedAt: '2026-01-01T00:00:00.000Z'
  }
  await put(
    join(profileDir, 'hml-profile.json'),
    JSON.stringify(
      {
        formatVersion: 1,
        id: PROFILE,
        name: 'Default',
        game: GAME,
        createdAt: '2026-01-01T00:00:00.000Z',
        mods: [mod]
      },
      null,
      2
    )
  )
  await put(join(profileDir, PLUGIN), 'not a real plugin')
  await put(join(profileDir, 'BepInEx/config/KaruiTest.TableMod.cfg'), CONFIG)
  await put(join(profileDir, 'BepInEx/LogOutput.log'), logLines(1, 150))

  const version = {
    version: '1.0.0',
    dependencies: [],
    downloadUrl: 'https://thunderstore.io/package/download/KaruiTest/TableMod/1.0.0/',
    downloads: 1,
    fileSize: 1000,
    dateCreated: '2026-01-01T00:00:00.000Z'
  }
  const pkg = {
    fullName: MOD,
    owner: 'KaruiTest',
    name: 'TableMod',
    description: 'A test package with a README table.',
    iconUrl: 'https://gcdn.thunderstore.io/live/repository/icons/KaruiTest-TableMod-1.0.0.png',
    websiteUrl: '',
    packageUrl: 'https://thunderstore.io/c/lethal-company/p/KaruiTest/TableMod/',
    categories: [],
    rating: 0,
    totalDownloads: 1,
    dateUpdated: '2026-01-01T00:00:00.000Z',
    isPinned: false,
    isDeprecated: false,
    nsfw: false,
    versions: [version]
  }
  await put(
    join(userData, 'cache', 'thunderstore', `${GAME}.json`),
    JSON.stringify({ packages: [pkg], chunkUrls: [], fetchedAt: now.toISOString() })
  )

  const app = join(appData, 'app')
  const manifest = JSON.parse(await readFile(join(stage, 'package.json'), 'utf8'))
  manifest.main = 'entry.js'
  await put(join(app, 'package.json'), JSON.stringify(manifest, null, 2))
  await put(join(app, 'stage.json'), JSON.stringify({ stage }))
  await copyFile(join(here, 'entry.js'), join(app, 'entry.js'))
  await copyFile(join(here, 'engine-preload.js'), join(app, 'engine-preload.js'))
  await copyFile(join(here, 'table-mod-readme.md'), join(app, 'readme.md'))
  await copyFile(join(here, 'browse.json'), join(app, 'browse.json'))
  await copyFile(join(here, 'github-readme.md'), join(app, 'github-readme.md'))
  await put(join(app, 'cover.png'), solidPng(64, 64, [30, 110, 230]))

  await put(
    join(appData, 'drop', 'DropMod.zip'),
    storedZip([
      [
        'manifest.json',
        JSON.stringify({
          name: 'DropMod',
          version_number: '2.0.0',
          website_url: '',
          description: 'Dropped in a test',
          dependencies: []
        })
      ],
      ['README.md', '# DropMod\n'],
      ['DropMod.dll', 'not a real plugin either']
    ])
  )
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const args = process.argv.slice(2)
  if (args.length !== 2) {
    console.error('usage: node prepare.mjs <appDataDir> <stageDir>')
    process.exit(2)
  }
  await prepare(args[0], args[1])
}
