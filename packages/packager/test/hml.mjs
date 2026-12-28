import { it } from 'vitest'

/** A checkout of HML with its node_modules. */
export const HML_DIR = process.env.HML_DIR

/**
 * `it` for a test that needs HML, and `platform` if it is given. It is skipped on another platform, and
 * without HML_DIR, where KARUI_REQUIRE_HML=1 makes it fail instead.
 */
export function hmlIt(platform) {
  if (platform && process.platform !== platform) return it.skip
  if (!HML_DIR && process.env.KARUI_REQUIRE_HML === '1') {
    return (name) => it(name, () => { throw new Error('needs HML_DIR (KARUI_REQUIRE_HML=1)') })
  }
  return it.skipIf(!HML_DIR)
}
