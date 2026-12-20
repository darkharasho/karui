// CSS value helpers: var() resolution through the theme, calc() over px/rem/%/unitless, and a
// small block parser for CSS text. Everything unsupported throws `UnsupportedValue`.

import { splitTop, UnsupportedValue } from './color.ts'

export { splitTop, UnsupportedValue }

export const REM_PX = 16

/** Tailwind's own initial values for variables a candidate can reference without declaring. */
const TAILWIND_DEFAULTS: Record<string, string> = {
  '--spacing': '0.25rem',
  '--tw-ring-offset-width': '0px'
}

export type ThemeLookup = (name: string) => string | undefined

/** Index of the `)` matching the `(` at `open`. */
function closeParen(s: string, open: number): number {
  let depth = 0
  for (let i = open; i < s.length; i++) {
    if (s[i] === '(') depth++
    else if (s[i] === ')' && --depth === 0) return i
  }
  throw new UnsupportedValue(`unbalanced parentheses in ${s}`)
}

/**
 * Replaces every `var(--x, fallback)`: the theme value first, then Tailwind's defaults, then the
 * fallback (which may be empty). An unknown variable without fallback is unsupported.
 */
export function resolveVars(value: string, theme: ThemeLookup, depth = 0): string {
  if (depth > 16) throw new UnsupportedValue(`var() cycle in ${value}`)
  let out = ''
  let i = 0
  while (i < value.length) {
    const at = value.indexOf('var(', i)
    if (at < 0 || (at > 0 && /[\w-]/.test(value[at - 1]))) {
      const next = at < 0 ? value.length : at + 4
      out += value.slice(i, next)
      i = next
      continue
    }
    out += value.slice(i, at)
    const end = closeParen(value, at + 3)
    const inner = value.slice(at + 4, end)
    const comma = inner.indexOf(',')
    const name = (comma < 0 ? inner : inner.slice(0, comma)).trim()
    const fallback = comma < 0 ? undefined : inner.slice(comma + 1).trim()
    const found = theme(name) ?? TAILWIND_DEFAULTS[name]
    if (found !== undefined) out += resolveVars(found, theme, depth + 1)
    else if (fallback !== undefined) out += resolveVars(fallback, theme, depth + 1)
    else throw new UnsupportedValue(`unresolved ${name}`)
    i = end + 1
  }
  return out
}

/** A computed length: px, a percentage, or a unitless number. */
export interface Qty {
  n: number
  unit: 'px' | '%' | ''
}

const NUM = /^[+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?/i

function tokenize(s: string): string[] {
  const toks: string[] = []
  let i = 0
  while (i < s.length) {
    const ch = s[i]
    if (/\s/.test(ch)) {
      i++
      continue
    }
    if ('()*/'.includes(ch)) {
      toks.push(ch)
      i++
      continue
    }
    const prev = toks[toks.length - 1]
    const signable = prev === undefined || '(+-*/'.includes(prev)
    const num = (signable || (ch !== '+' && ch !== '-')) && s.slice(i).match(NUM)
    if (num) {
      let end = i + num[0].length
      const unit = s.slice(end).match(/^(?:[a-z]+|%)/i)
      if (unit) end += unit[0].length
      toks.push(s.slice(i, end))
      i = end
      continue
    }
    if (ch === '+' || ch === '-') {
      toks.push(ch)
      i++
      continue
    }
    const word = s.slice(i).match(/^[a-z-]+/i)
    if (!word) throw new UnsupportedValue(`cannot parse ${s}`)
    toks.push(word[0])
    i += word[0].length
  }
  return toks
}

function atom(tok: string): Qty {
  if (tok === 'infinity') return { n: Infinity, unit: '' }
  const m = tok.match(/^([+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?)([a-z]*|%)$/i)
  if (!m) throw new UnsupportedValue(`not a length: ${tok}`)
  const n = parseFloat(m[1])
  switch (m[2].toLowerCase()) {
    case '':
      return { n, unit: '' }
    case 'px':
      return { n, unit: 'px' }
    case 'rem':
      return { n: n * REM_PX, unit: 'px' }
    case '%':
      return { n, unit: '%' }
    default:
      throw new UnsupportedValue(`unsupported unit in ${tok}`)
  }
}

/** Evaluates a length expression: numbers with px/rem/%, `calc()`, + - * / and parentheses. */
export function evalLength(expr: string): Qty {
  const toks = tokenize(expr)
  let pos = 0
  const peek = (): string | undefined => toks[pos]
  const sum = (): Qty => {
    let acc = product()
    while (peek() === '+' || peek() === '-') {
      const op = toks[pos++]
      const rhs = product()
      if (acc.unit !== rhs.unit) throw new UnsupportedValue(`mixed units in ${expr}`)
      acc = { n: op === '+' ? acc.n + rhs.n : acc.n - rhs.n, unit: acc.unit }
    }
    return acc
  }
  const product = (): Qty => {
    let acc = primary()
    while (peek() === '*' || peek() === '/') {
      const op = toks[pos++]
      const rhs = primary()
      if (op === '*') {
        if (acc.unit !== '' && rhs.unit !== '') throw new UnsupportedValue(`px*px in ${expr}`)
        acc = { n: acc.n * rhs.n, unit: acc.unit || rhs.unit }
      } else {
        if (rhs.unit !== '') throw new UnsupportedValue(`dividing by a length in ${expr}`)
        acc = { n: acc.n / rhs.n, unit: acc.unit }
      }
    }
    return acc
  }
  const primary = (): Qty => {
    const tok = toks[pos++]
    if (tok === undefined) throw new UnsupportedValue(`unexpected end of ${expr}`)
    if (tok === 'calc' && peek() === '(') return primary()
    if (tok === '(') {
      const inner = sum()
      if (toks[pos++] !== ')') throw new UnsupportedValue(`missing ) in ${expr}`)
      return inner
    }
    return atom(tok)
  }
  const result = sum()
  if (pos !== toks.length) throw new UnsupportedValue(`trailing tokens in ${expr}`)
  return result
}

export const round4 = (n: number): number => Math.round(n * 10000) / 10000

/** A pixel count (`rem` = 16px); a bare `0` is allowed. */
export function toPx(expr: string): number {
  const q = evalLength(expr)
  if (q.unit === 'px' || (q.unit === '' && q.n === 0)) return round4(q.n)
  throw new UnsupportedValue(`not a pixel length: ${expr}`)
}

export function toNumber(expr: string): number {
  const q = evalLength(expr)
  if (q.unit === '') return round4(q.n)
  if (q.unit === '%') return round4(q.n / 100)
  throw new UnsupportedValue(`not a number: ${expr}`)
}

/** `Len` JSON: `{"px":n}`, `{"pct":n}` or `"auto"`. */
export function toLen(expr: string): { px: number } | { pct: number } | 'auto' {
  if (expr.trim().toLowerCase() === 'auto') return 'auto'
  const q = evalLength(expr)
  if (q.unit === '%') return { pct: round4(q.n) }
  if (q.unit === 'px' || (q.unit === '' && q.n === 0)) return { px: round4(q.n) }
  throw new UnsupportedValue(`not a length: ${expr}`)
}

export interface Block {
  /** Text before `{` (a selector or at-rule), or the whole statement when there is no block. */
  prelude: string
  /** Child items; undefined for a `;`-terminated statement. */
  children?: Block[]
}

/** Parses CSS text into nested blocks and statements (comments removed). */
export function parseBlocks(css: string): Block[] {
  const text = css.replace(/\/\*[\s\S]*?\*\//g, '')
  let i = 0
  const items = (top: boolean): Block[] => {
    const out: Block[] = []
    let cur = ''
    let depth = 0
    let quote = ''
    const flush = (): void => {
      if (cur.trim()) out.push({ prelude: cur.trim() })
      cur = ''
    }
    while (i < text.length) {
      const ch = text[i++]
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
      } else if (depth === 0 && ch === ';') {
        flush()
      } else if (depth === 0 && ch === '{') {
        const prelude = cur.trim()
        cur = ''
        out.push({ prelude, children: items(false) })
      } else if (depth === 0 && ch === '}') {
        if (top) throw new UnsupportedValue('unbalanced } in CSS')
        flush()
        return out
      } else {
        cur += ch
      }
    }
    flush()
    return out
  }
  return items(true)
}

/** A `prop: value` statement, with `!important` removed; null when it is not a declaration. */
export function parseDeclaration(stmt: string): [string, string] | null {
  const m = stmt.match(/^([-\w]+)\s*:\s*([\s\S]*?)\s*(?:!important)?$/)
  return m ? [m[1], m[2]] : null
}
