// Compiles Tailwind candidates, through Tailwind's own design system, into KarUI style records
// (the JSON `StyleTable::from_json` loads in crates/karui-tree; shapes follow its `Decl`).

import { dirname } from 'node:path'
import { __unstable__loadDesignSystem } from '@tailwindcss/node'
import { transform } from 'lightningcss'
import { astToCss, compileKeyframes, keyframesIn, mapAnimation, mapTransition, type KeyframeJson } from './animation.ts'
import { parseColor, type Rgba } from './color.ts'
import { liveColor, themeTokens, type ColorJson } from './liveColor.ts'
import {
  evalLength,
  lookupVar,
  parseBlocks,
  parseDeclaration,
  resolveVars,
  round4,
  splitTop,
  toLen,
  toNumber,
  toPx,
  UnsupportedValue,
  type Block,
  type ThemeLookup
} from './cssValue.ts'
import { compileScrollbar, SCROLLBAR_SELECTORS, type ScrollbarJson } from './scrollbar.ts'

export type DeclJson = Record<string, unknown>
export interface ClassEntry {
  variant: string
  order: number
  decl: DeclJson
  group?: true
  peer?: true
}
export interface StyleTableJson {
  classes: Record<string, ClassEntry>
  root: DeclJson
  /** main.css's `:focus-visible` rule, laid under each focusable node's own focus-visible style. */
  focusVisible?: DeclJson
  /** `@keyframes` rules by name (main.css's, and Tailwind's that an `animate-*` class uses). */
  keyframes?: Record<string, KeyframeJson[]>
  /** main.css's `::-webkit-scrollbar` rules. */
  scrollbar?: ScrollbarJson
}
export interface CompileOptions {
  /** Selector roots of main.css rules that only the web build uses (HML: `.md`); skipped. */
  webOnly?: string[]
}
export interface Dropped {
  candidate: string
  declaration: string
}

/** Variant prefix (everything before the last top-level `:`) to the host's `variant` key. */
const VARIANTS: Record<string, string> = {
  '': 'base',
  hover: 'hover',
  'group-hover': 'group-hover',
  focus: 'focus',
  'focus-visible': 'focus-visible',
  active: 'active',
  disabled: 'disabled',
  'disabled:hover': 'disabled-hover',
  placeholder: 'placeholder',
  // State variants: the host works out each node's states once a frame (karui-host variants.rs).
  'group-focus-within': 'group-focus-within',
  'group-focus-visible': 'group-focus-visible',
  'peer-checked': 'peer-checked',
  'has-[:checked]': 'has-checked',
  'has-checked': 'has-checked',
  'has-[:disabled]': 'has-disabled',
  'has-disabled': 'has-disabled',
  'has-[:focus-visible]': 'has-focus-visible',
  'has-focus-visible': 'has-focus-visible',
  '[&[open]]': 'open',
  open: 'open',
  '[[open]>&]': 'parent-open',
  last: 'last',
  'not-last': 'not-last',
  // Tailwind's breakpoints are min-widths (40rem, 48rem, ... at 16 px a rem).
  sm: 'min-w:640',
  md: 'min-w:768',
  lg: 'min-w:1024',
  xl: 'min-w:1280',
  '2xl': 'min-w:1536'
}

/** Variants GPUI lays over the node's style while the state is on (karui-tree `Variant`'s non-table
 * ones); everything else is resolved into the node's decl by the style table. */
const GPUI_STATES = new Set(['hover', 'group-hover', 'focus', 'focus-visible', 'active', 'disabled-hover', 'placeholder'])
const GRADIENT_FIELDS = ['backgroundImage', 'gradientFrom', 'gradientVia', 'gradientTo']

/** Variants that select something KarUI never draws (a `<details>` marker): the class is tabled empty. */
const NOTHING_VARIANTS = new Set(['[&::-webkit-details-marker]'])

/** A variant prefix's `variant` key, or undefined when the host cannot express it. */
function variantKey(prefix: string): string | undefined {
  // `motion-safe:` is `@media (prefers-reduced-motion: no-preference)`, which always matches (D1).
  if (prefix === 'motion-safe') return 'base'
  if (prefix.startsWith('motion-safe:')) return variantKey(prefix.slice('motion-safe:'.length))
  const known = VARIANTS[prefix]
  if (known !== undefined) return known
  // `max-[1000px]:` is `@media (width < 1000px)`, `min-[640px]:` is `@media (width >= 640px)`.
  const width = prefix.match(/^(max|min)-\[(\d+(?:\.\d+)?)px\]$/)
  if (width) return `${width[1]}-w:${parseFloat(width[2])}`
  // `[:root[data-x]_&]:` applies while the document root has the attribute (presence only).
  const root = prefix.match(/^\[:root\[(data-[a-z0-9_-]+)\]_&\]$/)
  if (root) return `root-attr:${root[1]}`
  return undefined
}

/** Splits a candidate on `:` outside `[]` and `()`; returns [variant prefix, utility]. */
function splitCandidate(candidate: string): [string, string] {
  let depth = 0
  let last = -1
  for (let i = 0; i < candidate.length; i++) {
    const ch = candidate[i]
    if (ch === '[' || ch === '(') depth++
    else if (ch === ']' || ch === ')') depth--
    else if (ch === ':' && depth === 0) last = i
  }
  return last < 0 ? ['', candidate] : [candidate.slice(0, last), candidate.slice(last + 1)]
}

function pick<T>(value: string, map: Record<string, T>): T {
  const v = map[value.trim().toLowerCase()]
  if (v === undefined) throw new UnsupportedValue(`unsupported value ${value}`)
  return v
}

const ALIGN: Record<string, string> = {
  start: 'start',
  'flex-start': 'start',
  center: 'center',
  end: 'end',
  'flex-end': 'end',
  stretch: 'stretch',
  'space-between': 'between',
  baseline: 'baseline'
}

type Sides = [string, string, string, string] // top, right, bottom, left

/** Expands a 1-4 value box shorthand (margin, padding, inset). */
function boxSides(values: string[]): Sides {
  const [a, b = a, c = a, d = b] = values
  if (values.length < 1 || values.length > 4) throw new UnsupportedValue('bad box shorthand')
  return [a, b, c, d]
}

/** A colour property's value (`undefined` for currentcolor, which is the field left unset). */
function liveField(raw: string, ctx: Ctx): ColorJson | undefined {
  const c = liveColor(raw, ctx)
  return c === 'current' ? undefined : c
}

/** Per-rule inputs a property mapping may need beyond the property's own value. */
interface Ctx {
  theme: ThemeLookup
  /** Whether a variable is an app `@theme` token (its colours stay live; see liveColor.ts). */
  live: (name: string) => boolean
  /** True when the rule sets `--tw-leading` (a `leading-*` utility). */
  isLeading: boolean
  /** Whether a usable `@keyframes` rule of this name exists (an `animation` must name one). */
  keyframes: (name: string) => boolean
}

type Fields = DeclJson | 'ignore'

/** Shadow lists. Colours go through liveColor, so `var(--color-ember)` in a shadow stays live; a
 * variable that stands for several tokens (`var(--tw-shadow)`) is resolved first. */
function parseShadows(raw: string, ctx: Ctx): DeclJson[] {
  const several = (tok: string): boolean => {
    const t = resolveVars(tok, ctx.theme).trim()
    return splitTop(t, ',').length > 1 || splitTop(t, ' ').length > 1
  }
  const source = splitTop(raw, ',').some((part) => splitTop(part, ' ').some(several)) ? resolveVars(raw, ctx.theme) : raw
  return splitTop(source, ',').map((part) => {
    if (/(?:^|\s)inset\b/.test(resolveVars(part, ctx.theme))) throw new UnsupportedValue('inset shadow')
    const nums: number[] = []
    let color: ColorJson = [0, 0, 0, 1]
    for (const tok of splitTop(part, ' ')) {
      // An empty variable (`var(--tw-ring-inset,)`) is no token.
      if (resolveVars(tok, ctx.theme).trim() === '') continue
      let len: number | undefined
      try {
        len = toPx(resolveVars(tok, ctx.theme))
      } catch {
        len = undefined
      }
      if (len !== undefined) nums.push(len)
      else color = liveField(tok, ctx) ?? color
    }
    if (nums.length < 2 || nums.length > 4) throw new UnsupportedValue(`bad shadow ${part}`)
    const [x, y, blur = 0, spread = 0] = nums
    return { x, y, blur, spread, color }
  })
}

/** CSS's `to <side>` directions as angles (corners depend on the box and are not supported). */
const SIDES: Record<string, number> = { 'to top': 0, 'to right': 90, 'to bottom': 180, 'to left': 270 }

/** A gradient's first argument, `<angle> | to <side>` and/or `in <space>`; null when it is a stop. */
function gradientLine(arg: string): { angle: number; space: 'srgb' | 'oklab' } | null {
  const t = arg.trim().toLowerCase().replace(/\s+/g, ' ')
  const m = t.match(/^(.*?)\s*(?:\bin ([a-z-]+))?$/)!
  const [dir, space] = [m[1].trim(), m[2]]
  let angle: number | undefined
  const deg = dir.match(/^(-?[\d.]+)(deg|turn)$/)
  if (deg) angle = parseFloat(deg[1]) * (deg[2] === 'turn' ? 360 : 1)
  else if (dir in SIDES) angle = SIDES[dir]
  else if (dir === '' && space !== undefined) angle = 180
  else if (dir.startsWith('to ')) throw new UnsupportedValue(`gradient direction ${arg}`)
  if (angle === undefined) return null
  if (space !== undefined && space !== 'srgb' && space !== 'oklab') throw new UnsupportedValue(`gradient space ${space}`)
  return { angle: round4(((angle % 360) + 360) % 360), space: (space ?? 'srgb') as 'srgb' | 'oklab' }
}

/** One `linear-gradient(...)` layer: its line and its stops, each with a position in % (CSS fills in
 * missing positions: the ends at 0 and 100, the ones between evenly). */
function parseLinearGradient(layer: string, ctx: Ctx): DeclJson {
  const m = layer.trim().match(/^linear-gradient\((.*)\)$/is)
  if (!m) throw new UnsupportedValue(`unsupported background-image ${layer}`)
  const args = splitTop(m[1], ',')
  const line = gradientLine(args[0])
  const stopArgs = line ? args.slice(1) : args
  const stops = stopArgs.map((arg) => {
    const toks = splitTop(arg, ' ')
    const at: number[] = []
    while (toks.length > 1) {
      const q = evalLength(resolveVars(toks[toks.length - 1], ctx.theme))
      if (q.unit !== '%' && !(q.unit === '' && q.n === 0)) break
      at.unshift(q.n)
      toks.pop()
    }
    if (at.length > 1) throw new UnsupportedValue(`two positions on one gradient stop: ${arg}`)
    const color = liveField(toks.join(' '), ctx)
    if (!color) throw new UnsupportedValue(`gradient stop needs a colour: ${arg}`)
    return { color, at: at[0] as number | undefined }
  })
  if (stops.length < 2) throw new UnsupportedValue(`a gradient needs two stops: ${layer}`)
  const { angle, space } = line ?? { angle: 180, space: 'srgb' as const }
  // The host splits a gradient of more stops into consecutive two-stop bands along the box.
  if (stops.length > 2 && angle % 90 !== 0) throw new UnsupportedValue(`more than two stops at ${angle}deg: ${layer}`)
  stops[0].at ??= 0
  stops[stops.length - 1].at ??= 100
  let max = -Infinity
  for (const st of stops) if (st.at !== undefined) st.at = max = Math.max(max, st.at)
  for (let i = 1; i < stops.length - 1; i++) {
    if (stops[i].at !== undefined) continue
    let j = i
    while (stops[j].at === undefined) j++
    const [from, to] = [stops[i - 1].at!, stops[j].at!]
    for (let k = i; k < j; k++) stops[k].at = round4(from + ((to - from) * (k - i + 1)) / (j - i + 1))
  }
  return { angle, space, stops: stops.map((st) => ({ color: st.color, at: round4(st.at!) })) }
}

/** `background-image`: linear-gradient layers (first on top), or Tailwind's `bg-gradient-to-*`,
 * whose stops come from the element's `from-*` / `via-*` / `to-*` classes (`stops: "tw"`). */
function parseBackgroundImage(raw: string, ctx: Ctx): DeclJson {
  if (raw.includes('--tw-gradient-stops')) {
    if (raw.replace(/\s+/g, '') !== 'linear-gradient(var(--tw-gradient-stops))') throw new UnsupportedValue(`background-image ${raw}`)
    const position = lookupVar('--tw-gradient-position', ctx.theme)
    const line = position === undefined ? { angle: 180, space: 'oklab' as const } : gradientLine(position)
    if (!line) throw new UnsupportedValue(`gradient position ${position}`)
    return { backgroundImage: [{ angle: line.angle, space: line.space, stops: 'tw' }] }
  }
  return { backgroundImage: splitTop(raw, ',').map((layer) => parseLinearGradient(layer, ctx)) }
}

function parseGridCols(value: string): DeclJson {
  const v = value.replace(/\s+/g, '')
  const fill = v.match(/^repeat\(auto-fill,minmax\(([^,]+),1fr\)\)$/i)
  if (fill) return { gridCols: { autoFill: { minPx: toPx(fill[1]) } } }
  const rep = v.match(/^repeat\((\d+),minmax\(0(?:px)?,1fr\)\)$/i)
  if (rep) return { gridCols: { repeat: parseInt(rep[1], 10) } }
  throw new UnsupportedValue(`unsupported grid-template-columns ${value}`)
}

function parseFontFamily(value: string): DeclJson {
  const families = splitTop(value, ',')
    .map((f) => f.replace(/^['"]|['"]$/g, '').replace(/\s+/g, ' ').trim())
    .filter(Boolean)
  if (families.length === 0) throw new UnsupportedValue('empty font-family')
  return { fontFamily: families }
}

/**
 * A unitless line-height is a ratio of the element's own final font size (`{pct}`, which the host
 * resolves at that size), and is inherited as a ratio: it must not be turned into px with the font
 * size of the rule that sets it, which a later class (`text-3xl text-[8px]`) or a descendant can
 * replace.
 */
function parseLineHeight(value: string, ctx: Ctx): DeclJson {
  const q = evalLength(value)
  let len: DeclJson
  // Eight decimals, not `round4`: a ratio such as 1.25 / 0.875 must give its exact line (20 px
  // at 14 px) in the host's f32.
  if (q.unit === '') len = { pct: Math.round(q.n * 1e10) / 1e8 }
  else if (q.unit === 'px') len = { px: round4(q.n) }
  else if (q.unit === '%') len = { pct: round4(q.n) }
  else throw new UnsupportedValue(`line-height ${value}`)
  return ctx.isLeading ? { leading: len } : { lineHeight: len }
}

/** Maps one declaration to Decl fields, `'ignore'`, or throws `UnsupportedValue`. */
function mapDeclaration(prop: string, raw: string, ctx: Ctx): Fields {
  const v = (): string => resolveVars(raw, ctx.theme).trim()
  const len = (): unknown => toLen(v())
  const side = (names: string[], f: (s: string) => unknown): DeclJson =>
    Object.fromEntries(names.map((n) => [n, f(v())]))
  switch (prop) {
    case 'display': {
      if (v() === '-webkit-box') return 'ignore' // line-clamp's box; lineClamp carries it
      const d = pick(v(), {
        flex: 'flex',
        'inline-flex': 'flex', // inline-level boxes in a flex/grid parent are blockified anyway
        grid: 'grid',
        block: 'block',
        none: 'none'
      })
      return { display: d }
    }
    case 'position':
      return { position: pick(v(), { relative: 'relative', absolute: 'absolute', fixed: 'fixed' }) }
    case 'top':
    case 'right':
    case 'bottom':
    case 'left':
      return { [prop]: len() }
    case 'inset': {
      const [t, r, b, l] = boxSides(splitTop(v(), ' '))
      return { top: toLen(t), right: toLen(r), bottom: toLen(b), left: toLen(l) }
    }
    case 'inset-inline':
      return side(['left', 'right'], toLen)
    case 'inset-block':
      return side(['top', 'bottom'], toLen)
    case 'flex-direction':
      return { flexDirection: pick(v(), { row: 'row', column: 'column' }) }
    case 'flex-wrap':
      return { flexWrap: pick(v(), { wrap: true, nowrap: false }) }
    case 'flex-grow':
      return { flexGrow: toNumber(v()) }
    case 'flex-shrink':
      return { flexShrink: toNumber(v()) }
    case 'flex': {
      const t = v().toLowerCase()
      if (t === 'none') return { flexGrow: 0, flexShrink: 0, flexBasis: 'auto' }
      if (t === 'auto') return { flexGrow: 1, flexShrink: 1, flexBasis: 'auto' }
      const parts = splitTop(t, ' ')
      // `flex: <grow> [<shrink>] [<basis>]`; a number-only form has a 0% basis (CSS flexbox 7.2).
      const isNum = (x: string | undefined): boolean => x !== undefined && /^[\d.]+$/.test(x)
      const grow = toNumber(parts[0])
      const shrink = isNum(parts[1]) ? toNumber(parts[1]) : 1
      const basis = parts.slice(1).find((x) => !isNum(x))
      if (parts.length > 3 || (parts[2] !== undefined && isNum(parts[2]))) throw new UnsupportedValue(`flex ${t}`)
      return { flexGrow: grow, flexShrink: shrink, flexBasis: basis === undefined ? { pct: 0 } : toLen(basis) }
    }
    case 'flex-basis':
      return { flexBasis: len() }
    case 'align-items':
      return { alignItems: pick(v(), ALIGN) }
    case 'align-self':
      return { alignSelf: pick(v(), ALIGN) }
    case 'justify-content':
      return { justifyContent: pick(v(), ALIGN) }
    case 'place-items': {
      const a = pick(v(), { center: 'center' })
      return { alignItems: a, justifyContent: a }
    }
    case 'gap': {
      const [row, col = row] = splitTop(v(), ' ')
      return { rowGap: toLen(row), columnGap: toLen(col) }
    }
    case 'column-gap':
      return { columnGap: len() }
    case 'row-gap':
      return { rowGap: len() }
    case 'grid-template-columns':
      return parseGridCols(v())
    case 'width':
    case 'height':
      // `fit-content`: shrink-wrap the content (the host keeps the box from stretching).
      if (v().toLowerCase() === 'fit-content') return { [prop]: 'fit' }
      return { [prop]: len() }
    case 'min-width':
    case 'min-height':
    case 'max-width':
    case 'max-height':
      return { [camel(prop)]: len() }
    case 'aspect-ratio':
      return { aspectRatio: toNumber(v()) }
    case 'margin':
    case 'padding': {
      const [t, r, b, l] = boxSides(splitTop(v(), ' '))
      return {
        [`${prop}Top`]: toLen(t),
        [`${prop}Right`]: toLen(r),
        [`${prop}Bottom`]: toLen(b),
        [`${prop}Left`]: toLen(l)
      }
    }
    case 'margin-top':
    case 'margin-right':
    case 'margin-bottom':
    case 'margin-left':
    case 'padding-top':
    case 'padding-right':
    case 'padding-bottom':
    case 'padding-left':
      return { [camel(prop)]: len() }
    case 'margin-inline':
    case 'padding-inline': {
      const base = camel(prop.replace('-inline', ''))
      return side([`${base}Left`, `${base}Right`], toLen)
    }
    case 'margin-block':
    case 'padding-block': {
      const base = camel(prop.replace('-block', ''))
      return side([`${base}Top`, `${base}Bottom`], toLen)
    }
    case 'overflow': {
      const o = pick(v(), { visible: 'visible', hidden: 'hidden', clip: 'hidden', scroll: 'scroll', auto: 'auto' })
      return { overflowX: o, overflowY: o }
    }
    case 'overflow-x':
    case 'overflow-y':
      return {
        [camel(prop)]: pick(v(), { visible: 'visible', hidden: 'hidden', clip: 'hidden', scroll: 'scroll', auto: 'auto' })
      }
    case 'border-width':
      return side(['borderTopWidth', 'borderRightWidth', 'borderBottomWidth', 'borderLeftWidth'], toPx)
    case 'border-top-width':
    case 'border-right-width':
    case 'border-bottom-width':
    case 'border-left-width':
      return { [camel(prop)]: toPx(v()) }
    case 'border-inline-width':
      return side(['borderLeftWidth', 'borderRightWidth'], toPx)
    case 'border-block-width':
      return side(['borderTopWidth', 'borderBottomWidth'], toPx)
    case 'border-style':
    case 'border-top-style':
    case 'border-right-style':
    case 'border-bottom-style':
    case 'border-left-style':
    case 'border-inline-style':
    case 'border-block-style':
      // Tailwind emits the style through a variable that defaults to solid, alongside every width.
      if (raw.trim() === 'var(--tw-border-style)') return 'ignore'
      // GPUI has one style per box: a dashed side makes the whole border dashed.
      return { borderStyle: pick(v(), { solid: 'solid', dashed: 'dashed' }) }
    case 'border-color': {
      const c = liveField(raw, ctx)
      return c ? { borderColor: c } : {}
    }
    case 'border-radius': {
      const q = evalLength(v())
      // `rounded-full` is calc(infinity * 1px): a pill, so any radius past half the box.
      if (q.unit === 'px') return { radius: Number.isFinite(q.n) ? round4(q.n) : 9999 }
      throw new UnsupportedValue(`border-radius ${raw}`)
    }
    case 'background-color': {
      const c = liveField(raw, ctx)
      return c ? { background: { color: c } } : {}
    }
    case 'background-image':
      return raw.trim() === 'none' ? 'ignore' : parseBackgroundImage(raw, ctx)
    case 'box-shadow':
      if (raw.includes('var(--tw-')) return 'ignore' // composed from the --tw-* parts below
      return { shadow: parseShadows(raw, ctx).filter(hasVisibleShadow) }
    case 'opacity':
      return { opacity: toNumber(v()) }
    case 'color': {
      const c = liveField(raw, ctx)
      return c ? { color: c } : {}
    }
    case 'font-family':
      return parseFontFamily(v())
    case 'font-size':
      return { fontSize: toPx(v()) }
    case 'font-weight':
      return { fontWeight: /^\d+$/.test(v()) ? parseInt(v(), 10) : pick(v(), { normal: 400, bold: 700 }) }
    case 'line-height':
      return parseLineHeight(v(), ctx)
    case 'text-align':
      return { textAlign: pick(v(), { left: 'left', start: 'left', center: 'center', right: 'right', end: 'right' }) }
    case 'white-space':
      return {
        whiteSpace: pick(v(), { normal: 'normal', nowrap: 'nowrap', pre: 'pre', 'pre-wrap': 'pre-wrap', 'pre-line': 'pre-line' })
      }
    case 'text-transform':
      return { textTransform: pick(v(), { uppercase: 'uppercase', lowercase: 'lowercase', none: 'none' }) }
    case 'font-variant-numeric': {
      // Tailwind composes it from --tw-ordinal ... --tw-numeric-fraction; only the figure
      // spacing is drawn (GPUI's `tnum` feature).
      const parts = splitTop(v(), ' ').filter(Boolean)
      if (parts.length === 1 && parts[0] === 'normal') return { fontVariantNumeric: 'normal' }
      if (parts.length === 1 && parts[0] === 'tabular-nums') return { fontVariantNumeric: 'tabular-nums' }
      throw new UnsupportedValue(`font-variant-numeric ${v()}`)
    }
    case 'overflow-wrap':
    case 'word-wrap':
      return { overflowWrap: pick(v(), { normal: 'normal', anywhere: 'anywhere', 'break-word': 'break-word' }) }
    case 'list-style-type':
      // `none` is Tailwind's preflight default, and approximated (karui never draws a marker for it).
      return { listStyle: pick(v(), { disc: 'disc' }) }
    case 'accent-color': {
      const c = liveField(raw, ctx)
      return c ? { accentColor: c } : {}
    }
    case 'object-position':
      return { objectPosition: parseObjectPosition(v()) }
    case 'grid-area': {
      // `<row-start> / <column-start>` line numbers only (what stacks items in one cell).
      const parts = splitTop(v().replace(/\//g, ' / '), ' ').filter((x) => x !== '/')
      if (parts.length !== 2 || !parts.every((x) => /^-?\d+$/.test(x))) throw new UnsupportedValue(`grid-area ${v()}`)
      return { gridRow: parseInt(parts[0], 10), gridColumn: parseInt(parts[1], 10) }
    }
    case 'outline-style':
      return { outlineStyle: pick(v(), { solid: 'solid', none: 'none' }) }
    case 'outline-width':
      return { outlineWidth: toPx(v()) }
    case 'outline-color': {
      const c = liveField(raw, ctx)
      return c ? { outlineColor: c } : {}
    }
    case 'outline-offset':
      return { outlineOffset: toPx(v()) }
    case 'outline':
      return parseOutline(raw, ctx)
    case 'text-overflow':
      return { truncate: pick(v(), { ellipsis: true }) }
    case 'text-decoration-line':
      return { underline: pick(v(), { underline: true, none: false }) }
    case '-webkit-line-clamp':
      return { lineClamp: Math.round(toNumber(v())) }
    case '-webkit-box-orient':
      return 'ignore' // part of line-clamp
    case 'cursor':
      return { cursor: pick(v(), { default: 'default', pointer: 'pointer', 'not-allowed': 'notAllowed', text: 'text' }) }
    case 'appearance':
      return { appearanceNone: pick(v(), { none: true, auto: false }) }
    case 'pointer-events':
      return { pointerEventsNone: pick(v(), { none: true, auto: false }) }
    case 'visibility':
      return { visibilityHidden: pick(v(), { hidden: true, visible: false }) }
    case 'filter':
      // Tailwind's `filter: var(--tw-blur,) var(--tw-grayscale,) ...` is composed from the parts.
      if (raw.includes('var(--tw-') || raw.trim() === 'none') return 'ignore'
      return { blur: blurSigma(raw, ctx) }
    case 'backdrop-filter':
    case '-webkit-backdrop-filter':
      if (raw.includes('var(--tw-') || raw.trim() === 'none') return 'ignore'
      return { backdropBlur: blurSigma(raw, ctx) }
    case '--tw-blur':
      return { blur: blurSigma(raw, ctx) }
    case '--tw-backdrop-blur':
      return { backdropBlur: blurSigma(raw, ctx) }
    case 'object-fit':
      return { objectFitCover: pick(v(), { cover: true, contain: false, fill: false, none: false, 'scale-down': false }) }
    case 'z-index':
      return { zIndex: Math.round(toNumber(v())) }
    case 'translate':
      return raw.includes('var(--tw-translate') ? 'ignore' : unsupported(raw)
    case '-webkit-app-region':
      return { appRegion: pick(v(), { drag: 'drag', 'no-drag': 'noDrag' }) }
    case 'user-select':
      if (v() === 'all') return { selectText: true, selectAll: true }
      return { selectText: pick(v(), { text: true, none: false, auto: false }) }
    case '-webkit-user-select':
      return 'ignore' // vendor twin of user-select
    case '--tw-shadow':
      return { shadow: parseShadows(raw, ctx).filter(hasVisibleShadow) }
    case '--tw-ring-shadow': {
      const [ring] = parseShadows(raw, ctx)
      return { ringWidth: ring.spread }
    }
    case '--tw-ring-color': {
      const c = liveField(raw, ctx)
      return c ? { ringColor: c } : {}
    }
    case '--tw-gradient-from':
    case '--tw-gradient-via':
    case '--tw-gradient-to': {
      const c = liveField(raw, ctx)
      if (!c) throw new UnsupportedValue(`gradient stop ${raw}`)
      return { [camel(prop.slice(5))]: c }
    }
    case '--tw-grayscale': {
      const m = v().match(/^grayscale\((.*)\)$/i)
      return { grayscale: m && m[1].trim() ? toNumber(m[1]) : 1 }
    }
    case '--tw-translate-x':
    case '--tw-translate-y': {
      // px: a relative offset (D1); a percentage of the height: `translateYPct`.
      const q = evalLength(v())
      const axis = prop.slice(-1).toUpperCase()
      if (q.unit === 'px' || (q.unit === '' && q.n === 0)) return { [`offset${axis}`]: round4(q.n) }
      if (q.unit === '%' && axis === 'Y') return { translateYPct: round4(q.n) }
      throw new UnsupportedValue(`translate must be px${axis === 'Y' ? ' or a percentage' : ''}: ${raw}`)
    }
    case 'transition-property':
    case 'transition-duration':
    case 'transition-timing-function':
    case 'transition-delay':
    case 'transition-behavior':
      return mapTransition(prop, v())
    case 'animation':
      return mapAnimation(v(), ctx.keyframes)
    default:
      throw new UnsupportedValue(`unsupported property ${prop}`)
  }
}

/** `object-position: <x> [<y>]` as [x%, y%] (keywords left/center/right, top/center/bottom). */
function parseObjectPosition(value: string): [number, number] {
  const parts = splitTop(value, ' ')
  const X: Record<string, number> = { left: 0, center: 50, right: 100 }
  const Y: Record<string, number> = { top: 0, center: 50, bottom: 100 }
  if (parts.length < 1 || parts.length > 2) throw new UnsupportedValue(`object-position ${value}`)
  // A vertical keyword first (`top left`) swaps the pair.
  if (parts[0] in Y && parts[0] !== 'center') parts.reverse()
  const pct = (tok: string | undefined, keys: Record<string, number>): number => {
    if (tok === undefined) return 50
    if (tok in keys) return keys[tok]
    const q = evalLength(tok)
    if (q.unit === '%') return round4(q.n)
    throw new UnsupportedValue(`object-position ${value}`)
  }
  return [pct(parts[0], X), pct(parts[1], Y)]
}

/** `outline: [<width>] [<style>] [<colour>]` in any order. */
function parseOutline(raw: string, ctx: Ctx): DeclJson {
  const out: DeclJson = {}
  for (const tok of splitTop(raw, ' ')) {
    const t = resolveVars(tok, ctx.theme).trim()
    if (t === 'none' || t === 'solid') out.outlineStyle = t
    else if (/^[\d.]/.test(t)) out.outlineWidth = toPx(t)
    else {
      const c = liveField(tok, ctx)
      if (c) out.outlineColor = c
    }
  }
  return out
}

/** A baked colour of alpha 0 draws nothing; a live one may change, so it stays. */
const hasVisibleShadow = (s: DeclJson): boolean => {
  const c = s.color as ColorJson
  if (Array.isArray(c)) return c[3] > 0
  return !('var' in c) || c.alpha !== 0
}

/** `blur(<length>)` as its standard deviation in px (CSS's radius is the sigma); an empty
 * Tailwind part (`blur-none`) is 0. Any other filter function is unsupported. */
function blurSigma(raw: string, ctx: Ctx): number {
  const t = resolveVars(raw, ctx.theme).trim()
  if (t === '' || t === 'none') return 0
  const m = t.match(/^blur\(([^()]*)\)$/i)
  if (!m) throw new UnsupportedValue(`unsupported filter ${raw}`)
  const sigma = m[1].trim() === '' ? 0 : toPx(m[1].trim())
  if (sigma < 0) throw new UnsupportedValue(`negative blur ${raw}`)
  return round4(sigma)
}

function unsupported(raw: string): never {
  throw new UnsupportedValue(`unsupported ${raw}`)
}

function camel(prop: string): string {
  return prop.replace(/-([a-z])/g, (_, c: string) => c.toUpperCase())
}

/** Tailwind custom properties that carry styling nothing here maps; all other `--tw-*` are helpers. */
const DROPPED_TW_VARS =
  /^--tw-(?:shadow-color|gradient-(?:from|via|to)-position|inset-|ring-offset-|ring-inset|inset-ring|brightness|contrast|hue-rotate|invert|saturate|sepia|drop-shadow|scale|rotate|skew|backdrop-(?:brightness|contrast|grayscale|hue-rotate|invert|opacity|saturate|sepia))/

/** Turns one rule's declarations into Decl fields; unsupported ones are returned as `dropped`. */
function declare(
  props: [string, string][],
  theme: ThemeLookup,
  live: (name: string) => boolean,
  keyframes: (name: string) => boolean = () => false
): { decl: DeclJson; dropped: string[] } {
  const decl: DeclJson = {}
  const dropped: string[] = []
  // The rule's own custom properties (`--tw-numeric-spacing: tabular-nums`) come before the theme.
  const locals = new Map(props.filter(([p]) => p.startsWith('--')))
  const lookup: ThemeLookup = locals.size === 0 ? theme : (name) => locals.get(name) ?? theme(name)
  const ctx: Ctx = {
    theme: lookup,
    // A rule's own custom property shadows the theme token of the same name.
    live: (name) => !locals.has(name) && live(name),
    isLeading: props.some(([p]) => p === '--tw-leading'),
    keyframes
  }
  for (const [prop, raw] of props) {
    if (prop.startsWith('--') && !MAPPED_VARS.has(prop)) {
      // Other --tw-* are helper variables of a property mapped elsewhere (--tw-leading, ...).
      if (!prop.startsWith('--tw-') || DROPPED_TW_VARS.test(prop)) dropped.push(`${prop}: ${raw}`)
      continue
    }
    try {
      const fields = mapDeclaration(prop, raw, ctx)
      if (fields === 'ignore') continue
      // A rule's transition longhands add up to one `transition` field.
      if (fields.transition && decl.transition) fields.transition = { ...(decl.transition as object), ...(fields.transition as object) }
      Object.assign(decl, fields)
    } catch (e) {
      if (!(e instanceof UnsupportedValue)) throw e
      dropped.push(`${prop}: ${raw}`)
    }
  }
  return { decl, dropped }
}

const MAPPED_VARS = new Set([
  '--tw-shadow',
  '--tw-ring-shadow',
  '--tw-ring-color',
  '--tw-grayscale',
  '--tw-blur',
  '--tw-backdrop-blur',
  '--tw-translate-x',
  '--tw-translate-y',
  '--tw-gradient-from',
  '--tw-gradient-via',
  '--tw-gradient-to'
])

/**
 * `divide-y` / `divide-<colour>`: the host draws a top border of `divideY` px on every element
 * child but the first (Tailwind's bottom border on all but the last looks the same). Undefined
 * for anything else (`divide-x`, `space-*`, a lost declaration).
 */
function divideDecl(utility: string, r: { decl: DeclJson; dropped: string[] }): DeclJson | undefined {
  if (r.dropped.length > 0 || !utility.startsWith('divide-')) return undefined
  const { borderTopWidth, borderBottomWidth, borderColor, ...rest } = r.decl
  if (Object.keys(rest).length > 0) return undefined
  const out: DeclJson = {}
  if (borderTopWidth !== undefined || borderBottomWidth !== undefined) {
    out.divideY = Math.max(Number(borderTopWidth ?? 0), Number(borderBottomWidth ?? 0))
  }
  if (borderColor !== undefined) out.divideColor = borderColor
  return Object.keys(out).length > 0 ? out : undefined
}

/** All declarations of every style rule in `blocks` (looking through `@media` and friends). */
function collectDeclarations(blocks: Block[], out: [string, string][] = []): [string, string][] {
  for (const b of blocks) {
    if (b.prelude.startsWith('@property')) continue
    if (b.children) collectDeclarations(b.children, out)
    else {
      const d = parseDeclaration(b.prelude)
      if (d) out.push(d)
    }
  }
  return out
}

function declarationsOf(css: string): [string, string][] {
  // Nested CSS (`&`) is flattened first; Tailwind's usual flat output is read as it is, which
  // keeps colours exactly as written (lightningcss would round them to 8-bit hex).
  const flat = css.includes('&')
    ? transform({
        filename: 'candidate.css',
        code: Buffer.from(css),
        targets: { chrome: 90 << 16 }
      }).code.toString()
    : css
  return collectDeclarations(parseBlocks(flat))
}

/** At-rules that configure Tailwind rather than style anything. */
const CONFIG_AT_RULES = /^@(?:theme|import|source|plugin|config|utility|custom-variant|variant)\b/

/** Lowers `@apply` and plain declarations of the entry's `body` / `#root` rules to a Decl, its
 * `:focus-visible` rule to the page-wide focus-visible Decl, and its scrollbar rules. */
function compileRoot(
  cssText: string,
  ds: Awaited<ReturnType<typeof __unstable__loadDesignSystem>>,
  theme: ThemeLookup,
  live: (name: string) => boolean,
  dropped: Dropped[],
  webOnly: string[]
): { root: DeclJson; focusVisible: DeclJson; scrollbar?: ScrollbarJson; skipped: string[] } {
  const rules: Block[] = []
  const focusRules: Block[] = []
  const scrollbarRules: Block[] = []
  const skipped: string[] = []
  // A selector under a web-only root: the root itself, or it followed by a combinator, pseudo-class,
  // attribute or compound part (`.md h1`, `.md > p`, `.md:hover`), not `.md-x`.
  const underRoot = (sel: string): boolean =>
    webOnly.some((root) => sel === root || (sel.startsWith(root) && /^[\s>+~:[.#]/.test(sel.slice(root.length))))
  const walk = (blocks: Block[]): void => {
    for (const b of blocks) {
      if (b.prelude.startsWith('@layer') && b.children) walk(b.children)
      // `prefers-reduced-motion: no-preference` always matches (D1): its rules apply as they are.
      else if (/^@media\s*\(\s*prefers-reduced-motion\s*:\s*no-preference\s*\)$/.test(b.prelude) && b.children) walk(b.children)
      else if (!b.children || CONFIG_AT_RULES.test(b.prelude) || b.prelude.startsWith('@keyframes')) continue
      else if (splitTop(b.prelude, ',').every(underRoot)) {
        const selector = b.prelude.replace(/\s+/g, ' ')
        if (!skipped.includes(selector)) skipped.push(selector)
      } else if (b.prelude.startsWith('@')) {
        dropped.push({ candidate: b.prelude.replace(/\s+/g, ' '), declaration: '(at-rule block)' })
      } else if (b.prelude.trim() === ':focus-visible') {
        // The page-wide keyboard-focus style: the host lays it under every focusable node's own.
        focusRules.push(b)
      } else if (SCROLLBAR_SELECTORS.includes(b.prelude.trim())) {
        scrollbarRules.push(b)
      } else if (splitTop(b.prelude, ',').some((s) => s === 'body' || s === '#root')) {
        rules.push(b)
        // The other selectors of the list (`html` in `html, body, #root`) are not compiled.
        for (const sel of splitTop(b.prelude, ',').filter((x) => x !== 'body' && x !== '#root')) {
          for (const item of b.children) {
            if (!item.children) dropped.push({ candidate: sel, declaration: item.prelude })
          }
        }
      } else {
        // A rule outside body/#root is not in the subset: list each declaration under its selector.
        const selector = b.prelude.replace(/\s+/g, ' ')
        for (const item of b.children) {
          dropped.push({
            candidate: selector,
            declaration: item.children ? `${item.prelude} { ... } (nested rule)` : item.prelude
          })
        }
      }
    }
  }
  walk(parseBlocks(cssText))
  const props: [string, string][] = []
  const labels: string[] = []
  for (const rule of rules) {
    const label = splitTop(rule.prelude, ',').filter((s) => s === 'body' || s === '#root').join(',')
    for (const item of rule.children ?? []) {
      if (item.children) continue
      const apply = item.prelude.match(/^@apply\s+([\s\S]+)$/)
      if (apply) {
        for (const name of apply[1].trim().split(/\s+/)) {
          const css = ds.candidatesToCss([name])[0]
          if (!css) {
            dropped.push({ candidate: `${label} @apply ${name}`, declaration: '(unknown utility)' })
            continue
          }
          for (const d of declarationsOf(css)) {
            props.push(d)
            labels.push(`${label} @apply ${name}`)
          }
        }
        continue
      }
      const d = parseDeclaration(item.prelude)
      if (d) {
        props.push(d)
        labels.push(label)
      }
    }
  }
  // Each declaration is mapped on its own so a dropped one is attributed to its source; the line
  // height is the document's plain number there (no px conversion).
  const root: DeclJson = {}
  props.forEach((p, i) => {
    const r = declare([p], theme, live)
    Object.assign(root, r.decl)
    for (const declaration of r.dropped) dropped.push({ candidate: labels[i], declaration })
  })
  const focusVisible: DeclJson = {}
  for (const rule of focusRules) {
    for (const item of rule.children ?? []) {
      const d = item.children ? null : parseDeclaration(item.prelude)
      if (!d) {
        dropped.push({ candidate: ':focus-visible', declaration: item.children ? `${item.prelude} { ... } (nested rule)` : item.prelude })
        continue
      }
      const r = declare([d], theme, live)
      Object.assign(focusVisible, r.decl)
      for (const declaration of r.dropped) dropped.push({ candidate: ':focus-visible', declaration })
    }
  }
  const scrollbar = compileScrollbar(scrollbarRules, { theme, live }, (candidate, declaration) => dropped.push({ candidate, declaration }))
  return { root, focusVisible, scrollbar, skipped }
}

export async function compileClasses(
  cssEntry: string,
  cssText: string,
  candidates: string[],
  options: CompileOptions = {}
): Promise<{ table: StyleTableJson; dropped: Dropped[]; cssDropped: Dropped[]; webOnly: string[] }> {
  const ds = await __unstable__loadDesignSystem(cssText, { base: dirname(cssEntry) })
  const theme: ThemeLookup = (name) => ds.resolveThemeValue(name)
  // The app's own `--color-*` tokens stay live: the page may set them on documentElement.
  const cssBlocks = parseBlocks(cssText)
  const tokens = themeTokens(cssBlocks)
  const live = (name: string): boolean => name.startsWith('--color-') && tokens.has(name)
  const dropped: Dropped[] = []
  const classes: Record<string, ClassEntry> = {}

  // Keyframes: main.css's are all compiled (their drops are reported with the stylesheet's);
  // Tailwind's (`spin`, `pulse`, ...) only once an animation names them.
  const keyframes: Record<string, KeyframeJson[]> = {}
  const keyframeDrops: Dropped[] = []
  const usable = new Map<string, boolean>()
  for (const [name, text] of keyframesIn(cssBlocks)) {
    const k = compileKeyframes(name, text)
    for (const declaration of k.dropped) keyframeDrops.push({ candidate: `@keyframes ${name}`, declaration })
    usable.set(name, k.usable)
    if (k.usable) keyframes[name] = k.frames
  }
  const themeKeyframes = new Map<string, string>()
  for (const node of (ds.theme as unknown as { getKeyframes(): Parameters<typeof astToCss>[0][] }).getKeyframes()) {
    if (node.kind === 'at-rule' && node.name === '@keyframes' && node.params) themeKeyframes.set(node.params.trim(), astToCss(node))
  }
  const hasKeyframes = (name: string): boolean => {
    const known = usable.get(name)
    if (known !== undefined) return known
    const text = themeKeyframes.get(name)
    if (text === undefined) return false
    const k = compileKeyframes(name, text)
    for (const declaration of k.dropped) dropped.push({ candidate: `@keyframes ${name}`, declaration })
    usable.set(name, k.usable)
    if (k.usable) keyframes[name] = k.frames
    return k.usable
  }

  // Classify each candidate: marker classes, supported variants, and everything else (dropped).
  const compilable: { candidate: string; variant: string }[] = []
  for (const candidate of [...new Set(candidates)]) {
    if (candidate === 'group') {
      classes[candidate] = { variant: 'base', order: 0, decl: {}, group: true }
      continue
    }
    if (candidate === 'peer') {
      classes[candidate] = { variant: 'base', order: 0, decl: {}, peer: true }
      continue
    }
    const [prefix] = splitCandidate(candidate)
    if (NOTHING_VARIANTS.has(prefix)) {
      classes[candidate] = { variant: 'base', order: 0, decl: {} }
      continue
    }
    if (prefix === 'motion-reduce' || prefix.startsWith('motion-reduce:')) {
      // `prefers-reduced-motion: reduce` never matches (D1): tabled empty, listed as approximated.
      classes[candidate] = { variant: 'base', order: 0, decl: {} }
      dropped.push({ candidate, declaration: '@media (prefers-reduced-motion: reduce)' })
      continue
    }
    const variant = variantKey(prefix)
    if (variant === undefined) {
      dropped.push({ candidate, declaration: `(unsupported variant ${prefix}:)` })
      continue
    }
    compilable.push({ candidate, variant })
  }

  const names = compilable.map((c) => c.candidate)
  const cssList = ds.candidatesToCss(names)
  const orders = new Map(ds.getClassOrder(names))
  const ranks = [...orders.values()].filter((o): o is bigint => o !== null).sort((a, b) => (a < b ? -1 : a > b ? 1 : 0))
  const rank = new Map(ranks.map((o, i) => [o, i + 1]))

  compilable.forEach(({ candidate, variant }, i) => {
    const css = cssList[i]
    if (!css) {
      dropped.push({ candidate, declaration: '(not a Tailwind utility)' })
      return
    }
    const [, utility] = splitCandidate(candidate)
    const o = orders.get(candidate)
    const order = o == null ? 0 : rank.get(o)!
    if (utility === 'sr-only') {
      classes[candidate] = { variant, order, decl: { srOnly: true } }
      return
    }
    if (/ > :not\(:last-child\)\)/.test(css)) {
      // A rule for the element's children (`divide-*`, `space-*`).
      const divide = divideDecl(utility, declare(declarationsOf(css), theme, live, hasKeyframes))
      if (!divide) {
        dropped.push({ candidate, declaration: '(rule for the children: unsupported)' })
        return
      }
      classes[candidate] = { variant, order, decl: divide }
      return
    }
    const { decl, dropped: drops } = declare(declarationsOf(css), theme, live, hasKeyframes)
    if (GPUI_STATES.has(variant) && GRADIENT_FIELDS.some((f) => f in decl)) {
      // The host draws gradients from the node's own (table-resolved) decl only.
      dropped.push({ candidate, declaration: `(gradient in a ${variant}: variant: unsupported)` })
      return
    }
    classes[candidate] = { variant, order, decl }
    for (const declaration of new Set(drops)) dropped.push({ candidate, declaration })
  })

  // The tail of `dropped` comes from the entry stylesheet's own rules, not from scanned classes.
  const cssStart = dropped.length
  dropped.push(...keyframeDrops)
  const { root, focusVisible, scrollbar, skipped } = compileRoot(cssText, ds, theme, live, dropped, options.webOnly ?? [])
  const table: StyleTableJson = { classes, root }
  if (Object.keys(focusVisible).length > 0) table.focusVisible = focusVisible
  if (Object.keys(keyframes).length > 0) table.keyframes = keyframes
  if (scrollbar) table.scrollbar = scrollbar
  return { table, dropped, cssDropped: dropped.slice(cssStart), webOnly: skipped }
}
