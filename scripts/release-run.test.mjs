// node --test scripts/release-run.test.mjs
import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { basename, join } from 'node:path'
import { after, describe, test } from 'node:test'
import { checkRun, notes, release } from './release-run.mjs'

const repo = 'darkharasho/karui'
const commit = '0123456789abcdef0123456789abcdef01234567'
const root = mkdtempSync(join(tmpdir(), 'release-run-'))
after(() => rmSync(root, { recursive: true, force: true }))

const ciRun = (more = {}) => ({
  id: 52463589456,
  path: '.github/workflows/ci.yml',
  status: 'completed',
  conclusion: 'success',
  event: 'push',
  head_sha: commit,
  repository: { full_name: repo },
  head_repository: { full_name: repo },
  ...more
})
const artifact = (platform, more = {}) => ({
  name: `karui-archive-${platform}`,
  expired: false,
  files: [`karui-0.4.0-${platform}.tar.gz`],
  ...more
})
const green = (more = {}) => ({
  run: ciRun(),
  version: '0.4.0',
  artifacts: [artifact('linux'), artifact('win')],
  isOnMain: true,
  tags: ['v0.3.0'],
  releases: [{ tag_name: 'v0.3.0', draft: false }],
  ...more
})

describe('checkRun', () => {
  test('a green push run of ci.yml on main with both archives is accepted', () => {
    assert.deepEqual(checkRun(green()), [])
  })

  const refused = {
    'another workflow': [{ run: ciRun({ path: '.github/workflows/release.yml' }) }, /not one of \.github\/workflows\/ci\.yml/],
    'a run that has not finished': [{ run: ciRun({ status: 'in_progress', conclusion: null }) }, /not finished/],
    'a failed run': [{ run: ciRun({ conclusion: 'failure' }) }, /ended in failure/],
    'a cancelled run': [{ run: ciRun({ conclusion: 'cancelled' }) }, /ended in cancelled/],
    "a pull request's run": [{ run: ciRun({ event: 'pull_request' }) }, /pull_request/],
    'a run started by hand, which makes no archives': [{ run: ciRun({ event: 'workflow_dispatch' }) }, /workflow_dispatch/],
    "a fork's run": [{ run: ciRun({ head_repository: { full_name: 'someone/karui' } }) }, /another repository/],
    'a run whose repository is gone': [{ run: ciRun({ head_repository: null }) }, /another repository/],
    'a commit not on main': [{ isOnMain: false }, /not on main/],
    'a missing artifact': [{ artifacts: [artifact('linux')] }, /karui-archive-win does not exist/],
    'an expired artifact': [{ artifacts: [artifact('linux', { expired: true, files: undefined }), artifact('win')] }, /karui-archive-linux has expired/],
    'an archive of another version': [{ artifacts: [artifact('linux'), artifact('win', { files: ['karui-0.3.9-win.tar.gz'] })] }, /karui-archive-win holds karui-0\.3\.9-win\.tar\.gz, not only karui-0\.4\.0-win\.tar\.gz/],
    'a second file beside the archive': [{ artifacts: [artifact('linux', { files: ['karui-0.4.0-linux.tar.gz', 'x'] }), artifact('win')] }, /karui-archive-linux holds/],
    'an existing tag': [{ tags: ['v0.4.0'] }, /tag v0\.4\.0 exists/],
    'an existing release': [{ releases: [{ tag_name: 'v0.4.0', draft: false }] }, /release v0\.4\.0 exists/],
    'an existing draft': [{ releases: [{ tag_name: 'v0.4.0', draft: true }] }, /draft of v0\.4\.0 exists.*delete it/],
  }
  for (const [name, [change, reason]] of Object.entries(refused)) {
    test(name, () => {
      const reasons = checkRun(green(change))
      assert.equal(reasons.length, 1, reasons.join('\n'))
      assert.match(reasons[0], reason)
    })
  }

  for (const version of ['v0.4.0', '0.4', '0.4.0-beta.1', '0.4.0\n', ' 0.4.0', '', undefined]) {
    test(`the version ${JSON.stringify(version)}`, () => {
      const reasons = checkRun(green({ version }))
      assert.equal(reasons.length, 1, reasons.join('\n'))
      assert.match(reasons[0], /not x\.y\.z/)
    })
  }
})

test("the notes have both sha256s, the run's number and the commit, and nothing else", () => {
  const sums = { linux: 'a'.repeat(64), win: 'b'.repeat(64) }
  const run = ciRun({ head_commit: { author: { name: 'Somebody' }, message: 'a message' } })
  assert.equal(
    notes({ version: '0.4.0', run, sums }),
    [
      '| File | sha256 |',
      '| --- | --- |',
      `| karui-0.4.0-linux.tar.gz | \`${'a'.repeat(64)}\` |`,
      `| karui-0.4.0-win.tar.gz | \`${'b'.repeat(64)}\` |`,
      '',
      `CI run 52463589456, commit ${commit}`,
      ''
    ].join('\n')
  )
})

/**
 * A stand-in for `gh` and `unzip`: a repository with one run. An artifact's "zip" is the JSON of its
 * files. `calls` has every gh command.
 */
function github({ run = ciRun(), artifacts, tags = [], releases = [], compare = 'behind', damage, fail } = {}) {
  const content = (platform, id) => ({ [`karui-0.4.0-${platform}.tar.gz`]: `${platform} of ${id}` })
  artifacts ??= [
    { id: 1, name: 'karui-archive-linux', expired: false, content: content('linux', 1) },
    { id: 2, name: 'karui-archive-win', expired: false, content: content('win', 2) }
  ]
  const lines = (list) => list.map((x) => JSON.stringify(x) + '\n').join('')
  const world = { calls: [], uploaded: {}, published: false, notes: null }
  world.gh = (args, { out } = {}) => {
    world.calls.push(args)
    const line = args.join(' ')
    if (fail && line.startsWith(fail)) throw new Error('gh failed')
    if (args[0] === 'api') {
      const path = args.find((a) => a.startsWith('repos/')).slice(`repos/${repo}/`.length)
      const zip = path.match(/^actions\/artifacts\/(\d+)\/zip$/)
      if (zip) return writeFileSync(out, JSON.stringify(artifacts.find((a) => a.id === Number(zip[1])).content))
      if (path === `actions/runs/${run.id}`) return JSON.stringify(run)
      if (path.startsWith(`actions/runs/${run.id}/artifacts`)) return lines(artifacts.map(({ content, ...a }) => a))
      if (path.startsWith('tags?')) return tags.map((t) => t + '\n').join('')
      if (path.startsWith('releases?')) return lines(releases)
      if (path === `compare/main...${run.head_sha}`) return compare + '\n'
    }
    if (line.startsWith('release create ')) {
      world.notes = readFileSync(args[args.indexOf('--notes-file') + 1], 'utf8')
      for (const file of args.filter((a) => a.endsWith('.tar.gz'))) world.uploaded[basename(file)] = readFileSync(file, 'utf8')
      return ''
    }
    if (line.startsWith('release download ')) {
      const dir = args[args.indexOf('--dir') + 1]
      mkdirSync(dir, { recursive: true })
      for (const [name, text] of Object.entries(world.uploaded)) writeFileSync(join(dir, name), damage === name ? 'other' : text)
      return ''
    }
    if (line.startsWith('release edit ')) {
      world.published = true
      return ''
    }
    throw new Error(`the stand-in does not know: gh ${line}`)
  }
  world.unzip = (zip, dir) => {
    mkdirSync(dir)
    for (const [name, text] of Object.entries(JSON.parse(readFileSync(zip, 'utf8')))) writeFileSync(join(dir, name), text)
  }
  world.start = (more = {}) =>
    release({ run: String(run.id), version: '0.4.0', repo, gh: world.gh, unzip: world.unzip, tmp: root, ...more })
  world.made = () => world.calls.filter((c) => c[0] === 'release').map((c) => c[1])
  return world
}
const sha = (text) => createHash('sha256').update(text).digest('hex')

describe('release', () => {
  test("publishes the run's two files on its commit, after reading the draft back", async () => {
    const world = github()
    await world.start()
    assert.deepEqual(world.made(), ['create', 'download', 'edit'])
    assert.deepEqual(world.uploaded, { 'karui-0.4.0-linux.tar.gz': 'linux of 1', 'karui-0.4.0-win.tar.gz': 'win of 2' })
    const create = world.calls.find((c) => c[1] === 'create')
    assert.equal(create[2], 'v0.4.0')
    assert.equal(create[create.indexOf('--target') + 1], commit)
    assert.ok(create.includes('--draft'))
    assert.equal(create[create.indexOf('--title') + 1], 'KarUI 0.4.0')
    assert.equal(world.notes, notes({ version: '0.4.0', run: ciRun(), sums: { linux: sha('linux of 1'), win: sha('win of 2') } }))
    assert.ok(world.calls.at(-1).includes('--draft=false'))
    assert.equal(world.published, true)
  })

  test('of two artifacts with one name, a later attempt\'s is published', async () => {
    const files = (platform, text) => ({ [`karui-0.4.0-${platform}.tar.gz`]: text })
    const world = github({
      artifacts: [
        { id: 7, name: 'karui-archive-linux', expired: false, content: files('linux', 'new') },
        { id: 3, name: 'karui-archive-linux', expired: false, content: files('linux', 'old') },
        { id: 4, name: 'karui-archive-win', expired: false, content: files('win', 'win') }
      ]
    })
    await world.start()
    assert.equal(world.uploaded['karui-0.4.0-linux.tar.gz'], 'new')
  })

  for (const [name, options, reason] of [
    ['a commit ahead of main', { compare: 'ahead' }, /not on main/],
    ['a commit beside main', { compare: 'diverged' }, /not on main/],
    ['an existing draft', { releases: [{ tag_name: 'v0.4.0', draft: true }] }, /draft of v0\.4\.0 exists/],
    ['an existing tag', { tags: ['v0.4.0'] }, /tag v0\.4\.0 exists/],
    ['an expired artifact', { artifacts: [{ id: 1, name: 'karui-archive-linux', expired: true }] }, /has expired[\s\S]*karui-archive-win does not exist/]
  ]) {
    test(`makes nothing for ${name}`, async () => {
      const world = github(options)
      await assert.rejects(world.start(), reason)
      assert.deepEqual(world.made(), [])
    })
  }

  test('a commit that is main\'s head is on main', async () => {
    const world = github({ compare: 'identical' })
    await world.start()
    assert.equal(world.published, true)
  })

  for (const [name, input] of [
    ['a run that is not a number', { run: '1; id' }],
    ['a run that is a path', { run: '1/../2' }],
    ['no run', { run: undefined }],
    ['a version that is a path', { version: '../0.4.0' }]
  ]) {
    test(`asks GitHub nothing for ${name}`, async () => {
      const world = github()
      await assert.rejects(world.start(input), /not x\.y\.z|not the number of a run/)
      assert.deepEqual(world.calls, [])
    })
  }

  for (const [name, options] of [
    ['a file comes back different', { damage: 'karui-0.4.0-win.tar.gz' }],
    ['the draft cannot be made', { fail: 'release create' }],
    ['the draft cannot be read back', { fail: 'release download' }],
    ['publishing fails', { fail: 'release edit' }]
  ]) {
    test(`when ${name}, nothing is published and the message says to delete the draft`, async () => {
      const world = github(options)
      await assert.rejects(world.start(), /draft of v0\.4\.0.*delete it/s)
      assert.equal(world.published, false)
    })
  }

  test('leaves no folder behind', async () => {
    const tmp = mkdtempSync(join(root, 'tmp-'))
    await github().start({ tmp })
    await assert.rejects(github({ fail: 'release create' }).start({ tmp }))
    assert.deepEqual((await import('node:fs')).readdirSync(tmp), [])
    assert.ok(existsSync(tmp))
  })
})
