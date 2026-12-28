// Gives the host's programs the app's icon, name and version, which electron-builder does for its
// own builds but not for a folder it is handed. As electron-builder 26.15 does, with the same library.
import { readFileSync, writeFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { basename, join } from 'node:path'

const EN_US = { lang: 1033, codepage: 1200 }

/** The resedit of the electron-builder installed in `appDir`. */
export function loadResedit(appDir) {
  const electronBuilder = createRequire(join(appDir, 'node_modules/app-builder-lib/package.json'))
  return electronBuilder('resedit')
}

/** Changes `exe` in place. Do it before signing: it would break the signature. */
export function brandExe({ exe, icon, version, productName, companyName, resedit }) {
  const { NtExecutable, NtExecutableResource, Resource, Data } = resedit
  const program = NtExecutable.from(readFileSync(exe))
  const resources = NtExecutableResource.from(program)
  const info = Resource.VersionInfo.fromEntries(resources.entries)[0] ?? Resource.VersionInfo.createEmpty()
  // Windows' own form has four numbers and no `-beta.1`.
  const numbers = `${version.split(/[-+]/)[0]}.0`
  info.setFileVersion(numbers)
  info.setProductVersion(numbers)
  // After those two, which set strings of their own.
  info.setStringValues(EN_US, {
    ProductName: productName,
    FileDescription: productName,
    CompanyName: companyName,
    LegalCopyright: `Copyright \u00a9 ${new Date().getFullYear()} ${companyName}`,
    InternalName: basename(exe, '.exe'),
    OriginalFilename: '',
    FileVersion: version,
    ProductVersion: numbers
  })
  info.outputToResourceEntries(resources.entries)
  const pictures = Data.IconFile.from(readFileSync(icon)).icons.map(({ data }) => data)
  Resource.IconGroupEntry.replaceIconsForResource(resources.entries, 1, EN_US.lang, pictures)
  resources.outputResource(program)
  writeFileSync(exe, Buffer.from(program.generate()))
}
