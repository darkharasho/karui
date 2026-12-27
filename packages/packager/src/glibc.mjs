// Which glibc a Linux file needs, from its ELF version table (.gnu.version_r).
import { closeSync, openSync, readFileSync, readSync } from 'node:fs'

const SHT_GNU_VERNEED = 0x6ffffffe

/** Orders dotted versions by number: 2.4 before 2.17. */
export function compareVersions(a, b) {
  const [x, y] = [a, b].map((version) => version.split('.').map(Number))
  for (let i = 0; i < Math.max(x.length, y.length); i++) {
    const difference = (x[i] ?? 0) - (y[i] ?? 0)
    if (difference) return difference
  }
  return 0
}

export function isElf(file) {
  const magic = Buffer.alloc(4)
  const fd = openSync(file)
  try {
    readSync(fd, magic, 0, 4, 0)
  } finally {
    closeSync(fd)
  }
  return magic.toString('latin1') === '\x7fELF'
}

/** The newest glibc version whose symbols `file` needs ('2.35'), or null if it needs none. */
export function maxGlibc(file) {
  const elf = readFileSync(file)
  // 64-bit, little-endian.
  if (elf.toString('latin1', 0, 6) !== '\x7fELF\x02\x01') throw new Error(`${file} is not a 64-bit ELF file`)
  const sectionsAt = Number(elf.readBigUInt64LE(0x28))
  const sectionSize = elf.readUInt16LE(0x3a)
  const section = (index) => {
    const at = sectionsAt + index * sectionSize
    return {
      type: elf.readUInt32LE(at + 4),
      offset: Number(elf.readBigUInt64LE(at + 0x18)),
      link: elf.readUInt32LE(at + 0x28)
    }
  }
  const sections = Array.from({ length: elf.readUInt16LE(0x3c) }, (_, index) => section(index))
  const versions = []
  for (const table of sections.filter(({ type }) => type === SHT_GNU_VERNEED)) {
    const strings = sections[table.link].offset
    // One Verneed per library, each with a chain of Vernaux, one per version.
    for (let need = table.offset, next = -1; next !== 0; need += next) {
      for (let aux = need + elf.readUInt32LE(need + 8), nextAux = -1; nextAux !== 0; aux += nextAux) {
        const name = strings + elf.readUInt32LE(aux + 8)
        const version = /^GLIBC_([\d.]+)$/.exec(elf.toString('latin1', name, elf.indexOf(0, name)))
        if (version) versions.push(version[1])
        nextAux = elf.readUInt32LE(aux + 12)
      }
      next = elf.readUInt32LE(need + 12)
    }
  }
  return versions.sort(compareVersions).at(-1) ?? null
}
