#!/usr/bin/env node
// karui-pack: an app checkout and a KarUI host in, an installer and its update file out.
import { existsSync, rmSync } from 'node:fs'
import { homedir } from 'node:os'
import { join, resolve } from 'node:path'
import { parseArgs } from 'node:util'
import { readAppConfig } from './app-config.mjs'
import { assemble } from './assemble.mjs'
import { UsageError, buildApp, isInside, leavingUnchanged } from './build-app.mjs'
import { realPath, workFolder } from './folders.mjs'
import { CHANNELS, wrap } from './wrap.mjs'

const USAGE = `usage: karui-pack --app <checkout> [--ref <commit>] --host <dir> --out <dir> --platform linux|win
                  --channel latest|karui|electron --engine karui|electron [--version <x.y.z>] [--feed <url>] [--sign]`

const text = { type: 'string' }
const OPTIONS = {
  app: text, ref: text, host: text, out: text, platform: text, channel: text, engine: text, version: text, feed: text,
  sign: { type: 'boolean' }
}

function readOptions() {
  let values
  try {
    ;({ values } = parseArgs({ options: OPTIONS }))
  } catch (e) {
    throw new UsageError(`${e.message}\n${USAGE}`)
  }
  const oneOf = (name, allowed) => {
    if (!allowed.includes(values[name])) throw new UsageError(`--${name} must be ${allowed.join(' or ')}\n${USAGE}`)
  }
  oneOf('platform', ['linux', 'win'])
  oneOf('channel', CHANNELS)
  oneOf('engine', ['karui', 'electron'])
  if (values.sign && values.platform !== 'win') throw new UsageError('--sign is for --platform win')
  // The Electron build has no host.
  for (const name of ['app', 'out', ...(values.engine === 'karui' ? ['host'] : [])]) {
    if (!values[name]) throw new UsageError(`--${name} is missing\n${USAGE}`)
    values[name] = resolve(values[name].replace(/^~(?=\/|$)/, homedir()))
  }
  if (values.version && !/^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$/.test(values.version)) {
    throw new UsageError(`--version ${values.version} is not x.y.z`)
  }
  if (!existsSync(join(values.app, 'package.json'))) throw new UsageError(`${values.app} is not an app checkout`)
  const programs = values.platform === 'win' ? ['karui.exe', 'karui-rescue.exe'] : ['karui', 'karui-rescue']
  for (const name of programs) {
    if (values.host && !existsSync(join(values.host, name))) throw new UsageError(`${values.host} has no ${name}`)
  }
  // Last, so that the rest can be checked anywhere.
  if (values.platform === 'win' && process.platform !== 'win32') throw new UsageError('--platform win needs Windows')
  return values
}

function pack({ app, ref, host, out, platform, channel, engine, version, feed, sign }) {
  app = realPath(app)
  out = realPath(out)
  if (isInside(app, out)) throw new UsageError(`${out} is inside ${app}, which is read-only`)
  // Outside any repository: electron-builder looks for a workspace root above the app.
  const work = workFolder()
  try {
    // buildApp checks the checkout too; electron-builder runs after it.
    return leavingUnchanged(app, () => {
      const built = buildApp({ app, ref, out: work, engines: [engine], forPackaging: true })
      const appConfig = readAppConfig(built.source, { version })
      const unpacked =
        engine === 'karui' &&
        assemble({ built: built.karui, hostDir: host, appConfig, out: join(work, 'unpacked'), platform })
      return wrap({ unpacked, appConfig, out, platform, channel, engine, feed, sign })
    })
  } finally {
    rmSync(work, { recursive: true, force: true })
  }
}

try {
  for (const file of pack(readOptions())) console.log(`karui-pack: ${file}`)
} catch (e) {
  console.error(`karui-pack: ${e.message}`)
  process.exitCode = e instanceof UsageError ? 2 : 1
}
