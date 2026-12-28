// Which libraries a Windows program needs, from its import table.
import { readFileSync } from 'node:fs'
import { basename } from 'node:path'

/** The names of the DLLs that `file` can't start without, as it spells them. */
export function importedDlls(file) {
  const pe = readFileSync(file)
  const header = pe.length > 0x40 ? pe.readUInt32LE(0x3c) : 0
  if (pe.toString('latin1', 0, 2) !== 'MZ' || pe.toString('latin1', header, header + 4) !== 'PE\0\0') {
    throw new Error(`${basename(file)} is not a Windows program`)
  }
  const optional = header + 24
  const is64Bit = pe.readUInt16LE(optional) === 0x20b
  const imports = pe.readUInt32LE(optional + (is64Bit ? 120 : 104))
  if (!imports) return []
  const sections = Array.from({ length: pe.readUInt16LE(header + 6) }, (_, i) => {
    const at = optional + pe.readUInt16LE(header + 20) + i * 40
    return { address: pe.readUInt32LE(at + 12), size: pe.readUInt32LE(at + 16), offset: pe.readUInt32LE(at + 20) }
  })
  const offsetOf = (address) => {
    const section = sections.find((s) => address >= s.address && address < s.address + s.size)
    if (!section) throw new Error(`${basename(file)} has a broken import table`)
    return address - section.address + section.offset
  }
  const names = []
  // One entry per library, up to an empty one.
  for (let entry = offsetOf(imports); pe.readUInt32LE(entry + 12); entry += 20) {
    const name = offsetOf(pe.readUInt32LE(entry + 12))
    names.push(pe.toString('latin1', name, pe.indexOf(0, name)))
  }
  return names
}
