// The Vite plugin that builds a React renderer for KarUI: react-dom becomes @karui/react-dom,
// every .css import becomes an empty module, and the Tailwind classes the source uses are
// compiled (Task 6) into karui-styles.json next to the bundle.

import { createRequire } from 'node:module'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { Scanner } from '@tailwindcss/oxide'
import type { Plugin } from 'vite'
import { compileClasses } from './compileClasses.ts'

export interface KarUiOptions {
  /** The Tailwind entry stylesheet, relative to Vite's root (HML: `src/assets/main.css`). */
  cssEntry: string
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

  const styles: Plugin = {
    name: 'karui:styles',
    async generateBundle() {
      const entry = normalize(join(root, opts.cssEntry))
      const text = cssTexts.get(entry)
      if (text === undefined) {
        this.error(`karui: the CSS entry ${opts.cssEntry} (${entry}) was never imported`)
      }
      const candidates = new Scanner({
        sources: [{ base: root, pattern: '**/*.{ts,tsx}', negated: false }]
      }).scan()
      const { table, dropped } = await compileClasses(entry, text, candidates)
      this.emitFile({ type: 'asset', fileName: 'karui-styles.json', source: JSON.stringify(table) })
      // Scanned words that are not utilities at all (identifiers, strings) are not reports.
      const lines = dropped
        .filter((d) => d.declaration !== '(not a Tailwind utility)')
        .map((d) => `${d.candidate}\t${d.declaration}`)
      this.emitFile({
        type: 'asset',
        fileName: 'karui-styles.report.txt',
        source: lines.length ? lines.join('\n') + '\n' : ''
      })
    }
  }

  return [config, css, styles]
}
