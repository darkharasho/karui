import { mkdtempSync, readFileSync, readdirSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { afterAll, describe, expect, it } from 'vitest'
import { build } from 'vite'
import { hmlGridClasses } from './hmlGridClasses.ts'

const HML_DIR = process.env.HML_DIR
const config = resolve(dirname(fileURLToPath(import.meta.url)), '../../../apps/hml/vite.config.ts')
const out = mkdtempSync(join(tmpdir(), 'karui-plugin-'))
afterAll(() => rmSync(out, { recursive: true, force: true }))

describe('karui vite plugin', () => {
  it('builds_hml_renderer', { timeout: 600_000 }, async () => {
    if (!HML_DIR) {
      if (process.env.KARUI_REQUIRE_HML === '1') throw new Error('HML_DIR not set (KARUI_REQUIRE_HML=1)')
      console.log('SKIPPED: HML_DIR not set')
      return
    }
    process.env.HML_DIR = HML_DIR
    process.env.KARUI_OUT = out
    await build({ configFile: config, logLevel: 'warn' })

    const html = readFileSync(join(out, 'index.html'), 'utf8')
    expect(html.match(/<script\b/g)).toHaveLength(1)
    const src = /<script[^>]*\ssrc="([^"]+)"/.exec(html)![1]
    const bundle = readFileSync(join(out, src.replace(/^\.?\//, '')), 'utf8')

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
})
