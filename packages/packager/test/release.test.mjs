import { mkdirSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { describe, expect, it } from 'vitest'
import { packRelease, planRelease } from '../src/release.mjs'
import { tempDir } from './fixture-app.mjs'

const BETA = { defaultEngine: 'electron', karuiChannelEngine: 'karui' }

describe.each(['linux', 'win'])('planRelease on %s', (platform) => {
  it.each([
    ['the beta', 'electron', 'karui'],
    ['after the switch', 'karui', 'karui'],
    ['moving everybody back', 'electron', 'electron']
  ])('%s', (_stage, defaultEngine, karuiChannelEngine) => {
    expect(planRelease({ defaultEngine, karuiChannelEngine, platform })).toEqual([
      { channel: 'latest', engine: defaultEngine },
      { channel: 'karui', engine: karuiChannelEngine },
      { channel: 'electron', engine: 'electron' }
    ])
  })
})

describe('planRelease', () => {
  it.each([
    [{ defaultEngine: 'chromium' }, /defaultEngine.*"chromium"/],
    [{ defaultEngine: undefined }, /defaultEngine/],
    [{ karuiChannelEngine: 'Karui' }, /karuiChannelEngine.*"Karui"/],
    [{ platform: 'mac' }, /platform.*"mac"/]
  ])('refuses %j', (wrong, message) => {
    expect(() => planRelease({ ...BETA, platform: 'linux', ...wrong })).toThrow(message)
  })
})

describe('packRelease', () => {
  const valueOf = (args, name) => args[args.indexOf(name) + 1]

  /** Runs packRelease with a karui-pack that writes `files(channel)`, and returns what it was given. */
  function release({ files = (channel) => [`hml-${channel}.AppImage`], ...options } = {}) {
    const calls = []
    const pack = (args) => {
      calls.push(args)
      const out = valueOf(args, '--out')
      mkdirSync(out, { recursive: true })
      for (const name of files(valueOf(args, '--channel'))) writeFileSync(join(out, name), name)
    }
    const out = join(tempDir('release'), 'out')
    const artifacts = packRelease({ app: '/app', config: BETA, host: '/host', out, platform: 'linux', pack, ...options })
    return { calls, artifacts, out }
  }

  it('runs karui-pack once per channel, each into a folder of its own', () => {
    const { calls, artifacts, out } = release()
    const common = (channel, engine) => [
      '--app', '/app', '--platform', 'linux', '--channel', channel, '--engine', engine, '--out', join(out, channel)
    ]
    expect(calls).toEqual([
      common('latest', 'electron'),
      [...common('karui', 'karui'), '--host', '/host'],
      common('electron', 'electron')
    ])
    expect(artifacts).toEqual(['latest', 'karui', 'electron'].map((c) => join(out, c, `hml-${c}.AppImage`)))
  })

  // THIRD-PARTY-LICENSES.txt comes from the host dir: Electron's builds have Electron's own files.
  it('gives no Electron build a host, or the licences in it', () => {
    const { calls } = release({ config: { defaultEngine: 'karui', karuiChannelEngine: 'electron' } })
    expect(calls.map((args) => [valueOf(args, '--engine'), args.includes('--host')])).toEqual([
      ['karui', true], ['electron', false], ['electron', false]
    ])
  })

  it('signs every build when asked', () => {
    const { calls } = release({ platform: 'win', sign: true })
    expect(calls.map((args) => args.includes('--sign'))).toEqual([true, true, true])
  })

  it('refuses two builds with a file of the same name', () => {
    expect(() => release({ files: () => ['hml.blockmap'] })).toThrow(/hml\.blockmap.*latest.*karui/)
  })

  it('refuses an out folder with files in it, which would be uploaded too', () => {
    const out = tempDir('old')
    writeFileSync(join(out, 'old.yml'), 'old')
    expect(() => release({ out })).toThrow(/is not empty/)
  })

  it('stops at the first build that fails', () => {
    let runs = 0
    const pack = () => {
      runs++
      throw new Error('karui-pack failed')
    }
    expect(() => release({ pack })).toThrow('karui-pack failed')
    expect(runs).toBe(1)
  })
})
