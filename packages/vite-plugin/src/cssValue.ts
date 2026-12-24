// CSS value helpers: var() resolution through the theme, calc() over px/rem/%/unitless, and a
// small block parser for CSS text. Everything unsupported throws `UnsupportedValue`.

import { splitTop, UnsupportedValue } from './color.ts'

export { splitTop, UnsupportedValue }

export const REM_PX = 16

/** Tailwind's own initial values for variables a candidate can reference without declaring. */
const TAILWIND_DEFAULTS: Record<string, string> = {
  '--spacing': '0.25rem',
  '--tw-ring-offset-width': '0px',
  // `@property` initial values Tailwind declares for the variables below.
  '--tw-outline-style': 'solid',
  '--tw-border-style': 'solid',
  '--tw-divide-y-reverse': '0',
  '--tw-divide-x-reverse': '0'
}

export type ThemeLookup = (name: string) => string | undefined

/** Index of the `)` matching the `(` at `open`. */
export function closeParen(s: string, open: number): number {
  let depth = 0
  for (let i = open; i < s.length; i++) {
    if (s[i] === '(') depth++
    else if (s[i] === ')' && --depth === 0) return i
  }
  throw new UnsupportedValue(`unbalanced parentheses in ${s}`)
}

/** A variable's value: the theme's (with the rule's own custom properties), then Tailwind's default. */
export function lookupVar(name: string, theme: ThemeLookup): string | undefined {
  return theme(name) ?? TAILWIND_DEFAULTS[name]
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
    const found = lookupVar(name, theme)
    if (found !== undefined) out += resolveVars(found, theme, depth + 1)
    else if (fallback !== undefined) out += resolveVars(fallback, theme, depth + 1)
    else throw new UnsupportedValue(`unresolved ${name}`)
    i = end + 1
  }
  return out
}

/** A computed length: px, a percentage, a viewport unit, or a unitless number. */
export interface Qty {
  n: number
  unit: Unit
}

export type Unit = 'px' | '%' | 'vw' | 'vh' | ''

/** A length as a sum of terms, one per unit (calc(100vw - 2rem) is {vw: 100, px: -32}). */
export type Terms = Map<Unit, number>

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
    case 'vw':
      return { n, unit: 'vw' }
    case 'vh':
      return { n, unit: 'vh' }
    default:
      throw new UnsupportedValue(`unsupported unit in ${tok}`)
  }
}

const isPlain = (t: Terms): boolean => [...t.keys()].every((u) => u === '')
const plain = (t: Terms): number => t.get('') ?? 0

/** Evaluates a length expression to a sum of terms: numbers with px/rem/%/vw/vh, `calc()`,
 * + - * / and parentheses. A product needs one unitless side; a divisor must be unitless. */
export function evalTerms(expr: string): Terms {
  const toks = tokenize(expr)
  let pos = 0
  const peek = (): string | undefined => toks[pos]
  const sum = (): Terms => {
    const acc = new Map(product())
    while (peek() === '+' || peek() === '-') {
      const sign = toks[pos++] === '+' ? 1 : -1
      for (const [u, n] of product()) acc.set(u, (acc.get(u) ?? 0) + sign * n)
    }
    return acc
  }
  const scale = (t: Terms, k: number): Terms => new Map([...t].map(([u, n]) => [u, n * k]))
  const product = (): Terms => {
    let acc = primary()
    while (peek() === '*' || peek() === '/') {
      const op = toks[pos++]
      const rhs = primary()
      if (op === '*') {
        if (isPlain(acc)) acc = scale(rhs, plain(acc))
        else if (isPlain(rhs)) acc = scale(acc, plain(rhs))
        else throw new UnsupportedValue(`length*length in ${expr}`)
      } else {
        if (!isPlain(rhs)) throw new UnsupportedValue(`dividing by a length in ${expr}`)
        acc = scale(acc, 1 / plain(rhs))
      }
    }
    return acc
  }
  const primary = (): Terms => {
    const tok = toks[pos++]
    if (tok === undefined) throw new UnsupportedValue(`unexpected end of ${expr}`)
    if (tok === 'calc' && peek() === '(') return primary()
    if (tok === '(') {
      const inner = sum()
      if (toks[pos++] !== ')') throw new UnsupportedValue(`missing ) in ${expr}`)
      return inner
    }
    const q = atom(tok)
    return new Map([[q.unit, q.n]])
  }
  const result = sum()
  if (pos !== toks.length) throw new UnsupportedValue(`trailing tokens in ${expr}`)
  return result
}

/** Evaluates a length expression in one unit (see `evalTerms`); mixed units are unsupported. */
export function evalLength(expr: string): Qty {
  const terms = evalTerms(expr)
  const live = [...terms].filter(([, n]) => n !== 0)
  if (live.length > 1) throw new UnsupportedValue(`mixed units in ${expr}`)
  const [unit, n] = live[0] ?? [...terms][0]
  return { n, unit }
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

type LenTerm = { px: number } | { pct: number } | { vw: number } | { vh: number }
export type LenJson = LenTerm | { calc: LenTerm[] } | 'auto' | 'fit'

const LEN_KEY: Record<Exclude<Unit, ''>, string> = { px: 'px', '%': 'pct', vw: 'vw', vh: 'vh' }

/** `Len` JSON: `{"px":n}`, `{"pct":n}`, `{"vw":n}`, `{"vh":n}`, `"auto"`, or a sum of mixed units
 * as `{"calc":[{"px":n},{"pct":n},{"vw":n},{"vh":n}]}` (resolved by the host at layout). */
export function toLen(expr: string): LenJson {
  if (expr.trim().toLowerCase() === 'auto') return 'auto'
  const terms = evalTerms(expr)
  if (plain(terms) !== 0) throw new UnsupportedValue(`not a length: ${expr}`)
  const live = (['px', '%', 'vw', 'vh'] as const)
    .filter((u) => (terms.get(u) ?? 0) !== 0)
    .map((u) => ({ [LEN_KEY[u]]: round4(terms.get(u)!) }) as LenTerm)
  if (live.length === 0) {
    const unit = [...terms.keys()].find((u) => u !== '') ?? 'px'
    return { [LEN_KEY[unit]]: 0 } as LenTerm
  }
  return live.length === 1 ? live[0] : { calc: live }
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
