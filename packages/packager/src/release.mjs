// What a release carries: one build per update channel, each made by karui-pack.
import { spawnSync } from 'node:child_process'
import { existsSync, readdirSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

function check(name, value, allowed) {
  if (!allowed.includes(value)) throw new Error(`${name} must be ${allowed.join(' or ')}, not ${JSON.stringify(value)}`)
}

/**
 * The builds of one release for `platform` (`linux` or `win`). `defaultEngine` is what today's
 * installs, on the `latest` channel, get; `karuiChannelEngine` is what the beta's users get. The
 * `electron` channel is always Electron: karui-rescue installs from it.
 */
export function planRelease({ defaultEngine, karuiChannelEngine, platform }) {
  check('defaultEngine', defaultEngine, ['karui', 'electron'])
  check('karuiChannelEngine', karuiChannelEngine, ['karui', 'electron'])
  check('platform', platform, ['linux', 'win'])
  return [
    { channel: 'latest', engine: defaultEngine },
    { channel: 'karui', engine: karuiChannelEngine },
    { channel: 'electron', engine: 'electron' }
  ]
}

/** Runs karui-pack in a process of its own. */
function karuiPack(args) {
  const cli = join(dirname(fileURLToPath(import.meta.url)), 'cli.mjs')
  const run = spawnSync(process.execPath, [cli, ...args], { stdio: 'inherit' })
  if (run.status !== 0) throw new Error(`karui-pack failed (${run.status ?? run.signal ?? run.error?.message})`)
}

/**
 * Makes every build of a release, each in `out/<channel>`, and returns their files. `config` has
 * planRelease's two engines. The files go to one GitHub release, so no two may share a name.
 */
export function packRelease({ app, config, host, out, platform, sign, pack = karuiPack }) {
  const plan = planRelease({ ...config, platform })
  if (existsSync(out) && readdirSync(out).length) throw new Error(`${out} is not empty`)
  const madeBy = new Map()
  return plan.flatMap(({ channel, engine }) => {
    const dir = join(out, channel)
    const args = ['--app', app, '--platform', platform, '--channel', channel, '--engine', engine, '--out', dir]
    if (engine === 'karui') args.push('--host', host)
    if (sign) args.push('--sign')
    pack(args)
    return readdirSync(dir).map((name) => {
      if (madeBy.has(name)) throw new Error(`${name} is in both the ${madeBy.get(name)} and the ${channel} build`)
      madeBy.set(name, channel)
      return join(dir, name)
    })
  })
}
