// The Vite plugin that builds a React renderer for KarUI: react-dom becomes @karui/react-dom,
// every .css import becomes an empty module, and the Tailwind classes the source uses are
// compiled (Task 6) into karui-styles.json next to the bundle.

import { createRequire } from 'node:module'
import { existsSync, readFileSync } from 'node:fs'
import { dirname, join, relative, resolve } from 'node:path'
import { Scanner } from '@tailwindcss/oxide'
import type { Plugin } from 'vite'
import { approximationOf } from './approximations.ts'
import { compileClasses } from './compileClasses.ts'

export interface KarUiOptions {
  /** The Tailwind entry stylesheet, relative to Vite's root (HML: `src/assets/main.css`). */
  cssEntry: string
  /**
   * Fail the build when a class or main.css rule uses CSS KarUI cannot render and that is not an
   * approximation listed in approximations.ts (spec 5.5). Default true. The environment overrides
   * it: KARUI_CSS_STRICT=0 turns it off, KARUI_CSS_STRICT=1 turns it on.
   */
  strict?: boolean
  /**
   * Exact candidates (classes) that are unsupported but must not fail a strict build: they are
   * still listed in the report, as `allowed unsupported: <candidate>` too. For CSS an app is about
   * to remove, so the strict build can be on meanwhile.
   */
  allowUnsupported?: string[]
  /**
   * Selector roots of entry-stylesheet rules that only the app's web build uses (`.md` matches
   * `.md`, `.md h1`, `.md > p`, not `.md-x`). They are skipped, and listed in the report under
   * `web-only (skipped):`.
   */
  webOnly?: string[]
}

const isStrict = (opt: boolean | undefined): boolean => {
  const env = process.env.KARUI_CSS_STRICT
  if (env === '0') return false
  if (env === '1') return true
  return opt ?? true
}

/** Plain files that a `.karui.` sibling replaces in the KarUI build; their classes are not scanned. */
function shadowedFiles(files: string[]): Set<string> {
  const shadowed = new Set<string>()
  for (const file of files.map(normalize)) {
    const m = /^(.*)\.karui\.tsx?$/.exec(file)
    if (!m) continue
    const name = m[1].split('/').pop()!
    let text = ''
    try {
      text = readFileSync(file, 'utf8')
    } catch {
      continue
    }
    // A platform file that imports its plain twin (`./Foo`) keeps the twin in the bundle.
    if (new RegExp(`['"]\\./${name.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}(?:\\.tsx?)?['"]`).test(text)) continue
    for (const ext of ['.tsx', '.ts', '.jsx', '.js']) if (files.map(normalize).includes(m[1] + ext)) shadowed.add(m[1] + ext)
  }
  return shadowed
}

const lineOf = (text: string, index: number): number => text.slice(0, index).split('\n').length

/** Where a dropped item comes from: the CSS rule's line for entry-stylesheet rules, else the first source line using the class. */
function locate(
  d: { candidate: string; declaration: string },
  fromCss: boolean,
  scanner: Scanner,
  liveFiles: string[],
  cssPath: string,
  cssText: string,
  root: string
): string {
  const rel = (p: string): string => normalize(relative(root, p))
  if (fromCss) {
    // Selectors are matched whitespace-flexibly (`input,\ntextarea`); `body @apply x` by its utility.
    const needle = (/@apply\s+(\S+)$/.exec(d.candidate)?.[1] ?? d.candidate).trim()
    const re = new RegExp(needle.split(/[\s,]+/).filter(Boolean).map((w) => w.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')).join('[\\s,]+'))
    const m = re.exec(cssText)
    return m ? `${rel(cssPath)}:${lineOf(cssText, m.index)}` : `${rel(cssPath)}`
  }
  for (const file of liveFiles) {
    let content: string
    try {
      content = readFileSync(file, 'utf8')
    } catch {
      continue
    }
    const hit = scanner
      .getCandidatesWithPositions({ file, content, extension: file.split('.').pop() ?? '' })
      .find((c) => c.candidate === d.candidate)
    if (hit) return `${rel(file)}:${lineOf(content, hit.position)}`
  }
  return '(location unknown)'
}

const require = createRequire(import.meta.url)
const normalize = (p: string): string => p.replace(/\\/g, '/')

export default function karui(opts: KarUiOptions): Plugin[] {
  let root = ''
  /** CSS text of every .css import, by absolute path. */
  const cssTexts = new Map<string, string>()

  const config: Plugin = {
    name: 'karui:config',
    config() {
      return {
        resolve: {
          // Absolute targets: a bare '@karui/react-dom' would not resolve from the app's own tree.
          alias: [
            { find: /^react-dom$/, replacement: normalize(require.resolve('@karui/react-dom')) },
            { find: /^react-dom\/client$/, replacement: normalize(require.resolve('@karui/react-dom/client')) }
          ],
          dedupe: ['react', 'scheduler', 'zustand']
        },
        define: { 'process.env.NODE_ENV': '"production"' },
        build: {
          modulePreload: false,
          cssCodeSplit: false,
          rolldownOptions: { output: { format: 'iife' } }
        }
      }
    },
    configResolved(resolved) {
      root = resolved.root
    }
  }

  // The CSS goes through a virtual id without the .css suffix (it ends in .js), so Vite's own CSS pipeline
  // (PostCSS, Lightning CSS, the emitted stylesheet) never sees it.
  const VIRTUAL = '\0karui-css:'
  const css: Plugin = {
    name: 'karui:css',
    enforce: 'pre',
    async resolveId(source, importer, options) {
      if (!source.split('?')[0].endsWith('.css')) return null
      const resolved = await this.resolve(source, importer, { ...options, skipSelf: true })
      if (!resolved || resolved.external) return null
      return VIRTUAL + normalize(resolved.id.split('?')[0]) + '.js'
    },
    load(id) {
      if (!id.startsWith(VIRTUAL)) return null
      const path = id.slice(VIRTUAL.length, -'.js'.length)
      cssTexts.set(path, readFileSync(path, 'utf8'))
      return 'export default ""'
    }
  }

  // React-Native-style platform files: `./X` resolves to X.karui.tsx / X.karui.ts when present,
  // as does an html entry given from the root (HML's `<script src="/src/main.tsx">`).
  const platform: Plugin = {
    name: 'karui:platform-files',
    enforce: 'pre',
    resolveId(source, importer) {
      if (!importer || importer.startsWith('\0')) return null
      const from = normalize(importer.split('?')[0])
      const fromRoot = source.startsWith('/') && from.endsWith('.html')
      if (!source.startsWith('.') && !fromRoot) return null
      if (from.includes('/node_modules/') || source.includes('.karui.')) return null
      const target = fromRoot ? join(root, source) : resolve(dirname(from), source)
      const stem = target.replace(/\.(?:tsx|ts|jsx|js)$/, '')
      for (const ext of ['.karui.tsx', '.karui.ts']) {
        if (existsSync(stem + ext) && normalize(stem + ext) !== from) return normalize(stem + ext)
      }
      return null
    }
  }

  const styles: Plugin = {
    name: 'karui:styles',
    async generateBundle() {
      const entry = normalize(join(root, opts.cssEntry))
      const text = cssTexts.get(entry)
      if (text === undefined) {
        this.error(`karui: the CSS entry ${opts.cssEntry} (${entry}) was never imported`)
      }
      const scanner = new Scanner({
        sources: [{ base: root, pattern: '**/*.{ts,tsx}', negated: false }]
      })
      scanner.scan()
      const shadowed = shadowedFiles(scanner.files)
      const live = scanner.files.filter((f) => !shadowed.has(normalize(f)))
      // A fresh scanner: the first one has already seen every file, so it would report nothing new.
      const candidates = new Scanner({ sources: [] }).scanFiles(
        live.map((file) => ({ content: readFileSync(file, 'utf8'), extension: file.split('.').pop() ?? '' }))
      )
      const { table, dropped, cssDropped, webOnly } = await compileClasses(entry, text, candidates, { webOnly: opts.webOnly })
      this.emitFile({ type: 'asset', fileName: 'karui-styles.json', source: JSON.stringify(table) })
      // Scanned words that are not utilities at all (identifiers, strings) are not reports.
      const real = dropped.filter((d) => d.declaration !== '(not a Tailwind utility)')
      const approximated = new Set<string>()
      const unsupported: typeof real = []
      for (const d of real) {
        const note = approximationOf(d)
        if (note === undefined) unsupported.push(d)
        else approximated.add(`approximated: ${d.candidate} (${note})`)
      }
      const allow = new Set(opts.allowUnsupported ?? [])
      const allowed = [...new Set(unsupported.filter((d) => allow.has(d.candidate)).map((d) => `allowed unsupported: ${d.candidate}`))]
      const failing = unsupported.filter((d) => !allow.has(d.candidate))
      const lines = [
        ...unsupported.map((d) => `${d.candidate}\t${d.declaration}`),
        ...allowed,
        ...approximated,
        ...(webOnly.length ? ['web-only (skipped):', ...webOnly.map((s) => `  ${s}`)] : [])
      ]
      this.emitFile({
        type: 'asset',
        fileName: 'karui-styles.report.txt',
        source: lines.length ? lines.join('\n') + '\n' : ''
      })
      if (failing.length && isStrict(opts.strict)) {
        const items = failing.map(
          (d) => `  ${locate(d, cssDropped.includes(d), scanner, live, entry, text, root)}  ${d.candidate}  ${d.declaration}`
        )
        this.error(
          `karui: ${failing.length} unsupported CSS item(s) (set strict: false or KARUI_CSS_STRICT=0 to only report):\n` +
            items.join('\n')
        )
      }
    }
  }

  return [config, platform, css, styles]
}
