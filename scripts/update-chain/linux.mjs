#!/usr/bin/env node
// HML's whole update chain on Linux with real AppImages: the published Electron HML, KarUI builds
// and the way back, each step through the app's own updater.
//
//   node scripts/update-chain/linux.mjs [--only <case>[,<case>]] [--hml <checkout>] [--host <folder>]
//
// `--hml` is an HML checkout of its karui branch with its packages installed, else $HML_DIR or
// ~/Documents/GitHub/hml-karui; its committed state is packed. `--host` is what
// scripts/build-host-linux.sh makes, else target/host-linux, which must not be older than its sources.
//
// The cases run in a sandbox (sandbox.sh) without a network, real home folder or real session. It
// needs no root, but unprivileged user namespaces, cage, dbus-daemon, squashfs-tools, setcap,
// libfuse 2, libsecret and Mesa's software Vulkan driver.
import { execFileSync, spawn } from 'node:child_process'
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readdirSync, realpathSync, rmSync } from 'node:fs'
import { homedir } from 'node:os'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { parseArgs } from 'node:util'
import { prepare, target } from './builds.mjs'
import { CASES, KNOWN_FAILURES, runCases } from './cases.mjs'

const here = dirname(fileURLToPath(import.meta.url))
const repo = resolve(here, '../..')

function readOptions() {
  const text = { type: 'string' }
  const { values } = parseArgs({ options: { only: text, hml: text, host: text } })
  const only = values.only?.split(',') ?? Object.keys(CASES)
  const names = Object.keys({ ...CASES, ...KNOWN_FAILURES })
  const unknown = only.filter((name) => !names.includes(name))
  if (unknown.length) throw new Error(`no case ${unknown.join(', ')}; there are ${names.join(', ')}`)
  return {
    only,
    hml: resolve(values.hml ?? process.env.HML_DIR ?? join(homedir(), 'Documents/GitHub/hml-karui')),
    host: resolve(values.host ?? join(repo, 'target/host-linux')),
    checkSources: values.host === undefined
  }
}

/** The fake wallets' program, in our folder: cargo's may be one the sandbox hides. */
function buildFakes() {
  const args = ['build', '--quiet', '-p', 'karui-secret-fakes', '--message-format=json']
  const messages = execFileSync('cargo', args, { cwd: repo, encoding: 'utf8', stdio: ['ignore', 'pipe', 'inherit'] })
  const { executable } = messages.split('\n').filter(Boolean).map((line) => JSON.parse(line)).find((message) => message.executable)
  const copy = join(target, 'karui-secret-fakes')
  rmSync(copy, { force: true })
  copyFileSync(executable, copy)
  return copy
}

/** Runs the cases in the sandbox. Resolves to the exit code. */
function runInSandbox(config) {
  // What a run that was killed left.
  for (const name of readdirSync(target)) {
    const pid = /^run-(\d+)-/.exec(name)?.[1]
    if (pid && !existsSync(`/proc/${pid}`)) rmSync(join(target, name), { recursive: true, force: true })
  }
  const tmp = mkdtempSync(join(target, `run-${process.pid}-`))
  const home = realpathSync(homedir())
  const node = resolve(process.execPath, '../..')
  const keep = [repo, node].map((folder) => realpathSync(folder)).filter((folder) => folder.startsWith(`${home}/`))
  const namespaces = ['--user', '--map-root-user', '--net', '--mount', '--pid', '--fork', '--kill-child', '--mount-proc']
  const sandbox = ['sh', join(realpathSync(here), 'sandbox.sh'), tmp, home, keep.join(':'), String(process.getuid()), String(process.getgid())]
  const inside = [realpathSync(process.execPath), join(realpathSync(here), 'linux.mjs'), '--inside', JSON.stringify({ ...config, realHome: home })]
  const child = spawn('unshare', [...namespaces, ...sandbox, ...inside], {
    // The cases end when this pipe closes, so that they don't outlive this program.
    stdio: ['pipe', 'inherit', 'inherit'],
    env: { PATH: `${process.env.PATH}:/usr/sbin:/sbin`, HOME: '/tmp', LANG: 'C.UTF-8' }
  })
  // The kernel ends everything in the sandbox with it.
  for (const signal of ['SIGINT', 'SIGTERM', 'SIGHUP']) process.on(signal, () => child.kill('SIGKILL'))
  return new Promise((done, fail) => {
    child.on('error', fail)
    child.on('exit', (code) => {
      rmSync(tmp, { recursive: true, force: true })
      done(code ?? 1)
    })
  })
}

if (process.argv[2] === '--inside') {
  process.stdin.on('end', () => process.exit(1)).resume()
  process.exit((await runCases(JSON.parse(process.argv[3]))) ? 0 : 1)
}
try {
  const { only, ...options } = readOptions()
  mkdirSync(target, { recursive: true })
  const { versions, ...builds } = await prepare(options)
  console.log(`update-chain: HML ${versions.hml}, KarUI ${versions.karui}, host ${versions.host}`)
  process.exitCode = await runInSandbox({ only, builds, fakes: buildFakes() })
  for (const [name, { reason }] of Object.entries(KNOWN_FAILURES)) {
    if (!only.includes(name)) console.log(`not run: ${name}, known to fail: ${reason}`)
  }
} catch (error) {
  console.error(`update-chain: ${error.message}`)
  process.exitCode = 1
}
