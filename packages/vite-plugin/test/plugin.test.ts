import { mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { afterAll, describe, expect, it } from 'vitest'
import { spawnSync } from 'node:child_process'
import { build, loadConfigFromFile } from 'vite'
import karui, { type KarUiOptions } from '../src/index.ts'
import { hmlGridClasses } from './hmlGridClasses.ts'

const HML_DIR = process.env.HML_DIR
const config = resolve(dirname(fileURLToPath(import.meta.url)), '../../../apps/hml/vite.config.ts')
const out = mkdtempSync(join(tmpdir(), 'karui-plugin-'))
afterAll(() => rmSync(out, { recursive: true, force: true }))

/** HML's renderer built once for KarUI (into `out`); its one script's text. */
let hmlBuild: Promise<string> | undefined
function buildHml(): Promise<string> {
  hmlBuild ??= (async () => {
    process.env.HML_DIR = HML_DIR
    process.env.KARUI_OUT = out
    await build({ configFile: config, logLevel: 'warn' })
    const html = readFileSync(join(out, 'index.html'), 'utf8')
    expect(html.match(/<script\b/g)).toHaveLength(1)
    const src = /<script[^>]*\ssrc="([^"]+)"/.exec(html)![1]
    return readFileSync(join(out, src.replace(/^\.?\//, '')), 'utf8')
  })()
  return hmlBuild
}

/** False (and the test skips) without HML_DIR, unless KARUI_REQUIRE_HML=1 makes that a failure. */
function haveHml(): boolean {
  if (HML_DIR) return true
  if (process.env.KARUI_REQUIRE_HML === '1') throw new Error('HML_DIR not set (KARUI_REQUIRE_HML=1)')
  console.log('SKIPPED: HML_DIR not set')
  return false
}

describe('karui vite plugin', () => {
  it('builds_hml_renderer', { timeout: 600_000 }, async () => {
    if (!haveHml()) return
    const bundle = await buildHml()

    expect(bundle).not.toContain('react-dom.production')
    expect(bundle).toContain('__karui')
    // An iife has no module syntax at the top level.
    expect(bundle).not.toMatch(/^\s*(import|export)\b/m)

    const styles = JSON.parse(readFileSync(join(out, 'karui-styles.json'), 'utf8'))
    for (const name of hmlGridClasses) {
      expect(styles.classes[name], `no style entry for ${name}`).toBeDefined()
    }
    expect(Object.keys(styles.root).length).toBeGreaterThan(0)
    expect(readdirSync(out)).toContain('karui-styles.report.txt')
  })

  it('HML karui build uses main.karui.tsx and Markdown.karui.tsx', { timeout: 600_000 }, async () => {
    if (!haveHml()) return
    const bundle = await buildHml()
    // Markdown.karui.tsx: READMEs are drawn by the host's karui-markdown element.
    // (Booleans, so a failure doesn't print the whole bundle.)
    // (react-dom's tag list names it too: look for an element made with props.)
    expect(/[`"']karui-markdown[`"'],\s*\{/.test(bundle), 'bundle renders karui-markdown').toBe(true)
    // Neither HML's Electron Markdown pipeline (marked + DOMPurify) nor any shim for it.
    expect(/dompurify/i.test(bundle), 'bundle has DOMPurify').toBe(false)
    expect(bundle.includes('marked(): input parameter'), 'bundle has marked').toBe(false)
    // main.karui.tsx: the root is made without document.getElementById('root').
    expect(/getElementById\(\s*[`"']root[`"']\s*\)/.test(bundle), "bundle looks up '#root'").toBe(false)
  })
})

describe('read-only HML guards', () => {
  it('refuses_out_dir_inside_hml', async () => {
    const hml = mkdtempSync(join(tmpdir(), 'karui-fakehml-'))
    process.env.HML_DIR = hml
    process.env.KARUI_OUT = join(hml, 'out/renderer')
    try {
      await expect(loadConfigFromFile({ command: 'build', mode: 'production' }, config)).rejects.toThrow(/inside HML_DIR/)
    } finally {
      rmSync(hml, { recursive: true, force: true })
      delete process.env.HML_DIR
      delete process.env.KARUI_OUT
    }
  })

  it('stage_script_refuses_hml_containing_the_stage', () => {
    // The repo root has a package.json, so as --hml it contains target/stage.
    const repo = resolve(dirname(fileURLToPath(import.meta.url)), '../../..')
    const r = spawnSync(process.execPath, [join(repo, 'scripts/stage-hml.mjs'), '--hml', repo], { encoding: 'utf8' })
    expect(r.status).toBe(2)
    expect(r.stderr).toMatch(/is inside .*, which is read-only/)
  })
})

describe('strict CSS and platform files', () => {
  const base = join(dirname(fileURLToPath(import.meta.url)), '.tmp-fixtures')
  afterAll(() => rmSync(base, { recursive: true, force: true }))

  /** A tiny app under test/ (so `@import 'tailwindcss'` resolves) built with the karui plugin. */
  async function buildFixture(files: Record<string, string>, strict?: boolean, extra: Partial<KarUiOptions> = {}) {
    mkdirSync(base, { recursive: true })
    const dir = mkdtempSync(join(base, 'app-'))
    files['index.html'] ??= '<!doctype html><script type="module" src="./main.ts"></script>'
    for (const [name, text] of Object.entries(files)) writeFileSync(join(dir, name), text)
    const outDir = join(dir, 'dist')
    await build({
      configFile: false,
      root: dir,
      logLevel: 'silent',
      plugins: [...karui({ cssEntry: 'main.css', ...(strict === undefined ? {} : { strict }), ...extra })],
      build: { outDir, emptyOutDir: true }
    })
    return outDir
  }
  const app = (classes: string, css = '') => ({
    'main.css': `@import 'tailwindcss';\n${css}`,
    'main.ts': `import './main.css'\nimport { cls } from './Foo'\nconsole.log(cls)\n`,
    'Foo.tsx': `export const cls = 'x ${classes}'\n`
  })
  const bundleOf = (out: string) => {
    const f = readdirSync(join(out, 'assets')).find((n) => n.endsWith('.js'))!
    return readFileSync(join(out, 'assets', f), 'utf8')
  }

  it('strict build fails listing every unsupported rule', { timeout: 120_000 }, async () => {
    const files = app('skew-x-3', `body { color: #ffffff; }\n@container (min-width: 400px) {\n  .x { color: red; }\n}\n`)
    const err: Error = await buildFixture(files).then(
      () => new Error('build passed'),
      (e: Error) => e
    )
    expect(err.message).toContain('skew-x-3')
    expect(err.message).toContain('Foo.tsx:1')
    expect(err.message).toContain('@container (min-width: 400px)')
    expect(err.message).toContain('main.css:3')
  })

  it('approximated rules pass and are reported', { timeout: 120_000 }, async () => {
    const out = await buildFixture(app('scale-125 backdrop-blur-sm'))
    const report = readFileSync(join(out, 'karui-styles.report.txt'), 'utf8')
    expect(report).toContain('approximated:')
    expect(report).toContain('approximated: scale-125 (none)')
    // Blur is drawn (Task 24), so it is not in the report.
    expect(report).not.toContain('backdrop-blur-sm')
  })

  it('allowUnsupported candidates are reported but do not fail', { timeout: 120_000 }, async () => {
    const out = await buildFixture(app('skew-x-3'), true, { allowUnsupported: ['skew-x-3'] })
    const report = readFileSync(join(out, 'karui-styles.report.txt'), 'utf8')
    expect(report).toContain('skew-x-3')
    expect(report).toContain('allowed unsupported: skew-x-3')
    // Exact strings only: another unsupported candidate still fails.
    await expect(buildFixture(app('skew-x-3 skew-y-3'), true, { allowUnsupported: ['skew-x-3'] })).rejects.toThrow(
      /skew-y-3/
    )
  })

  it('webOnly selector roots are skipped and listed', { timeout: 120_000 }, async () => {
    const css = `.md {\n  color: red;\n  h1 { margin: 0; }\n}\n.md-x { width: 1px; }\n`
    const out = await buildFixture(app('flex', css), true, { webOnly: ['.md'] }).catch((e: Error) => e)
    // `.md-x` is not under the `.md` root: still unsupported.
    expect(out).toBeInstanceOf(Error)
    expect((out as Error).message).toContain('.md-x')
    expect((out as Error).message).not.toMatch(/\s\.md\s/)
    const ok = await buildFixture(app('flex', `.md {\n  color: red;\n  h1 { margin: 0; }\n}\n.md > p { margin: 0; }\n`), true, {
      webOnly: ['.md']
    })
    const report = readFileSync(join(ok, 'karui-styles.report.txt'), 'utf8')
    expect(report).toContain('web-only (skipped):\n  .md\n  .md > p\n')
  })

  it('strict false and KARUI_CSS_STRICT override', { timeout: 120_000 }, async () => {
    const out = await buildFixture(app('skew-x-3'), false)
    expect(readFileSync(join(out, 'karui-styles.report.txt'), 'utf8')).toContain('skew-x-3')
    process.env.KARUI_CSS_STRICT = '0'
    try {
      await buildFixture(app('skew-x-3'), true)
    } finally {
      delete process.env.KARUI_CSS_STRICT
    }
    process.env.KARUI_CSS_STRICT = '1'
    try {
      await expect(buildFixture(app('skew-x-3'), false)).rejects.toThrow(/skew-x-3/)
    } finally {
      delete process.env.KARUI_CSS_STRICT
    }
  })

  it('karui platform file wins over the plain file', { timeout: 120_000 }, async () => {
    const files = {
      ...app('flex'),
      'Foo.tsx': `export const cls = 'PLAIN_MARK flex'\n`,
      'Foo.karui.tsx': `export const cls = 'KARUI_MARK flex'\n`
    }
    const bundle = bundleOf(await buildFixture(files))
    expect(bundle).toContain('KARUI_MARK')
    expect(bundle).not.toContain('PLAIN_MARK')
  })

  it('a platform file shadows the unsupported classes of the plain file it replaces', { timeout: 120_000 }, async () => {
    const files = {
      ...app('flex'),
      'Foo.tsx': `export const cls = 'skew-x-3'\n`,
      'Foo.karui.tsx': `export const cls = 'KARUI_MARK flex'\n`
    }
    const bundle = bundleOf(await buildFixture(files, true))
    expect(bundle).toContain('KARUI_MARK')
  })

  it('an html entry given from the root gets its karui platform file', { timeout: 120_000 }, async () => {
    // HML's index.html loads `/src/main.tsx`; the KarUI build must run main.karui.tsx instead.
    const files = {
      ...app('flex'),
      'index.html': '<!doctype html><script type="module" src="/main.ts"></script>',
      'main.ts': `import './main.css'\nconsole.log('PLAIN_MARK')\n`,
      'main.karui.ts': `import './main.css'\nconsole.log('KARUI_MARK')\n`
    }
    const bundle = bundleOf(await buildFixture(files))
    expect(bundle).toContain('KARUI_MARK')
    expect(bundle).not.toContain('PLAIN_MARK')
  })

  it('a platform file importing ./Foo gets the plain file', { timeout: 120_000 }, async () => {
    const files = {
      ...app('flex'),
      'Foo.tsx': `export const base = 'PLAIN_MARK flex'\n`,
      'Foo.karui.tsx': `import { base } from './Foo'\nexport const cls = base + ' KARUI_MARK'\n`
    }
    const bundle = bundleOf(await buildFixture(files))
    expect(bundle).toContain('KARUI_MARK')
    expect(bundle).toContain('PLAIN_MARK')
  })
})
