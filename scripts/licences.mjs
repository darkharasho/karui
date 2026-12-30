#!/usr/bin/env node
// Writes the licences of other people's work in KarUI's programs into one file, which a host build,
// the release archive and every packed app have:
//
//   node scripts/licences.mjs --platform linux|win --out <file>
//
// It needs cargo and node_modules (npm ci), and fails if something has no licence that
// licences/accepted.json lists. In the file are
//   - the crates that karui and karui-rescue are linked from: cargo tree's normal dependencies, without
//     build scripts, macros and what only tests need;
//   - what those crates and Rust's library bring from elsewhere, such as SpiderMonkey and ICU in
//     mozjs_sys: licences/parts.json, whose entries are for one version (or a list) and have to be looked
//     at again for another. An entry has
//       parts: components of their own, with `texts` from licences/texts and `files` of the crate;
//       notices: comments in the crate's code, as file#words, that go with the crate's own texts;
//       seen: licence files in its folders that show no accepted licence, and what they are;
//       nested: false if its folders have licence files of what isn't in the programs;
//   - the JavaScript in the host (crates/karui-js/js) and React, which @karui/react-dom puts in a page.
//
// licences/texts has the standard texts, for packages without a file of their own (from SPDX's
// license-list-data 3.28.0), and the texts that a project has but its crate lacks: a crate's own as
// <name>-<version>.txt, a part's as parts.json says.
import { spawnSync } from 'node:child_process'
import { existsSync, mkdirSync, readFileSync, readdirSync, realpathSync, writeFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { parseArgs } from 'node:util'

const here = dirname(fileURLToPath(import.meta.url))
const repo = resolve(here, '..')
const json = (file) => JSON.parse(readFileSync(file, 'utf8'))
/** The accepted licences, each with words that only its text has. */
const ACCEPTED = json(join(here, 'licences/accepted.json'))
const PARTS = json(join(here, 'licences/parts.json'))
const TEXTS = join(here, 'licences/texts')

/** The programs, and the target each is built for. */
const PROGRAMS = {
  linux: { 'karui-host': 'x86_64-unknown-linux-gnu', 'karui-rescue': 'x86_64-unknown-linux-musl' },
  win: { 'karui-host': 'x86_64-pc-windows-msvc', 'karui-rescue': 'x86_64-pc-windows-msvc' }
}

const LICENCE_FILE = /^((mit|apache)-)?(licen[sc]es?|unlicense|copying|copyright|notice|patents)([-_.].*)?$/i
/** These ask that whoever has the program can get its source. */
const NEEDS_SOURCE = /\b(MPL|LGPL)-/
const NOT_IN_PROGRAMS = /^(tests?|examples?|benches|docs?|target|node_modules)$/
const isGpl = (text) => /^[\s/*#]*(the )?GNU (LESSER |LIBRARY |AFFERO )?GENERAL PUBLIC LICENSE/im.test(text.slice(0, 2000))

/** A text in one form, so that equal ones are found: some files have Windows' line ends or spaces at the end of lines. */
const tidy = (text) => text.replace(/^\uFEFF/, '').replace(/\r\n?/g, '\n').replace(/[ \t]+$/gm, '').replace(/^\n+|\n+$/g, '')

function readText(file) {
  const bytes = readFileSync(file)
  const text = bytes.toString('utf8')
  return tidy(text.includes('\uFFFD') ? bytes.toString('latin1') : text)
}

const ownText = (name) => ({ name, text: readText(join(TEXTS, name)) })

/** SPDX's text of a licence, for packages that have none: the list says who their authors are. */
export const standardText = (licence) =>
  ownText(`${licence.replaceAll(' ', '-')}.txt`).text
    .replace(/<year> <(copyright holders|owner)>|YEAR by AUTHOR EMAIL/, 'the authors named in the list above')

/**
 * The licence files in `dir`, all files of a folder for them, and unless `deep` is false those of what it
 * has in folders of its own. Those are `nested`, unless the folder is one for licences.
 */
export function licenceFiles(dir, { deep = true, inside = '' } = {}) {
  const entries = readdirSync(join(dir, inside), { withFileTypes: true }).sort((a, b) => (a.name < b.name ? -1 : 1))
  const all = LICENCE_FILE.test(inside.split('/').at(-2) ?? '')
  const nested = inside !== '' && !LICENCE_FILE.test(inside.split('/')[0])
  return [
    ...entries.filter((e) => e.isFile() && (all || LICENCE_FILE.test(e.name))).map((e) => inside + e.name)
      .map((name) => ({ name, nested, text: readText(join(dir, name)) })),
    ...entries.filter((e) => deep && e.isDirectory() && !NOT_IN_PROGRAMS.test(e.name))
      .flatMap((e) => licenceFiles(dir, { inside: `${inside}${e.name}/` }))
  ]
}

/** The comments of a source file, or the <copyright> of a Wayland protocol, without what marks them. */
export function comments(source) {
  return [...source.matchAll(/\/\*[^]*?\*\/|(?:^[ \t]*\/\/.*\n?)+|<copyright>([^]*?)<\/copyright>/gm)].map(([comment, xml]) => {
    if (xml) return tidy(xml.replace(/^ {4}/gm, '').replaceAll('&lt;', '<').replaceAll('&gt;', '>').replaceAll('&amp;', '&'))
    return tidy(comment.startsWith('/*')
      ? comment.replace(/^\/\*+|\*+\/$/g, '').replace(/^[ \t]*\* ?/gm, '')
      : comment.replace(/^[ \t]*\/\/+ ?/gm, ''))
  })
}

const findComment = (file, words) => comments(readText(file)).find((comment) => comment.includes(words))

/** The comment with `words` in it, of a source file. */
function commentIn(file, words) {
  const text = findComment(file, words)
  if (!text) throw new Error(`${file} has no comment with "${words}"`)
  return { name: 'comment', text }
}

/** What an SPDX expression allows, as lists of licences that go together. `/` is crates' old way to write OR. */
function alternatives(expression) {
  const tokens = (expression ?? '').match(/[()/]|[^\s()/]+/g) ?? []
  const wrong = () => new Error(`"${expression ?? ''}" is not a licence expression`)
  const licence = () => {
    const token = tokens.shift()
    if (!token || /^(AND|OR|WITH|[)/])$/.test(token)) throw wrong()
    return token
  }
  const one = () => {
    if (tokens[0] === '(') {
      tokens.shift()
      const inner = either()
      if (tokens.shift() !== ')') throw wrong()
      return inner
    }
    const name = licence()
    if (tokens[0] !== 'WITH') return [[name]]
    tokens.shift()
    return [[`${name} WITH ${licence()}`]]
  }
  const all = () => {
    let found = one()
    while (tokens[0] === 'AND') {
      tokens.shift()
      const more = one()
      found = found.flatMap((left) => more.map((right) => [...left, ...right]))
    }
    return found
  }
  const either = () => {
    const found = all()
    while (tokens[0] === 'OR' || tokens[0] === '/') {
      tokens.shift()
      found.push(...all())
    }
    return found
  }
  const found = either()
  if (tokens.length) throw wrong()
  return found
}

/** The accepted licences whose text is in `text`. */
function licencesIn(text) {
  // Some are written as a comment.
  const words = text.replace(/^[ \t]*(\/\/+|\*+|#+)/gm, '').toLowerCase().replace(/\s+/g, ' ')
  return Object.keys(ACCEPTED).filter((licence) => words.includes(ACCEPTED[licence]))
}

/**
 * The licences a package is used under, and the texts that go with them: its own, and the standard one
 * of a licence it has no text of. Of several licences to choose from it is the first whose text it has.
 * `notices` credit somebody else's code, so they are all kept. `seen` has the names of nested files that
 * somebody looked at.
 */
function settle({ licence, texts, notices = [], source, seen = {}, ...pkg }) {
  const needSource = (chosen) => {
    if (NEEDS_SOURCE.test(chosen.join(' ')) && !source) throw new Error(`${chosen.join(' AND ')} needs the address of the source`)
  }
  if ('accepted' in pkg) {
    if (typeof pkg.accepted !== 'string' || !pkg.accepted.trim()) throw new Error('`accepted` has to give the reason')
    needSource([licence])
    return { chosen: [licence], texts: [...texts, ...notices].map(({ text }) => text) }
  }
  const options = alternatives(licence)
  const allowed = options.filter((all) => all.every((name) => name in ACCEPTED))
  if (!allowed.length) throw new Error(`"${licence}" is not accepted (scripts/licences/accepted.json)`)
  const present = new Set([...texts.filter(({ nested }) => !nested), ...notices].flatMap(({ text }) => licencesIn(text)))
  const chosen = allowed.find((all) => all.every((name) => present.has(name))) ?? allowed[0]
  needSource(chosen)

  const others = options.flat().filter((name) => !chosen.includes(name))
  const gpl = (name) => new Error(`${name} is a GPL text, and its licence is given as "${licence}"`)
  const used = texts.filter(({ name, text, nested }) => {
    const found = licencesIn(text)
    // The package's choice isn't one for what it bundles.
    if (isGpl(text)) {
      if (!nested && others.some((other) => other.includes('GPL'))) return false
      throw gpl(name)
    }
    if (nested) {
      if (!found.length && !(name in seen)) throw new Error(`${name} is of no accepted licence: see what it is (scripts/licences/parts.json, "seen")`)
      return true
    }
    return !found.length || /notice|copyright|third/i.test(name) || !found.every((name) => others.includes(name))
  })
  const bad = notices.find(({ text }) => isGpl(text))
  if (bad) throw gpl(bad.name)
  const missing = chosen.filter((name) => !present.has(name))
  return { chosen, missing, texts: [...[...used, ...notices].map(({ text }) => text), ...missing.map(standardText)] }
}

const title = ({ name, version }) => (version ? `${name} ${version}` : name)

function wrap(text, indent = '') {
  const lines = ['']
  for (const word of text.split(' ')) {
    if (lines.at(-1) && lines.at(-1).length + word.length > 95) lines.push('')
    lines.push(`${lines.pop()}${word} `)
  }
  return lines.map((line) => indent + line.trimEnd()).join('\n')
}

const INTRODUCTION = `Licences of what KarUI contains
===============================

KarUI's programs contain the work of other people, under the licences in this file. First comes a list
of what that is, in the order of the alphabet, then the texts. A component with a choice of licences
is used under the one that is named first. The libraries in lib/, on Linux, have theirs beside them.`

/**
 * The file for `packages`: each `{ name, version, licence, texts, notices, authors, address, source, note }`,
 * with its licence files' texts, and the comments that credit others, as `{ name, text }`. `problems` says
 * what keeps it from being complete.
 */
export function combine(packages) {
  const problems = []
  const key = (pkg) => `${title(pkg).toLowerCase()} ${title(pkg)} ${pkg.address}`
  const sorted = packages.map((pkg) => [key(pkg), pkg]).sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0)).map(([, pkg]) => pkg)
  /** Text -> its number, and whose it is. */
  const texts = new Map()
  const list = sorted.flatMap((pkg) => {
    let settled
    try {
      settled = settle(pkg)
    } catch (e) {
      problems.push(`${title(pkg)}: ${e.message}`)
      return []
    }
    const { chosen, missing = [] } = settled
    const numbers = [...new Set(settled.texts)].map((text) => {
      if (!texts.has(text)) texts.set(text, { number: texts.size + 1, users: [] })
      texts.get(text).users.push(title(pkg))
      return texts.get(text).number
    })
    const used = chosen.join(' AND ')
    const by = pkg.authors?.length ? pkg.authors.join(', ') : `the authors of ${pkg.name}`
    return [[
      title(pkg),
      wrap(`${used}${used === pkg.licence ? '' : ` (from ${pkg.licence})`}: text ${numbers.join(', ')}`, '  '),
      // A text of its own says whose it is.
      ...(missing.length || (pkg.accepted && pkg.authors) ? [wrap(`By ${by}`, '  ')] : []),
      ...(pkg.note ? [wrap(pkg.note, '  ')] : []),
      ...(pkg.address ? [`  ${pkg.address}`] : []),
      ...(NEEDS_SOURCE.test(used) ? [`  Source: ${pkg.source}`] : [])
    ].join('\n')]
  })
  const line = '-'.repeat(80)
  const bodies = [...texts].map(([text, { number, users }]) =>
    `${line}\nText ${number}\n${wrap(`For ${[...new Set(users)].join(', ')}`)}\n${line}\n\n${text}`)
  // Two crates can contain the same part.
  return { text: `${[INTRODUCTION, ...new Set(list), ...bodies].join('\n\n')}\n`, problems }
}

function run(command, args) {
  const { status, stdout, stderr, error } = spawnSync(command, args, { cwd: repo, encoding: 'utf8', maxBuffer: 1 << 30 })
  if (status !== 0) throw new Error(`${command} ${args[0]} failed: ${error?.message ?? stderr}`)
  return stdout
}

/** What parts.json has for `name`, whose version is `version`, or nothing. */
export function partsOf(name, version, platform, { dir, source } = {}) {
  const entry = PARTS[name]
  if (!entry) return undefined
  const versions = [entry.version].flat()
  if (!versions.includes(version)) {
    throw new Error(`scripts/licences/parts.json is for ${name} ${versions.join(' and ')}, and this is ${version}: see what it contains now`)
  }
  const { parts = [], notices = [], seen, nested } = entry
  const fromCrate = (file) => {
    const [path, words] = file.split('#')
    return words ? commentIn(join(dir, path), words) : { name: path, text: readText(join(dir, path)) }
  }
  return {
    seen, nested,
    notices: notices.map(fromCrate),
    parts: parts.filter((part) => (part.platform ?? platform) === platform).map(({ files = [], texts = [], ...part }) => ({
      ...part, source, texts: [...files.map(fromCrate), ...texts.map(ownText)]
    }))
  }
}

/** The crates in one program, without KarUI's own, by name and version. */
function cratesOf(program, target) {
  const metadata = JSON.parse(run('cargo', ['metadata', '--locked', '--format-version', '1', '--filter-platform', target]))
  const known = new Map(metadata.packages.map((pkg) => [title(pkg), pkg]))
  // Metadata has the features that KarUI's tests and benches turn on too; tree has what is built.
  const tree = run('cargo', [
    'tree', '--color', 'never', '--locked', '--package', program, '--target', target,
    '--edges', 'normal,no-proc-macro', '--prefix', 'none', '--format', '{p}'
  ])
  const crates = new Map()
  for (const line of tree.split('\n').filter(Boolean)) {
    const [name, version] = line.split(' ')
    const pkg = known.get(`${name} ${version.slice(1)}`)
    if (!pkg) throw new Error(`cargo metadata has no ${name} ${version}`)
    if (!metadata.workspace_members.includes(pkg.id)) crates.set(title(pkg), pkg)
  }
  return crates
}

function crates(platform) {
  const found = new Map(Object.entries(PROGRAMS[platform]).flatMap(([program, target]) => [...cratesOf(program, target)]))
  return [...found.values()].flatMap(({ name, version, license, authors, manifest_path, source }) => {
    const dir = dirname(manifest_path)
    const address = `https://crates.io/crates/${name}/${version}`
    const download = `https://static.crates.io/crates/${name}/${name}-${version}.crate`
    const own = `${name}-${version}.txt`
    const { parts = [], notices = [], seen, nested } = partsOf(name, version, platform, { dir, source: download }) ?? {}
    return [{
      name, version, licence: license, authors, address, source: download, seen,
      // vendor/'s.
      note: source ? undefined : `Changed for KarUI: https://github.com/darkharasho/karui, vendor/${name}`,
      texts: existsSync(join(TEXTS, own)) ? [ownText(own)] : licenceFiles(dir, { deep: nested ?? true }),
      notices
    }, ...parts]
  })
}

function rustLibrary(platform) {
  const version = run('rustc', ['--version']).match(/ (\d+\.\d+)\./)[1]
  return partsOf('rust', version, platform).parts
}

/** The packages in js/vendor's bundles, whose texts are at the top of each, and Node's code. */
function hostJavaScript() {
  const js = join(repo, 'crates/karui-js/js')
  const rows = (file) => [...readText(join(js, file)).matchAll(/^\| `.*$/gm)].map(([row]) => row.split('|').map((cell) => cell.replaceAll('`', '').trim()))
  const vendored = rows('vendor/LICENSES.md').map(([, name, version, licence, file]) => {
    const { text } = commentIn(join(js, '..', file), `${name}@${version} (${licence})`)
    return {
      name, version, licence, address: `https://www.npmjs.com/package/${name}/v/${version}`,
      texts: [{ name: 'comment', text: tidy(text.slice(text.indexOf('\n'))) }]
    }
  })
  const list = readText(join(js, 'LICENSES-node.md'))
  const version = list.match(/Node\.js v([\d.]+)/)[1]
  const files = new Set(rows('LICENSES-node.md').map(([, file]) => file.split(' ')[0]))
  // Two files only point to the list, for Node's own notice, which others have.
  const notices = [...files].map((file) => findComment(join(js, '..', file), 'Copyright')).filter(Boolean)
  return [...vendored, {
    name: 'Node.js', version, licence: 'MIT', address: `https://github.com/nodejs/node/tree/v${version}/lib`, note: 'parts of its JavaScript',
    texts: notices.map((text) => ({ name: 'comment', text }))
  }]
}

/** What @karui/react-dom has a page's bundle contain. */
function pagePackages() {
  return Object.keys(json(join(repo, 'packages/react-dom/package.json')).dependencies).map((name) => {
    const dir = join(repo, 'node_modules', name)
    if (!existsSync(dir)) throw new Error(`${name} is not installed: run npm ci`)
    const { version, license } = json(join(dir, 'package.json'))
    return { name, version, licence: license, address: `https://www.npmjs.com/package/${name}/v/${version}`, texts: licenceFiles(dir) }
  })
}

export const collect = ({ platform }) =>
  combine([...crates(platform), ...rustLibrary(platform), ...hostJavaScript(), ...pagePackages()])

function main() {
  const { values: { platform, out } } = parseArgs({ options: { platform: { type: 'string' }, out: { type: 'string' } } })
  if (!PROGRAMS[platform] || !out) throw new Error('usage: licences.mjs --platform linux|win --out <file>')
  const { text, problems } = collect({ platform })
  if (problems.length) throw new Error(problems.join('\n  '))
  mkdirSync(dirname(resolve(out)), { recursive: true })
  writeFileSync(out, text)
}

// The real path: with a link in it, nothing would run and nothing would say so.
if (process.argv[1] && import.meta.url === pathToFileURL(realpathSync(process.argv[1])).href) {
  try {
    main()
  } catch (e) {
    console.error(`licences: ${e.message}`)
    process.exitCode = 1
  }
}
