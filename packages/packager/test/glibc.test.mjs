import { join } from 'node:path'
import { describe, expect, it } from 'vitest'
import { compareVersions, maxGlibc } from '../src/glibc.mjs'
import { stubElf, tempDir, write } from './fixture-app.mjs'

describe('maxGlibc', () => {
  // The fixture needs GLIBC_2.9 as well, which is the older one although it sorts last as text.
  it('reads the newest glibc symbol a file needs', () => {
    expect(maxGlibc(stubElf)).toBe('2.17')
  })

  it('refuses a file that is not ELF', () => {
    const file = join(tempDir('text'), 'karui')
    write(file, '#!/bin/sh\n')
    expect(() => maxGlibc(file)).toThrow(/not a 64-bit ELF file/)
  })

  it('orders versions by number', () => {
    expect(['2.35', '2.4', '2.17', '2.4.1'].sort(compareVersions)).toEqual(['2.4', '2.4.1', '2.17', '2.35'])
  })
})
