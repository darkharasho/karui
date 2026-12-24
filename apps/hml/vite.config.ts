// Builds HML's renderer for KarUI. Env: HML_DIR (default ../../../hml, beside the checkout),
// KARUI_OUT (output directory; nothing is ever written under HML_DIR).
import { dirname, isAbsolute, join, relative, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import react from '@vitejs/plugin-react'
import { defineConfig } from 'vite'
import karui from '@karui/vite-plugin'

const here = dirname(fileURLToPath(import.meta.url))
const hml = resolve(here, process.env.HML_DIR ?? '../../../hml')
const out = process.env.KARUI_OUT ?? resolve(here, '../../target/hml-renderer')

// emptyOutDir wipes the output: never let it point into HML.
const rel = relative(hml, out)
if (rel === '' || (!rel.startsWith('..') && !isAbsolute(rel))) {
  throw new Error(`karui: KARUI_OUT (${out}) is inside HML_DIR (${hml}); HML is read-only`)
}

export default defineConfig({
  root: join(hml, 'src/renderer'),
  base: './', // loaded from disk, like electron-vite's renderer
  cacheDir: resolve(here, '../../target/.vite-cache-hml'),
  resolve: { alias: { '@renderer': join(hml, 'src/renderer/src') } },
  // strict: false until Task 8 turns it on, while Tasks 5-8 burn down docs/notes/m2-css-backlog.md.
  plugins: [react(), ...karui({ cssEntry: 'src/assets/main.css', strict: false })],
  build: { outDir: out, emptyOutDir: true }
})
