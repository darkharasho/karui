// node --test scripts/licences.test.mjs
// The last tests are about the real tree: they need cargo and node_modules (npm ci).
import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { homedir, tmpdir } from 'node:os'
import { dirname, join, resolve } from 'node:path'
import { after, describe, test } from 'node:test'
import { fileURLToPath } from 'node:url'
import { collect, combine, comments, licenceFiles, partsOf, standardText } from './licences.mjs'

const repo = resolve(dirname(fileURLToPath(import.meta.url)), '..')
const root = mkdtempSync(join(tmpdir(), 'licences-'))
after(() => rmSync(root, { recursive: true, force: true }))

const accepted = JSON.parse(readFileSync(join(repo, 'scripts/licences/accepted.json'), 'utf8'))
const mit = (holder) => standardText('MIT').replace(/^Copyright.*$/m, `Copyright (c) ${holder}`)

/** A package called `name`, with `files` as its licence files. */
function pkg(name, licence, files = {}, more = {}) {
  const dir = mkdtempSync(join(root, 'pkg-'))
  for (const [file, text] of Object.entries(files)) {
    mkdirSync(dirname(join(dir, file)), { recursive: true })
    writeFileSync(join(dir, file), text)
  }
  const address = `https://example.com/${name}`
  return { name, version: '1.0.0', licence, address, source: `${address}-1.0.0.crate`, authors: ['A. Uthor'], texts: licenceFiles(dir), ...more }
}
const problemsOf = (...args) => combine([pkg(...args)]).problems
/** The lines about `name` in the list of components. */
const entry = (text, name) => text.split('\n\n').find((part) => part.startsWith(`${name}\n`))
const count = (text, part) => text.split(part).length - 1

describe('which licences are accepted', () => {
  for (const licence of [
    ...Object.keys(accepted), 'MIT/Apache-2.0', 'Apache-2.0 / MIT', '(MIT OR Apache-2.0) AND Unicode-3.0',
    'Apache-2.0 OR GPL-2.0-only', 'GPL-2.0-only OR Apache-2.0'
  ]) {
    test(licence, () => assert.deepEqual(problemsOf('fine', licence), []))
  }

  for (const licence of [
    'GPL-3.0', 'MIT AND GPL-3.0', '(MIT OR Apache-2.0) AND GPL-3.0', 'Apache-2.0 WITH Something', 'Beerware', '', undefined,
    'MIT Apache-2.0', 'MIT OR', '(MIT'
  ]) {
    test(`not ${JSON.stringify(licence)}`, () => {
      const problems = problemsOf('culprit', licence, { LICENSE: mit('B') })
      assert.equal(problems.length, 1)
      assert.match(problems[0], /culprit 1\.0\.0/)
    })
  }

  test("a GPL text that the package doesn't speak of", () => {
    const gpl = '   GNU LESSER GENERAL PUBLIC LICENSE\n   Version 2.1'
    for (const file of ['COPYING.LIB', 'src/COPYING.LIB']) {
      assert.match(problemsOf('culprit', 'MIT', { LICENSE: mit('B'), [file]: gpl })[0], new RegExp(`culprit 1\\.0\\.0.*${file}`))
    }
  })

  test('a GPL text below other lines', () => {
    for (const start of ['Copyright 2020 Somebody\n\nThis library is under the\n', '// Of this folder:\n// ']) {
      assert.match(problemsOf('culprit', 'MIT', { LICENSE: mit('B'), 'src/COPYING': `${start}GNU General Public License, version 2` })[0], /src\/COPYING/)
    }
  })

  test('a GPL text of something bundled, when the package has a choice', () => {
    const files = { LICENSE: mit('B'), 'src/inner/COPYING': 'GNU GENERAL PUBLIC LICENSE\nVersion 2' }
    assert.match(problemsOf('culprit', 'MIT OR GPL-2.0', files)[0], /culprit 1\.0\.0.*src\/inner\/COPYING/)
  })

  test('a text of something bundled that is of no accepted licence, unless it was looked at', () => {
    const files = { LICENSE: mit('B'), 'src/inner/LICENSE': 'Ask me first' }
    assert.match(problemsOf('culprit', 'MIT', files)[0], /culprit 1\.0\.0.*src\/inner\/LICENSE/)
    assert.match(problemsOf('culprit', 'MIT', files, { seen: { 'src/other/LICENSE': 'fine' } })[0], /src\/inner\/LICENSE/)
    const { text, problems } = combine([pkg('seen', 'MIT', files, { seen: { 'src/inner/LICENSE': 'They said yes.' } })])
    assert.deepEqual(problems, [])
    assert.match(text, /Ask me first/)
  })

  test('another licence with a reason, but not without one', () => {
    const files = { LICENSE: 'Keep this notice' }
    assert.deepEqual(problemsOf('odd', 'Odd', files, { accepted: 'It asks for its notice only.' }), [])
    for (const accepted of ['', ' ', null, true]) {
      // MIT: it must not count as a package without the key either.
      assert.match(problemsOf('odd', 'MIT', files, { accepted })[0], /odd 1\.0\.0.*reason/, JSON.stringify(accepted))
    }
  })
})

test("parts.json's entries are for one version", () => {
  assert.throws(() => partsOf('freetype-sys', '0.20.2', 'linux'), /freetype-sys 0\.20\.1, and this is 0\.20\.2/)
  assert.throws(() => partsOf('skrifa', '0.99.0', 'linux'), /skrifa.*0\.99\.0/)
  assert.deepEqual(partsOf('freetype-sys', '0.20.1', 'linux').parts, [])
  assert.equal(partsOf('not-in-it', '1.0.0', 'linux'), undefined)
})

describe('which texts a package gets', () => {
  test('its own', () => {
    const { text } = combine([pkg('own', 'MIT', { 'LICENSE-MIT': mit('Somebody'), 'README.md': 'read me' })])
    assert.equal(count(text, 'Copyright (c) Somebody'), 1)
    assert.doesNotMatch(text, /read me|A\. Uthor/)
  })

  test('the standard one if it has none, with its authors and address', () => {
    const { text } = combine([pkg('bare', 'MIT'), pkg('nobody', 'MIT', {}, { authors: [] })])
    assert.match(entry(text, 'bare 1.0.0'), /A\. Uthor[^]*https:\/\/example\.com\/bare/)
    assert.match(entry(text, 'nobody 1.0.0'), /the authors of nobody/)
    assert.equal(count(text, 'Permission is hereby granted'), 1)
    assert.doesNotMatch(text, /<year>|<copyright holders>/)
  })

  test('those in a folder for them', () => {
    const { text } = combine([pkg('folder', 'MIT', { 'license/mit': mit('Folder') })])
    assert.match(text, /\(c\) Folder/)
    assert.equal(count(text, 'Permission is hereby granted'), 1)
  })

  test('its own if that is written as a comment', () => {
    const { text } = combine([pkg('commented', 'MIT', { LICENSE: mit('Somebody').replace(/^/gm, '// ') })])
    assert.doesNotMatch(text, /authors named in the list/)
  })

  test('of the licence it is used under only', () => {
    const files = { 'LICENSE-MIT': mit('Somebody'), 'LICENSE-APACHE': standardText('Apache-2.0'), 'LICENSE-GPLv2': 'GNU GENERAL PUBLIC LICENSE' }
    const { text, problems } = combine([pkg('choice', 'GPL-2.0-only OR MIT OR Apache-2.0', files)])
    assert.deepEqual(problems, [])
    assert.match(text, /Copyright \(c\) Somebody/)
    assert.doesNotMatch(text, /TERMS AND CONDITIONS|GENERAL PUBLIC/)
  })

  test('of the licence whose text it has', () => {
    const { text } = combine([pkg('second', 'MIT OR Apache-2.0', { LICENSE: standardText('Apache-2.0') })])
    assert.match(text, /TERMS AND CONDITIONS/)
    assert.doesNotMatch(text, /Permission is hereby granted/)
  })

  test('all of an AND, and the notices beside them', () => {
    const { text } = combine([pkg('both', 'MIT AND BSD-3-Clause', { 'LICENSE.MIT': mit('Somebody'), NOTICE: 'Made with care' })])
    for (const part of ['Copyright (c) Somebody', 'Neither the name', 'Made with care']) assert.ok(text.includes(part), part)
  })

  test("every notice, of a licence the package isn't used under too: it credits somebody else", () => {
    const notices = [{ name: 'comment', text: `Parts by Somebody Else\n\n${standardText('Apache-2.0')}` }]
    const { text, problems } = combine([pkg('credits', 'MIT OR Apache-2.0', { LICENSE: mit('Somebody') }, { notices })])
    assert.deepEqual(problems, [])
    assert.match(text, /Parts by Somebody Else/)
    // A GPL one can't be left out either.
    const gpl = [{ name: 'comment', text: 'GNU General Public License, version 2' }]
    assert.match(problemsOf('culprit', 'MIT OR GPL-2.0', { LICENSE: mit('B') }, { notices: gpl })[0], /culprit 1\.0\.0.*GPL text/)
  })

  test("those of what it bundles, but not of its tests'", () => {
    const { text } = combine([pkg('deep', 'MIT', {
      LICENSE: mit('Outer'), 'src/inner/LICENSE': mit('Inner'), 'tests/fonts/LICENSE': mit('Font'), 'examples/LICENSE': mit('Example')
    })])
    assert.match(text, /\(c\) Outer[^]*\(c\) Inner/)
    assert.doesNotMatch(text, /Font|Example/)
  })

  test('all of what it bundles, whatever the package itself is used under', () => {
    const { text, problems } = combine([pkg('deep', 'MIT OR Apache-2.0', {
      'LICENSE-MIT': mit('Outer'), 'LICENSE-APACHE': `Outer's\n${standardText('Apache-2.0')}`, 'src/inner/LICENSE': `Inner's\n${standardText('Apache-2.0')}`
    })])
    assert.deepEqual(problems, [])
    assert.match(text, /\(c\) Outer[^]*Inner's/)
    assert.doesNotMatch(text, /Outer's/)
  })

  test('the standard one if only something it bundles has it', () => {
    const { text } = combine([pkg('bare', 'MIT', { 'src/inner/LICENSE': mit('Inner') })])
    assert.match(entry(text, 'bare 1.0.0'), /A\. Uthor/)
    assert.match(text, /\(c\) Inner/)
    assert.match(text, /authors named in the list/)
  })

  test('the address of the exact source, for the LGPL', () => {
    const reason = { accepted: 'Because.' }
    const { text } = combine([pkg('lgpl', 'LGPL-2.1-or-later', { COPYING: 'GNU LESSER' }, reason)])
    assert.match(entry(text, 'lgpl 1.0.0'), /Source: https:\/\/example\.com\/lgpl-1\.0\.0\.crate/)
    assert.match(problemsOf('lgpl', 'LGPL-2.1-or-later', {}, { ...reason, source: undefined })[0], /lgpl 1\.0\.0.*source/)
  })

  test('the address of the exact source, for MPL-2.0', () => {
    const { text } = combine([pkg('mpl', 'MPL-2.0')])
    assert.match(entry(text, 'mpl 1.0.0'), /Source: https:\/\/example\.com\/mpl-1\.0\.0\.crate/)
    assert.match(problemsOf('mpl', 'MPL-2.0', {}, { source: undefined })[0], /mpl 1\.0\.0.*source/)
  })
})

describe('the file', () => {
  const same = mit('Somebody')
  const packages = () => [
    pkg('zebra', 'MIT', { LICENSE: same }),
    pkg('Apple', 'MIT', { LICENSE: `\n${same.replaceAll('\n', '\r\n')}\n\n` }),
    pkg('mango', 'MIT', { LICENSE: mit('Else') })
  ]

  test('has equal texts once, with all their packages', () => {
    const { text } = combine(packages())
    assert.equal(count(text, 'Copyright (c) Somebody'), 1)
    assert.match(text, /Apple 1\.0\.0, zebra 1\.0\.0/)
    const number = (name) => entry(text, `${name} 1.0.0`).match(/text (\d+)/)[1]
    assert.equal(number('Apple'), number('zebra'))
    assert.notEqual(number('Apple'), number('mango'))
  })

  test('names a part once that two packages contain', () => {
    const part = { ...pkg('part', 'MIT', { LICENSE: same }), source: 'https://example.com/one' }
    const { text } = combine([part, { ...part, source: 'https://example.com/two' }])
    assert.equal(count(text, '\npart 1.0.0\n'), 1)
  })

  test('is in the order of the alphabet, whatever order the packages came in', () => {
    const { text } = combine(packages())
    assert.equal(combine(packages().reverse()).text, text)
    const at = ['Apple', 'mango', 'zebra'].map((name) => text.indexOf(`\n${name} 1.0.0\n`))
    assert.ok(at[0] > 0 && at[0] < at[1] && at[1] < at[2], at.join())
  })
})

test('comments', () => {
  const source = '/* One\n * two\n *   * three\n */\ncode() // no\n\n// Four\n//\n// five\ncode()\n'
  const found = comments(source)
  assert.equal(found[0].trim(), 'One\ntwo\n  * three')
  assert.ok(found.includes('Four\n\nfive'))
  const xml = '<protocol>\n  <copyright>\n    Copyright 2020 A &lt;a@b&gt;\n\n    Permission\n  </copyright>\n</protocol>'
  assert.deepEqual(comments(xml), ['Copyright 2020 A <a@b>\n\nPermission'])
})

test('every accepted licence has its text, and is known by it', () => {
  for (const [licence, phrase] of Object.entries(accepted)) {
    assert.ok(standardText(licence).toLowerCase().replace(/\s+/g, ' ').includes(phrase), licence)
  }
})

describe('the real tree', () => {
  for (const platform of ['linux', 'win']) {
    test(platform, () => {
      const { text, problems } = collect({ platform })
      assert.deepEqual(problems, [])
      for (const name of ['gpui', 'SpiderMonkey', 'ICU', 'double-conversion', 'Node.js', 'readable-stream', 'react-reconciler', 'ring']) {
        assert.match(text, new RegExp(`^${name}( \\d.*)?$`, 'm'))
      }
      // What crates have from others, whom their own licence files don't name.
      for (const holder of [
        'Copyright (c) Microsoft Corporation', 'Copyright (c) 2017 Eric Lengyel', 'The Chromium Authors', 'Stephen M. Coakley', 'Anthony Dekker',
        'Thomas G. Lane, Guido Vollbeding', 'work of the Independent JPEG Group', 'Contributors to the OpenEXR Project', 'Dmitry Vyukov', 'Thomas Pornin',
        'Juerg Lehni', 'Pascal Getreuer', 'The FreeType', 'Victor Zverovich', 'the Brotli Authors', 'Sun Microsystems', 'Alexei Sibidanov',
        'David Judd', 'Daniel McCarney', 'The Rust Project Developers'
      ]) assert.ok(text.includes(holder), holder)
      for (const holder of ["Go's math/big", 'Siyu Wang', 'Zeeshan Ali Khan', 'Michael Stapelberg', 'Bart Massey', 'Oracle and/or', 'Drew DeVault', 'Xaver Hugl', 'GNOME Foundation']) {
        assert.equal(text.includes(holder), platform === 'linux', holder)
      }
      if (platform === 'linux') {
        const blur = entry(text, "KDE's blur protocol")
        assert.match(blur, /Source: https:\/\/static\.crates\.io\/crates\/wayland-protocols-plasma\/wayland-protocols-plasma-0\.3\.12\.crate/)
        assert.match(blur, /plasma-wayland-protocols\/-\/blob\/[0-9a-f]{40}\/src\/protocols\/blur\.xml/)
      }
      // Of the musl that karui-rescue has in it, a library for Linux and one for Windows.
      assert.equal(/^musl \d/m.test(text), platform === 'linux')
      assert.equal(/^gpui_platform_windows \d/m.test(text), platform === 'win')
      // What only tests and benches need, and KarUI itself.
      assert.doesNotMatch(text, /^(criterion|proptest|karui-host) \d/m)
      for (const path of [repo, homedir()]) assert.ok(!text.includes(path) && !text.includes(path.replaceAll('\\', '/')), 'has a path of this machine')
      assert.doesNotMatch(text, /\r|\uFFFD|registry\/src|<copyright holders>/)
      assert.equal(collect({ platform }).text, text)
    })
  }

  test('as a program', () => {
    const run = (...args) => spawnSync(process.execPath, [join(repo, 'scripts/licences.mjs'), ...args], { encoding: 'utf8' })
    const file = join(root, 'new/THIRD-PARTY-LICENSES.txt')
    assert.equal(run('--platform', 'win', '--out', file).status, 0)
    assert.equal(readFileSync(file, 'utf8'), collect({ platform: 'win' }).text)
    const wrong = run('--platform', 'mac', '--out', file)
    assert.equal(wrong.status, 1)
    assert.match(wrong.stderr, /usage/)
  })
})
