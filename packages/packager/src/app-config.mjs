// What the packager knows about an app: its package.json and its electron-builder.yml.
import { existsSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { load } from 'js-yaml'

/**
 * Reads the app whose sources are in `dir`. `version` replaces package.json's.
 *
 * `builder` can hold the name on the signing certificate (`publisherName`): never print it.
 */
export function readAppConfig(dir, { version } = {}) {
  const pkg = JSON.parse(readFileSync(join(dir, 'package.json'), 'utf8'))
  const file = join(dir, 'electron-builder.yml')
  if (!existsSync(file)) throw new Error(`${dir} has no electron-builder.yml`)
  return { dir, pkg, builder: load(readFileSync(file, 'utf8')), version: version ?? pkg.version }
}

/** The name users see, as electron-builder resolves it for shortcuts and the desktop entry. */
export function productName({ builder, pkg }) {
  return builder.productName ?? pkg.productName ?? pkg.name
}

/** The app's executable without its extension, named as electron-builder names it. */
export function executableName({ builder, pkg }, platform) {
  return builder[platform === 'win' ? 'win' : 'linux']?.executableName ?? builder.executableName ?? pkg.name.toLowerCase()
}
