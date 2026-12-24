// Colours that stay live at run time. A colour that references an app `@theme` token
// (`var(--color-ember)`) compiles to a var form the host resolves against the page's CSS
// variables (`documentElement.style.setProperty`), so a token the page changes restyles
// everything that uses it. A `color-mix()` with such an input compiles to a mix form. Colours
// that are constant at build time stay baked as [r,g,b,a].

import {
  mixShare,
  mixSpace,
  parseColor,
  splitTop,
  toHex,
  UnsupportedValue,
  type MixSpace,
  type Rgba
} from './color.ts'
import { closeParen, lookupVar, resolveVars, round4, type ThemeLookup } from './cssValue.ts'

/** The token's value, or `fallback` (the build-time value, `#rrggbbaa`), times `alpha`. */
export interface VarColor {
  var: string
  fallback: string
  alpha?: number
}
/** `color-mix(in <space>, a <share>%, b)`; share is a percentage of the first colour (0-100). */
export interface MixColor {
  mix: [ColorJson, ColorJson, number]
  space: MixSpace
}
export type ColorJson = Rgba | VarColor | MixColor

export interface ColorScope {
  /** Variable lookup (the rule's own custom properties, then the theme). */
  theme: ThemeLookup
  /** Whether a variable is an app `@theme` token, which the page may change at run time. */
  live: (name: string) => boolean
}

const isRgba = (c: ColorJson | 'current'): c is Rgba => Array.isArray(c)
const isVar = (c: ColorJson | 'current'): c is VarColor => typeof c === 'object' && !Array.isArray(c) && 'var' in c

/** `var(...)` covering all of `s`: [name, fallback]; null otherwise. */
function wholeVar(s: string): [string, string | undefined] | null {
  if (!s.startsWith('var(') || closeParen(s, 3) !== s.length - 1) return null
  const inner = s.slice(4, -1)
  const comma = inner.indexOf(',')
  const name = (comma < 0 ? inner : inner.slice(0, comma)).trim()
  return [name, comma < 0 ? undefined : inner.slice(comma + 1).trim()]
}

/** A `color-mix()` argument, `<colour> [<p>%]` (the percentage may be a variable). */
function mixArg(part: string, scope: ColorScope): { color: ColorJson | 'current'; pct: number | null } {
  const toks = splitTop(part, ' ')
  let pct: number | null = null
  if (toks.length > 1) {
    const last = resolveVars(toks[toks.length - 1], scope.theme).trim()
    if (/^-?[\d.]+%$/.test(last)) {
      pct = parseFloat(last)
      toks.pop()
    }
  }
  return { color: liveColor(toks.join(' '), scope), pct }
}

/** Compiles a CSS colour (before var() resolution). `'current'` is currentcolor. */
export function liveColor(raw: string, scope: ColorScope): ColorJson | 'current' {
  const s = raw.trim()
  const v = wholeVar(s)
  if (v) {
    const [name, fallback] = v
    const found = lookupVar(name, scope.theme)
    if (found !== undefined && scope.live(name)) {
      const base = liveColor(found, scope)
      if (!isRgba(base)) throw new UnsupportedValue(`theme token ${name} is not a constant colour`)
      return { var: name, fallback: toHex(base) }
    }
    if (found !== undefined) return liveColor(found, scope)
    if (fallback !== undefined) return liveColor(fallback, scope)
    throw new UnsupportedValue(`unresolved ${name}`)
  }
  if (/^color-mix\(/i.test(s) && closeParen(s, 9) === s.length - 1) {
    const parts = splitTop(s.slice(10, -1), ',')
    if (parts.length !== 3 || !/^in\s/i.test(parts[0])) throw new UnsupportedValue(`unsupported ${s}`)
    const a = mixArg(parts[1], scope)
    const b = mixArg(parts[2], scope)
    const constant = (c: ColorJson | 'current'): boolean => c === 'current' || isRgba(c)
    if (!constant(a.color) || !constant(b.color)) {
      if (a.color === 'current' || b.color === 'current') throw new UnsupportedValue(`color-mix with currentcolor: ${s}`)
      const share = mixShare(a.pct, b.pct)
      // Mixing with a transparent colour only scales the other's alpha (premultiplied, any space).
      const clear = (c: ColorJson): boolean => isRgba(c) && c[3] === 0
      const scaled = (c: VarColor, pct: number): VarColor => {
        const alpha = round4((c.alpha ?? 1) * (pct / 100))
        return alpha === 1 ? { var: c.var, fallback: c.fallback } : { var: c.var, fallback: c.fallback, alpha }
      }
      if (isVar(a.color) && clear(b.color)) return scaled(a.color, share)
      if (isVar(b.color) && clear(a.color)) return scaled(b.color, 100 - share)
      return { mix: [a.color, b.color, round4(share)], space: mixSpace(parts[0]) }
    }
  }
  return parseColor(resolveVars(s, scope.theme))
}

/** The names of the custom properties declared in the stylesheet's `@theme` blocks. */
export function themeTokens(blocks: { prelude: string; children?: { prelude: string; children?: unknown }[] }[]): Set<string> {
  const out = new Set<string>()
  for (const b of blocks) {
    if (!b.children || !/^@theme\b/.test(b.prelude)) continue
    // `@theme inline` tokens are inlined by Tailwind: nothing references them at run time.
    if (/\binline\b/.test(b.prelude)) continue
    for (const item of b.children) {
      const m = !item.children && item.prelude.match(/^(--[\w-]+)\s*:/)
      if (m) out.add(m[1])
    }
  }
  return out
}
