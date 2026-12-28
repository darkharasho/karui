import { spawnSync } from 'node:child_process'
import { rmSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { describe, expect, it } from 'vitest'
import { fixtureApp, fixtureHost, tempDir } from './fixture-app.mjs'

const cli = resolve(fileURLToPath(import.meta.url), '../../src/cli.mjs')

function run(options) {
  const args = Object.entries({
    app: fixtureApp(),
    host: fixtureHost(),
    out: tempDir('out'),
    platform: 'linux',
    channel: 'karui',
    engine: 'karui',
    ...options
  }).flatMap(([name, value]) => (value === undefined ? [] : value === true ? [`--${name}`] : [`--${name}`, value]))
  const { status, stderr } = spawnSync(process.execPath, [cli, ...args], { encoding: 'utf8' })
  return { status, stderr }
}

describe('karui-pack', () => {
  it('says that Windows and signing are not built yet', () => {
    expect(run({ platform: 'win' })).toEqual({ status: 1, stderr: 'karui-pack: --platform win is not built yet\n' })
    expect(run({ sign: true })).toEqual({ status: 1, stderr: 'karui-pack: --sign is not built yet\n' })
  })

  it.each([
    [{ channel: 'beta' }, /--channel must be latest or karui or electron/],
    [{ engine: undefined }, /--engine must be karui or electron/],
    [{ host: undefined }, /--host is missing/],
    [{ host: '/nonexistent' }, /\/nonexistent has no karui/],
    [{ app: '/nonexistent' }, /\/nonexistent is not an app checkout/],
    [{ version: 'v1' }, /--version v1 is not x\.y\.z/],
    [{ nonsense: true }, /usage: karui-pack/]
  ])('refuses %j', (options, message) => {
    const { status, stderr } = run(options)
    expect(stderr).toMatch(message)
    expect(status).toBe(2)
  })

  it('refuses a host dir without the rescue program', () => {
    const host = fixtureHost()
    rmSync(join(host, 'karui-rescue'))
    expect(run({ host })).toEqual({ status: 2, stderr: `karui-pack: ${host} has no karui-rescue\n` })
  })

  it('refuses to write into the checkout', () => {
    const app = fixtureApp()
    expect(run({ app, out: join(app, 'dist') })).toMatchObject({ status: 2, stderr: expect.stringContaining('read-only') })
  })
})
