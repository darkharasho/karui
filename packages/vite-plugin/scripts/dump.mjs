// Prints the style table for HML's grid-screen class list as JSON on stdout (the dropped
// declarations go to stderr). Usage: node packages/vite-plugin/scripts/dump.mjs [HML_DIR]
// Imports the .ts sources through Node's type stripping.
import { readFileSync } from 'node:fs'
import { homedir } from 'node:os'
import { join } from 'node:path'
import { compileClasses } from '../src/compileClasses.ts'
import { hmlGridClasses } from '../test/hmlGridClasses.ts'

const hml = process.argv[2] ?? process.env.HML_DIR ?? join(homedir(), 'Documents/GitHub/hml')
const entry = join(hml, 'src/renderer/src/assets/main.css')
const { table, dropped } = await compileClasses(entry, readFileSync(entry, 'utf8'), hmlGridClasses)
process.stdout.write(JSON.stringify(table, null, 2) + '\n')
for (const d of dropped) process.stderr.write(`dropped ${d.candidate}: ${d.declaration}\n`)
