// CSS colours to KarUI's `Rgba` ([r,g,b,a], sRGB, 0-1). Supports what Tailwind's output needs:
// hex, rgb()/rgba(), oklch(), color-mix(in srgb|oklab, A p%, B), transparent, currentcolor.

export type Rgba = [number, number, number, number]
/** `currentcolor` has no value of its own; callers omit the field. */
export type ColorResult = Rgba | 'current'

export class UnsupportedValue extends Error {}

const NAMED: Record<string, Rgba> = {
  transparent: [0, 0, 0, 0],
  white: [1, 1, 1, 1],
  black: [0, 0, 0, 1]
}

const round = (n: number): number => Math.round(n * 10000) / 10000
const clamp01 = (n: number): number => Math.min(1, Math.max(0, n))

/** Splits `s` at top-level (outside parentheses and quotes) occurrences of `sep`. */
export function splitTop(s: string, sep: ',' | ' '): string[] {
  const out: string[] = []
  let depth = 0
  let quote = ''
  let cur = ''
  for (const ch of s) {
    if (quote) {
      if (ch === quote) quote = ''
      cur += ch
    } else if (ch === '"' || ch === "'") {
      quote = ch
      cur += ch
    } else if (ch === '(' || ch === '[') {
      depth++
      cur += ch
    } else if (ch === ')' || ch === ']') {
      depth--
      cur += ch
    } else if (depth === 0 && (sep === ',' ? ch === ',' : /\s/.test(ch))) {
      out.push(cur)
      cur = ''
    } else {
      cur += ch
    }
  }
  out.push(cur)
  return out.map((p) => p.trim()).filter((p, i, a) => sep === ',' || p !== '' || a.length === 1)
}

function funcArgs(s: string, name: RegExp): string | null {
  const m = s.match(new RegExp(`^(?:${name.source})\\((.*)\\)$`, 'is'))
  return m ? m[m.length - 1] : null
}

/** One channel or alpha: a number, or a percentage of `full`. */
function channel(tok: string, full: number): number {
  if (tok.endsWith('%')) return (parseFloat(tok) / 100) * full
  const n = parseFloat(tok)
  if (Number.isNaN(n)) throw new UnsupportedValue(`bad colour component ${tok}`)
  return n
}

function parseHex(s: string): Rgba {
  let h = s.slice(1)
  if (!/^[0-9a-f]+$/i.test(h) || ![3, 4, 6, 8].includes(h.length)) {
    throw new UnsupportedValue(`bad hex colour ${s}`)
  }
  if (h.length <= 4) h = [...h].map((c) => c + c).join('')
  const byte = (i: number): number => parseInt(h.slice(i, i + 2), 16) / 255
  return [byte(0), byte(2), byte(4), h.length === 8 ? byte(6) : 1].map(round) as Rgba
}

function parseRgb(args: string): Rgba {
  const parts = args.split(/[\s,/]+/).filter(Boolean)
  if (parts.length < 3 || parts.length > 4) throw new UnsupportedValue(`bad rgb() ${args}`)
  const rgb = parts.slice(0, 3).map((p) => clamp01(channel(p, 255) / 255))
  const a = parts[3] === undefined ? 1 : clamp01(channel(parts[3], 1))
  return [...rgb, a].map(round) as Rgba
}

const gamma = (x: number): number =>
  x <= 0.0031308 ? 12.92 * x : 1.055 * Math.pow(x, 1 / 2.4) - 0.055

function parseOklch(args: string): Rgba {
  const parts = args.split(/[\s/]+/).filter(Boolean)
  if (parts.length < 3 || parts.length > 4) throw new UnsupportedValue(`bad oklch() ${args}`)
  const L = parts[0].endsWith('%') ? parseFloat(parts[0]) / 100 : parseFloat(parts[0])
  const C = parts[1].endsWith('%') ? (parseFloat(parts[1]) / 100) * 0.4 : parseFloat(parts[1])
  const hue = parts[2] === 'none' ? 0 : parseFloat(parts[2].replace(/deg$/, ''))
  if ([L, C, hue].some(Number.isNaN)) throw new UnsupportedValue(`bad oklch() ${args}`)
  const h = (hue * Math.PI) / 180
  const a = C * Math.cos(h)
  const b = C * Math.sin(h)
  const l = (L + 0.3963377774 * a + 0.2158037573 * b) ** 3
  const m = (L - 0.1055613458 * a - 0.0638541728 * b) ** 3
  const s = (L - 0.0894841775 * a - 1.291485548 * b) ** 3
  const lin = [
    4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
    -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
    -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s
  ]
  const alpha = parts[3] === undefined ? 1 : clamp01(channel(parts[3], 1))
  return [...lin.map((v) => clamp01(gamma(v))), alpha].map(round) as Rgba
}

/** A `color-mix()` argument: `<colour> [<p>%]`. */
export function mixStop(s: string): { color: string; pct: number | null } {
  const m = s.match(/^(.*?)(?:\s+(-?[\d.]+)%)?$/s)
  return { color: m![1].trim(), pct: m![2] === undefined ? null : parseFloat(m![2]) }
}

/** The share of the first colour (0-100) from the two optional percentages (CSS Color 5). */
export function mixShare(p1: number | null, p2: number | null): number {
  if (p1 !== null && p2 !== null) {
    if (Math.abs(p1 + p2 - 100) > 1e-6) throw new UnsupportedValue('color-mix percentages must add up to 100%')
    return p1
  }
  if (p1 !== null) return p1
  if (p2 !== null) return 100 - p2
  return 50
}

export type MixSpace = 'srgb' | 'oklab'

/** `in srgb` / `in oklab` (the only interpolation spaces drawn). */
export function mixSpace(prelude: string): MixSpace {
  const m = prelude.trim().match(/^in\s+(srgb|oklab)$/i)
  if (!m) throw new UnsupportedValue(`unsupported color-mix space: ${prelude}`)
  return m[1].toLowerCase() as MixSpace
}

const linear = (x: number): number => (x <= 0.04045 ? x / 12.92 : Math.pow((x + 0.055) / 1.055, 2.4))

function toOklab([r, g, b]: Rgba): [number, number, number] {
  const [lr, lg, lb] = [r, g, b].map(linear)
  const l = Math.cbrt(0.4122214708 * lr + 0.5363325363 * lg + 0.0514459929 * lb)
  const m = Math.cbrt(0.2119034982 * lr + 0.6806995451 * lg + 0.1073969566 * lb)
  const s = Math.cbrt(0.0883024619 * lr + 0.2817188376 * lg + 0.6299787005 * lb)
  return [
    0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s,
    1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s,
    0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s
  ]
}

function fromOklab([L, a, b]: [number, number, number]): [number, number, number] {
  const l = (L + 0.3963377774 * a + 0.2158037573 * b) ** 3
  const m = (L - 0.1055613458 * a - 0.0638541728 * b) ** 3
  const s = (L - 0.0894841775 * a - 1.291485548 * b) ** 3
  return [
    4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
    -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
    -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s
  ].map((v) => clamp01(gamma(v))) as [number, number, number]
}

/** `color-mix(in <space>, a <share>%, b)` with premultiplied alpha, as CSS Color 5 mixes. Mirrored
 * by karui-tree's `color::mix` for mixes resolved at styling time. */
export function mixColors(a: Rgba, b: Rgba, share: number, space: MixSpace): Rgba {
  const p = share / 100
  const alpha = a[3] * p + b[3] * (1 - p)
  if (alpha <= 0) return [0, 0, 0, 0]
  const [ca, cb] = space === 'oklab' ? [toOklab(a), toOklab(b)] : [a.slice(0, 3), b.slice(0, 3)]
  const c = [0, 1, 2].map((i) => (ca[i] * a[3] * p + cb[i] * b[3] * (1 - p)) / alpha) as [number, number, number]
  const rgb = space === 'oklab' ? fromOklab(c) : c.map(clamp01)
  return [...rgb, clamp01(alpha)].map(round) as Rgba
}

/** `#rrggbbaa`, lowercase. */
export function toHex(c: Rgba): string {
  return '#' + c.map((v) => Math.round(clamp01(v) * 255).toString(16).padStart(2, '0')).join('')
}

/** `color-mix(in <space>, A [p%], B [q%])` of two constant colours. */
function parseColorMix(args: string): ColorResult {
  const parts = splitTop(args, ',')
  if (parts.length !== 3 || !/^in\s/i.test(parts[0])) throw new UnsupportedValue(`unsupported color-mix(${args})`)
  const first = mixStop(parts[1])
  const second = mixStop(parts[2])
  const share = mixShare(first.pct, second.pct)
  const a = parseColor(first.color)
  const b = parseColor(second.color)
  if (b !== 'current' && b[3] === 0 && second.color.toLowerCase() === 'transparent') {
    // Mixing with transparent only scales the alpha (in any space).
    if (a === 'current') return 'current'
    return [a[0], a[1], a[2], round(a[3] * (share / 100))]
  }
  if (a === 'current' || b === 'current') throw new UnsupportedValue(`color-mix with currentcolor: ${args}`)
  return mixColors(a, b, share, mixSpace(parts[0]))
}

/** Parses a fully var()-resolved CSS colour. Throws `UnsupportedValue` for anything else. */
export function parseColor(input: string): ColorResult {
  const s = input.trim()
  const lower = s.toLowerCase()
  if (lower === 'currentcolor') return 'current'
  if (NAMED[lower]) return [...NAMED[lower]] as Rgba
  if (s.startsWith('#')) return parseHex(s)
  const rgb = funcArgs(s, /rgba?/)
  if (rgb !== null) return parseRgb(rgb)
  const ok = funcArgs(s, /oklch/)
  if (ok !== null) return parseOklch(ok)
  const mix = funcArgs(s, /color-mix/)
  if (mix !== null) return parseColorMix(mix)
  throw new UnsupportedValue(`unsupported colour ${s}`)
}
