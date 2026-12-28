// The secrets of the signing account are in the environment of a whole release build. Only what signs
// may see them, not the build tools of the app. Names only here: values are never written or compared
// where a failure would show them.
import { spawnSync } from 'node:child_process'
import { existsSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { beforeEach, describe, expect, it, onTestFinished, vi } from 'vitest'
import { readAppConfig } from '../src/app-config.mjs'
import { buildApp } from '../src/build-app.mjs'
import { signFiles } from '../src/sign-win.mjs'
import { wrap } from '../src/wrap.mjs'
import { fixtureApp, tempDir, write } from './fixture-app.mjs'

const SECRETS = ['AZURE_CLIENT_ID', 'AZURE_CLIENT_SECRET', 'AZURE_TENANT_ID']
const secretNames = (env) => Object.keys(env).filter((name) => /^azure/i.test(name)).sort()

// Appends the names a program was given to a file, and makes what the program it stands for would have.
const RECORD = `#!/usr/bin/env node
const { appendFileSync, mkdirSync, readFileSync, writeFileSync } = require('node:fs')
const names = Object.keys(process.env).filter((name) => /^azure/i.test(name)).sort()
appendFileSync(process.env.RECORD_TO, JSON.stringify({ names, marker: process.env.RECORD_MARKER }) + '\\n')
const option = (name) => process.argv[process.argv.indexOf(name) + 1]
if (process.argv.includes('--outDir')) mkdirSync(option('--outDir'), { recursive: true })
else if (option('--config').endsWith('.json')) {
  const { directories } = JSON.parse(readFileSync(option('--config'), 'utf8'))
  mkdirSync(directories.output, { recursive: true })
  for (const name of ['hml-1.2.3-setup.exe', 'hml-1.2.3-setup.exe.blockmap', 'latest.yml']) writeFileSync(directories.output + '/' + name, '')
}
`

let record
beforeEach(() => {
  record = join(tempDir('record'), 'names')
  vi.stubEnv('RECORD_TO', record)
  vi.stubEnv('RECORD_MARKER', 'kept')
  vi.stubEnv('WIN_PUBLISHER_NAME', 'Some Person')
  // GitHub's Windows runners have some of their own, such as AZURE_CONFIG_DIR.
  for (const name of secretNames(process.env)) vi.stubEnv(name, undefined)
  for (const name of SECRETS) vi.stubEnv(name, 'dummy')
  onTestFinished(() => vi.unstubAllEnvs())
})
const recorded = () => (existsSync(record) ? readFileSync(record, 'utf8').trim().split('\n').map((line) => JSON.parse(line)) : [])

/** A checkout whose build tool and electron-builder write down what they were given. */
function recordingApp() {
  const app = fixtureApp()
  write(join(app, 'node_modules/.bin/electron-vite'), RECORD, 0o755)
  write(join(app, 'node_modules/.bin/electron-vite.cmd'), '@node "%~dp0electron-vite" %*\r\n')
  write(join(app, 'node_modules/electron-builder/cli.js'), RECORD)
  expect(spawnSync('git', ['init', '-q', app]).status).toBe(0)
  return app
}

describe('the signing secrets', () => {
  it('are not given to the app\'s build, and are to the electron-builder that signs', () => {
    const { source } = buildApp({ app: recordingApp(), out: tempDir('built'), engines: ['electron'], forPackaging: true })
    expect(recorded()).toEqual([{ names: [], marker: 'kept' }])

    const appConfig = readAppConfig(source)
    appConfig.builder.win.azureSignOptions = { endpoint: 'https://example.net/' }
    const options = { appConfig, platform: 'win', channel: 'latest', engine: 'electron' }
    wrap({ ...options, out: tempDir('signed'), sign: true })
    wrap({ ...options, out: tempDir('unsigned') })
    expect(recorded().slice(1).map(({ names }) => names)).toEqual([SECRETS, []])
  })

  it('are not given to KarUI\'s own Vite build', () => {
    const hook = join(tempDir('hook'), 'record.cjs')
    // Vite can't build the fixture, which has no renderer: it only has to be started.
    write(hook, `if (/vite\\.js$/.test(process.argv[1])) { ${RECORD.replace(/^#!.*\n/, '')}; process.exit(3) }`)
    vi.stubEnv('NODE_OPTIONS', `--require ${JSON.stringify(hook)}`)
    const build = () => buildApp({ app: recordingApp(), out: tempDir('built'), engines: ['karui'], forPackaging: true })
    expect(build).toThrow(/vite\.js build .* failed \(3\)/)
    // electron-vite, then Vite.
    expect(recorded()).toEqual([{ names: [], marker: 'kept' }, { names: [], marker: 'kept' }])
  })

  // Windows takes any case for the names of variables.
  it('are kept from the build whatever the case of their names', () => {
    vi.stubEnv('Azure_Other', 'dummy')
    vi.stubEnv('azure_client_certificate_path', 'dummy')
    buildApp({ app: recordingApp(), out: tempDir('built'), engines: ['electron'], forPackaging: true })
    expect(recorded()).toEqual([{ names: [], marker: 'kept' }])
  })

  it('are given to the script that signs, and not to the one that looks at the signatures', () => {
    const given = []
    signFiles(['a.exe'], { endpoint: 'https://example.net/' }, (script, job, env) => {
      given.push(secretNames(env ?? process.env))
      return { status: 0, output: 'Valid\r\n' }
    })
    expect(given).toEqual([SECRETS, []])
  })
})
