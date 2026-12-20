// CSS colours to KarUI's `Rgba` ([r,g,b,a], sRGB, 0-1). Supports what Tailwind's output needs:
// hex, rgb()/rgba(), oklch(), color-mix(in <space>, C p%, transparent), transparent, currentcolor.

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

/** `color-mix(in oklab, C p%, transparent)`: C with its alpha scaled by p. */
function parseColorMix(args: string): ColorResult {
  const parts = splitTop(args, ',')
  if (parts.length !== 3 || !/^in\s/i.test(parts[0])) {
    throw new UnsupportedValue(`unsupported color-mix(${args})`)
  }
  const stop = (s: string): { color: string; pct: number | null } => {
    const m = s.match(/^(.*?)(?:\s+(-?[\d.]+)%)?$/s)
    return { color: m![1].trim(), pct: m![2] === undefined ? null : parseFloat(m![2]) }
  }
  const first = stop(parts[1])
  const second = stop(parts[2])
  if (second.color.toLowerCase() !== 'transparent') {
    throw new UnsupportedValue(`color-mix only supports mixing with transparent: ${args}`)
  }
  const pct = first.pct ?? (second.pct === null ? 50 : 100 - second.pct)
  const base = parseColor(first.color)
  if (base === 'current') return 'current'
  return [base[0], base[1], base[2], round(base[3] * (pct / 100))]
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
