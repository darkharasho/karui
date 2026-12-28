// Folders by their one real name. Another one, a link's or on Windows a short one (RUNNER~1, as in
// TEMP on GitHub's machines), makes a build tool that finds the real one by itself see two folders.
import { mkdtempSync, realpathSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { basename, dirname, join, resolve } from 'node:path'

/** The real path of `path`, whose last parts need not exist. */
export function realPath(path) {
  const full = resolve(path)
  try {
    // Not realpathSync itself, which leaves short names as they are.
    return realpathSync.native(full)
  } catch {
    const parent = dirname(full)
    return parent === full ? full : join(realPath(parent), basename(full))
  }
}

/** A new temporary folder. */
export const workFolder = () => realPath(mkdtempSync(join(tmpdir(), 'karui-pack-')))
