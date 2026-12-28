import { writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { describe, expect, it } from 'vitest'
import { importedDlls } from '../src/pe.mjs'
import { stubExe, tempDir } from './fixture-app.mjs'

function program(content) {
  const file = join(tempDir('pe'), 'program.exe')
  writeFileSync(file, content)
  return file
}

describe('importedDlls', () => {
  it('lists the libraries a program needs', () => {
    expect(importedDlls(program(stubExe(['VCRUNTIME140.dll', 'KERNEL32.dll'])))).toEqual(['VCRUNTIME140.dll', 'KERNEL32.dll'])
    expect(importedDlls(program(stubExe()))).toEqual([])
  })

  it('refuses another kind of file', () => {
    expect(() => importedDlls(program(Buffer.alloc(0x100)))).toThrow(/program\.exe is not a Windows program/)
  })

  it.runIf(process.platform === 'win32')('reads a real one', () => {
    expect(importedDlls(process.execPath).map((name) => name.toLowerCase())).toContain('kernel32.dll')
  })
})
