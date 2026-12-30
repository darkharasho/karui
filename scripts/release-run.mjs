// Publishes the release archives that one CI run made as the KarUI release v<version>, without
// building anything: an app pins an archive's sha256, and another build of it has other bytes
// (packages/packager/README.md, "The release archive"). .github/workflows/release.yml runs it, with
// RUN (the run's number, as in its address), VERSION and GH_TOKEN set.
//
// A re-run keeps its run's number. What the run holds now is published: of two artifacts with one
// name, the later attempt's.
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { closeSync, createReadStream, mkdtempSync, openSync, readdirSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { pathToFileURL } from 'node:url'

const WORKFLOW = '.github/workflows/ci.yml'
const PLATFORMS = ['linux', 'win']
const VERSION = /^\d+\.\d+\.\d+$/

const artifactName = (platform) => `karui-archive-${platform}`
const archiveName = (version, platform) => `karui-${version}-${platform}.tar.gz`
const badVersion = (version) => `The version ${JSON.stringify(version) ?? ''} is not x.y.z.`

/**
 * Why the run must not be released as `version`; an empty list if it may be. `run` and `artifacts`
 * are as GitHub's API has them, and an artifact that was downloaded has its `files`' names.
 * `tags` are the repository's tag names, `releases` its releases, drafts included.
 */
export function checkRun({ run, version, artifacts, isOnMain, tags, releases }) {
  if (!VERSION.test(version)) return [badVersion(version)]
  const reasons = []
  const refuse = (reason) => reasons.push(reason)
  if (run.path !== WORKFLOW) refuse(`The run is not one of ${WORKFLOW}.`)
  if (run.status !== 'completed') refuse('The run has not finished.')
  else if (run.conclusion !== 'success') refuse(`The run ended in ${run.conclusion}.`)
  // Only a push's run makes the archives.
  if (run.event !== 'push') refuse(`The run was started by ${run.event}, not by a push.`)
  if (run.head_repository?.full_name !== run.repository.full_name) refuse("The run is of another repository's code.")
  if (!isOnMain) refuse(`The run's commit ${run.head_sha} is not on main.`)

  for (const platform of PLATFORMS) {
    const name = artifactName(platform)
    const artifact = artifacts.find((a) => a.name === name)
    const file = archiveName(version, platform)
    if (!artifact) refuse(`The run's artifact ${name} does not exist.`)
    else if (artifact.expired) refuse(`The run's artifact ${name} has expired.`)
    else if (artifact.files.join() !== file) refuse(`${name} holds ${artifact.files.join(', ')}, not only ${file}.`)
  }

  const tag = `v${version}`
  if (tags.includes(tag)) refuse(`The tag ${tag} exists. A published version is never replaced.`)
  for (const release of releases.filter((r) => r.tag_name === tag)) {
    refuse(
      release.draft
        ? `A draft of ${tag} exists. If an earlier start left it, delete it and start again.`
        : `The release ${tag} exists. A published version is never replaced.`
    )
  }
  return reasons
}

/** The release's text. `sums` has the sha256 of each platform's archive. */
export function notes({ version, run, sums }) {
  const rows = PLATFORMS.map((platform) => `| ${archiveName(version, platform)} | \`${sums[platform]}\` |`)
  return ['| File | sha256 |', '| --- | --- |', ...rows, '', `CI run ${run.id}, commit ${run.head_sha}`, ''].join('\n')
}

async function sha256Of(file) {
  const hash = createHash('sha256')
  for await (const chunk of createReadStream(file)) hash.update(chunk)
  return hash.digest('hex')
}

/** Runs gh, and returns what it prints, or writes that to the new file `out`. */
function runGh(args, { out } = {}) {
  const file = out && openSync(out, 'wx')
  try {
    return execFileSync('gh', args, {
      encoding: 'utf8',
      maxBuffer: 1 << 26,
      stdio: ['ignore', file ?? 'pipe', 'inherit']
    })
  } finally {
    if (file) closeSync(file)
  }
}

const runUnzip = (zip, dir) => execFileSync('unzip', ['-q', zip, '-d', dir], { stdio: 'inherit' })

/**
 * Reads the run from GitHub, downloads its archives into `dir` and checks it. Changes nothing there.
 * Returns the run, `checkRun`'s reasons and each platform's archive.
 */
export async function inspect({ run: id, version, repo, dir, gh = runGh, unzip = runUnzip }) {
  if (!/^[1-9]\d*$/.test(id)) throw new Error(`${JSON.stringify(id) ?? 'Nothing'} is not the number of a run.`)
  if (!VERSION.test(version)) throw new Error(badVersion(version))
  const api = (path, ...args) => gh(['api', `repos/${repo}/${path}`, ...args])
  // Every page, one line for each thing.
  const list = (path, jq) => api(path, '--paginate', '--jq', jq).split('\n').filter(Boolean)
  const objects = (path, jq) => list(path, jq).map((line) => JSON.parse(line))

  const run = JSON.parse(api(`actions/runs/${id}`))
  if (!/^[0-9a-f]{40}$/.test(run.head_sha)) throw new Error(`The run ${id} names no commit.`)
  const compared = api(`compare/main...${run.head_sha}`, '--jq', '.status').trim()

  // The newest first, so that it is the one found by its name.
  const artifacts = objects(`actions/runs/${id}/artifacts?per_page=100`, '.artifacts[]').sort((a, b) => b.id - a.id)
  const files = {}
  for (const platform of PLATFORMS) {
    const artifact = artifacts.find((a) => a.name === artifactName(platform))
    if (!artifact || artifact.expired) continue
    const zip = join(dir, `${platform}.zip`)
    gh(['api', `repos/${repo}/actions/artifacts/${artifact.id}/zip`], { out: zip })
    unzip(zip, join(dir, platform))
    rmSync(zip, { force: true })
    artifact.files = readdirSync(join(dir, platform))
    files[platform] = join(dir, platform, archiveName(version, platform))
  }

  const reasons = checkRun({
    run,
    version,
    artifacts,
    isOnMain: compared === 'behind' || compared === 'identical',
    tags: list('tags?per_page=100', '.[].name'),
    releases: objects('releases?per_page=100', '.[] | {tag_name, draft}')
  })
  return { run, reasons, files }
}

/**
 * Releases the run's two archives as v<version> on the run's commit: as a draft first, which makes
 * no tag, and published once the files read back from it are the ones uploaded.
 */
export async function release({ run: id, version, repo, gh = runGh, unzip = runUnzip, tmp = tmpdir() }) {
  const dir = mkdtempSync(join(tmp, 'karui-release-'))
  try {
    const { run, reasons, files } = await inspect({ run: id, version, repo, dir, gh, unzip })
    if (reasons.length) throw new Error(`Run ${id} is not released as ${version}:\n${reasons.join('\n')}`)

    const tag = `v${version}`
    const sums = {}
    for (const platform of PLATFORMS) sums[platform] = await sha256Of(files[platform])
    const text = notes({ version, run, sums })
    const notesFile = join(dir, 'notes.md')
    writeFileSync(notesFile, text)

    try {
      gh([
        'release', 'create', tag, ...PLATFORMS.map((platform) => files[platform]), '--repo', repo, '--draft',
        '--target', run.head_sha, '--title', `KarUI ${version}`, '--notes-file', notesFile
      ])
      const back = join(dir, 'back')
      gh(['release', 'download', tag, '--repo', repo, '--dir', back])
      for (const platform of PLATFORMS) {
        const name = archiveName(version, platform)
        if ((await sha256Of(join(back, name))) !== sums[platform]) {
          throw new Error(`${name} of the draft is not the file that was uploaded.`)
        }
      }
      gh(['release', 'edit', tag, '--repo', repo, '--draft=false'])
    } catch (e) {
      throw new Error(
        `${e.message}\n${tag} was not published. If there is a draft of ${tag} among the releases, delete it ` +
          'before you start again.',
        { cause: e }
      )
    }
    return text
  } finally {
    rmSync(dir, { recursive: true, force: true })
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try {
    const { RUN, VERSION: version, GITHUB_REPOSITORY: repo } = process.env
    const text = await release({ run: RUN, version, repo })
    console.log(`Published v${version}.\n\n${text}`)
  } catch (e) {
    // A message of more than one line needs its line breaks encoded to stay one annotation.
    console.error(`::error::${e.message.replaceAll('%', '%25').replaceAll('\n', '%0A')}`)
    process.exitCode = 1
  }
}
