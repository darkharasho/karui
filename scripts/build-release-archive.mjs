#!/usr/bin/env node
// Puts a host build and the packager, with every package it needs, into the one archive an app's
// release workflow downloads and checks by its sha256:
//   karui-<version>-<platform>.tar.gz
//     host/                    --host's files
//     packages/, apps/         the packager, the two packages a renderer build uses, its configs
//     node_modules/            their dependencies for <platform>, as package-lock.json has them
//
// Usage: node scripts/build-release-archive.mjs --host <dir> --platform linux|win --version <x.y.z> --out <dir>
//
// It runs on Linux for both platforms (GNU tar) and takes the sources from the commit checked out,
// so the same commit and the same host give the same bytes. The packages come from npm's registry,
// or its cache, and npm checks them against package-lock.json. Nothing is published.
import { spawnSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { chmodSync, cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join, relative, resolve } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { parseArgs } from 'node:util'

const repo = resolve(dirname(fileURLToPath(import.meta.url)), '..')
const LICENCES = 'THIRD-PARTY-LICENSES.txt'
/** What a host dir has to have, and npm's options. */
const PLATFORMS = {
  linux: { host: ['karui', 'karui-rescue', LICENCES], npm: ['--os=linux', '--cpu=x64', '--libc=glibc'] },
  win: { host: ['karui.exe', 'karui-rescue.exe', 'msvcp140.dll', 'vcruntime140.dll', 'vcruntime140_1.dll', LICENCES], npm: ['--os=win32', '--cpu=x64'] }
}
const SOURCES = [
  'LICENSE', 'package.json', 'package-lock.json', 'apps',
  ...['packager', 'react-dom', 'vite-plugin'].flatMap((name) => [`packages/${name}/package.json`, `packages/${name}/src`])
]

function run(cmd, args, options = {}) {
  const r = spawnSync(cmd, args, { stdio: ['ignore', 'pipe', 'inherit'], maxBuffer: 1 << 30, ...options })
  if (r.status !== 0) throw new Error(`${cmd} ${args[0]} failed (${r.status ?? r.signal ?? r.error?.message})`)
  return r.stdout
}

/**
 * Archives `dir` as `file`, whose bytes depend only on the names and contents of the files and on
 * `time`, in seconds. Fails on a link, which Windows may not be allowed to unpack.
 */
export function writeArchive({ dir, file, time }) {
  chmodSync(dir, 0o755)
  for (const entry of readdirSync(dir, { recursive: true, withFileTypes: true })) {
    const path = join(entry.parentPath, entry.name)
    const name = relative(dir, path)
    if (!entry.isFile() && !entry.isDirectory()) throw new Error(`${name} is a link or a special file`)
    chmodSync(path, entry.isDirectory() || name === 'host/karui' || name === 'host/karui-rescue' ? 0o755 : 0o644)
  }
  run('tar', [
    '--create', '--file', file, '--directory', dir, '--sort=name', '--format=gnu', `--mtime=@${time}`,
    '--owner=0', '--group=0', '--numeric-owner', '--use-compress-program=gzip -9n', '.'
  ])
}

function build({ host, platform, version, out }) {
  const { host: files, npm } = PLATFORMS[platform]
  for (const name of files) if (!existsSync(join(host, name))) throw new Error(`${host} has no ${name}`)
  const changed = run('git', ['-C', repo, 'status', '--porcelain', '--', ...SOURCES]).toString()
  if (changed) throw new Error(`the archive is made from a commit, and these have changes:\n${changed}`)

  const work = mkdtempSync(join(tmpdir(), 'karui-archive-'))
  try {
    const sources = run('git', ['-C', repo, 'archive', 'HEAD', ...SOURCES])
    run('tar', ['--extract', '--directory', work], { input: sources, stdio: ['pipe', 'pipe', 'inherit'] })
    run('npm', ['ci', '--omit=dev', '--ignore-scripts', '--no-bin-links', '--no-audit', '--no-fund', ...npm], { cwd: work })
    // Links to packages/, which karui-pack makes again.
    rmSync(join(work, 'node_modules/@karui'), { recursive: true })
    cpSync(host, join(work, 'host'), { recursive: true, dereference: true })
    mkdirSync(out, { recursive: true })
    const file = join(out, `karui-${version}-${platform}.tar.gz`)
    writeArchive({ dir: work, file, time: run('git', ['-C', repo, 'log', '-1', '--format=%ct']).toString().trim() })
    return file
  } finally {
    rmSync(work, { recursive: true, force: true })
  }
}

function main() {
  const text = { type: 'string' }
  const { values } = parseArgs({ options: { host: text, platform: text, version: text, out: text } })
  const { host, platform, version, out } = values
  if (!host || !out || !PLATFORMS[platform] || !/^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$/.test(version ?? '')) {
    throw new Error('usage: build-release-archive.mjs --host <dir> --platform linux|win --version <x.y.z> --out <dir>')
  }
  const file = build({ host: resolve(host), platform, version, out: resolve(out) })
  console.log(`${createHash('sha256').update(readFileSync(file)).digest('hex')}  ${file}`)
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try {
    main()
  } catch (e) {
    console.error(`build-release-archive: ${e.message}`)
    process.exitCode = 1
  }
}
