#!/usr/bin/env node
// karui-release: every build of an app's release for one platform.
import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { parseArgs } from 'node:util'
import { packRelease } from './release.mjs'

const USAGE = 'usage: karui-release --app <checkout> --config <karui.json> --host <dir> --out <dir> --platform linux|win [--sign]'
const text = { type: 'string' }

function readOptions() {
  try {
    const options = { app: text, config: text, host: text, out: text, platform: text, sign: { type: 'boolean' } }
    const { values } = parseArgs({ options })
    for (const name of ['app', 'config', 'host', 'out', 'platform']) {
      if (!values[name]) throw new Error(`--${name} is missing`)
    }
    return values
  } catch (e) {
    console.error(`karui-release: ${e.message}\n${USAGE}`)
    process.exit(2)
  }
}

const { app, config, host, out, platform, sign } = readOptions()
try {
  const files = packRelease({
    app: resolve(app),
    config: JSON.parse(readFileSync(config, 'utf8')),
    host: resolve(host),
    out: resolve(out),
    platform,
    sign
  })
  for (const file of files) console.log(`karui-release: ${file}`)
} catch (e) {
  console.error(`karui-release: ${e.message}`)
  process.exitCode = 1
}
