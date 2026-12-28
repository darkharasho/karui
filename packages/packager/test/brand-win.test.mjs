import { mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { describe, expect, it } from 'vitest'
import { brandExe, loadResedit } from '../src/brand-win.mjs'
import { powershell, signFiles } from '../src/sign-win.mjs'
import { tempDir } from './fixture-app.mjs'

const HML_DIR = process.env.HML_DIR

describe('brandExe', () => {
  it('gives a program the app\'s icon, name and version', () => {
    if (!HML_DIR) {
      if (process.env.KARUI_REQUIRE_HML === '1') throw new Error('needs HML_DIR (KARUI_REQUIRE_HML=1)')
      console.log('SKIPPED: HML_DIR not set')
      return
    }
    const resedit = loadResedit(HML_DIR)
    const { NtExecutable, NtExecutableResource, Resource, Data } = resedit
    const exe = join(tempDir('exe'), 'hml.exe')
    const icon = join(HML_DIR, 'build/icon.ico')
    writeFileSync(exe, Buffer.from(NtExecutable.createEmpty(false, false).generate()))

    brandExe({ exe, icon, version: '1.13.0', productName: 'HML', companyName: 'darkharasho', resedit })

    const { entries } = NtExecutableResource.from(NtExecutable.from(readFileSync(exe)))
    const [version] = Resource.VersionInfo.fromEntries(entries)
    expect(version.getStringValues({ lang: 1033, codepage: 1200 })).toEqual({
      ProductName: 'HML',
      FileDescription: 'HML',
      CompanyName: 'darkharasho',
      LegalCopyright: `Copyright \u00a9 ${new Date().getFullYear()} darkharasho`,
      InternalName: 'hml',
      OriginalFilename: '',
      FileVersion: '1.13.0',
      ProductVersion: '1.13.0.0'
    })
    const { fileVersionMS, fileVersionLS } = version.fixedInfo
    expect([fileVersionMS >>> 16, fileVersionMS & 0xffff, fileVersionLS >>> 16, fileVersionLS & 0xffff]).toEqual([1, 13, 0, 0])
    const groups = Resource.IconGroupEntry.fromEntries(entries)
    expect(groups).toHaveLength(1)
    const pictures = Data.IconFile.from(readFileSync(icon)).icons.map(({ data }) => Buffer.from(data.isIcon() ? data.generate() : data.bin))
    const branded = groups[0].getIconItemsFromEntries(entries).map((data) => Buffer.from(data.isIcon() ? data.generate() : data.bin))
    expect(branded).toEqual(pictures)
  })
})

/** Stands in for PowerShell: it signs nothing, and each file has the status `statuses` gives it. */
const stand = (statuses, { status = 0, output = '' } = {}) => {
  const jobs = []
  const run = (script, job) => {
    jobs.push({ script, job })
    if (script.includes('Get-AuthenticodeSignature')) return { status: 0, output: job.files.map((file) => statuses[file]).join('\r\n') + '\r\n' }
    return { status, output }
  }
  return { run, jobs }
}
const azure = {
  publisherName: 'Some Person',
  endpoint: 'https://example.net/',
  codeSigningAccountName: 'account',
  certificateProfileName: 'profile'
}

describe('signFiles', () => {
  it('signs with Azure and a pinned module', () => {
    const { run, jobs } = stand({ 'a.exe': 'Valid', 'b.exe': 'Valid' })
    signFiles(['a.exe', 'b.exe'], azure, run)
    expect(jobs[0].script).toMatch(/-RequiredVersion \$version/)
    expect(jobs[0].job).toEqual({
      files: ['a.exe', 'b.exe'],
      options: {
        Endpoint: 'https://example.net/',
        CodeSigningAccountName: 'account',
        CertificateProfileName: 'profile',
        TimestampRfc3161: 'http://timestamp.acs.microsoft.com',
        TimestampDigest: 'SHA256',
        FileDigest: 'SHA256'
      }
    })
  })

  it('fails with only the names and statuses of files that are not signed', () => {
    const { run } = stand({ '/secret folder/a.exe': 'Valid', '/secret folder/b.exe': 'NotSigned', '/secret folder/c.exe': 'HashMismatch' })
    const files = ['a', 'b', 'c'].map((name) => `/secret folder/${name}.exe`)
    expect(() => signFiles(files, azure, run)).toThrow(/^not signed: b\.exe \(NotSigned\), c\.exe \(HashMismatch\)$/)
  })

  it('fails when signing did, even if every file has a signature', () => {
    const { run } = stand({ 'a.exe': 'Valid' }, { status: 1, output: 'Status: 403' })
    expect(() => signFiles(['a.exe'], azure, run)).toThrow(/^signing failed \(1\)\nStatus: 403$/)
  })

  it('says which error it was, and nothing of what names the certificate', () => {
    const output = 'Issued to: Some Person\r\nCN=Some Person, C=US\r\nStatus: 403 (Forbidden)\r\nError: SignerSign() failed 0x80070005 for Some Person'
    const run = (script) => (script.includes('Get-AuthenticodeSignature') ? { status: 1, output: '' } : { status: 1, output })
    expect(() => signFiles(['a.exe'], azure, run)).toThrow(/^signing failed \(1\)\nStatus: 403\nForbidden\n0x80070005$/)
  })

  it.runIf(process.platform === 'win32')('asks Windows about each file', () => {
    const run = (script, job) => (script.includes('Get-AuthenticodeSignature') ? powershell(script, job) : { status: 0, output: '' })
    const dir = join(tempDir('signed'), "It's \u00e9")
    mkdirSync(dir)
    const unsigned = join(dir, 'unsigned.exe')
    writeFileSync(unsigned, 'MZ')
    const ntdll = join(process.env.SystemRoot, 'System32', 'ntdll.dll')
    expect(() => signFiles([ntdll], azure, run)).not.toThrow()
    expect(() => signFiles([ntdll, unsigned], azure, run)).toThrow(/^not signed: unsigned\.exe \((NotSigned|UnknownError)\)$/)
  })
})
