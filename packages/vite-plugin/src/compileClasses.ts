// Compiles Tailwind candidates, through Tailwind's own design system, into KarUI style records
// (the JSON `StyleTable::from_json` loads in crates/karui-tree; shapes follow its `Decl`).

import { dirname } from 'node:path'
import { __unstable__loadDesignSystem } from '@tailwindcss/node'
import { transform } from 'lightningcss'
import { parseColor, type Rgba } from './color.ts'
import {
  evalLength,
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

/** Variants that select something KarUI never draws (a `<details>` marker): the class is tabled empty. */
const NOTHING_VARIANTS = new Set(['[&::-webkit-details-marker]'])

/** A variant prefix's `variant` key, or undefined when the host cannot express it. */
function variantKey(prefix: string): string | undefined {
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
  'space-between': 'between'
}

type Sides = [string, string, string, string] // top, right, bottom, left

/** Expands a 1-4 value box shorthand (margin, padding, inset). */
function boxSides(values: string[]): Sides {
  const [a, b = a, c = a, d = b] = values
  if (values.length < 1 || values.length > 4) throw new UnsupportedValue('bad box shorthand')
  return [a, b, c, d]
}

function colorField(value: string): Rgba | undefined {
  const c = parseColor(value)
  return c === 'current' ? undefined : c
}

/** Per-rule inputs a property mapping may need beyond the property's own value. */
interface Ctx {
  theme: ThemeLookup
  /** True when the rule sets `--tw-leading` (a `leading-*` utility). */
  isLeading: boolean
  /** Font size in px set by the same rule, for turning a unitless line-height into px. */
  fontSizePx: number | undefined
}

type Fields = DeclJson | 'ignore'

function parseShadows(value: string): DeclJson[] {
  return splitTop(value, ',').map((part) => {
    if (/\binset\b/.test(part)) throw new UnsupportedValue('inset shadow')
    const nums: number[] = []
    let color: Rgba = [0, 0, 0, 1]
    for (const tok of splitTop(part, ' ')) {
      let len: number | undefined
      try {
        len = toPx(tok)
      } catch {
        len = undefined
      }
      if (len !== undefined) nums.push(len)
      else color = colorField(tok) ?? color
    }
    if (nums.length < 2 || nums.length > 4) throw new UnsupportedValue(`bad shadow ${part}`)
    const [x, y, blur = 0, spread = 0] = nums
    return { x, y, blur, spread, color }
  })
}

function parseGradient(value: string): DeclJson {
  const m = value.trim().match(/^linear-gradient\((.*)\)$/is)
  const parts = m ? splitTop(m[1], ',') : []
  const angle = parts[0]?.match(/^(-?[\d.]+)deg$/i)
  if (parts.length !== 3 || !angle) throw new UnsupportedValue(`unsupported gradient ${value}`)
  const from = colorField(parts[1])
  const to = colorField(parts[2])
  if (!from || !to) throw new UnsupportedValue(`gradient stops need colours: ${value}`)
  return { background: { linear: { angle: parseFloat(angle[1]), from, to } } }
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

function parseLineHeight(value: string, ctx: Ctx): DeclJson {
  const q = evalLength(value)
  let len: DeclJson
  if (q.unit === '') {
    const px = !ctx.isLeading && ctx.fontSizePx !== undefined
    len = px ? { px: round4(q.n * ctx.fontSizePx!) } : { pct: round4(q.n * 100) }
  } else {
    len = q.unit === 'px' ? { px: round4(q.n) } : { pct: round4(q.n) }
  }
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
      if (t === 'none') return { flexGrow: 0, flexShrink: 0 }
      if (t === 'auto') return { flexGrow: 1, flexShrink: 1 }
      const nums = splitTop(t, ' ')
      const grow = toNumber(nums[0])
      const shrink = nums[1] === undefined ? 1 : toNumber(nums[1])
      return { flexGrow: grow, flexShrink: shrink }
    }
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
      const o = pick(v(), { visible: 'visible', hidden: 'hidden', clip: 'hidden', scroll: 'scroll', auto: 'scroll' })
      return { overflowX: o, overflowY: o }
    }
    case 'overflow-x':
    case 'overflow-y':
      return {
        [camel(prop)]: pick(v(), { visible: 'visible', hidden: 'hidden', clip: 'hidden', scroll: 'scroll', auto: 'scroll' })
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
      // Solid is the only style the border widths above can draw; Tailwind emits it via a variable.
      if (/^(var\(--tw-border-style\)|solid)$/.test(raw.trim())) return 'ignore'
      throw new UnsupportedValue(`border style ${raw}`)
    case 'border-color': {
      const c = colorField(v())
      return c ? { borderColor: c } : {}
    }
    case 'border-radius': {
      const q = evalLength(v())
      // `rounded-full` is calc(infinity * 1px): a pill, so any radius past half the box.
      if (q.unit === 'px') return { radius: Number.isFinite(q.n) ? round4(q.n) : 9999 }
      throw new UnsupportedValue(`border-radius ${raw}`)
    }
    case 'background-color': {
      const c = colorField(v())
      return c ? { background: { color: c } } : {}
    }
    case 'background-image':
      return v() === 'none' ? 'ignore' : parseGradient(v())
    case 'box-shadow':
      if (raw.includes('var(--tw-')) return 'ignore' // composed from the --tw-* parts below
      return { shadow: parseShadows(v()).filter(hasVisibleShadow) }
    case 'opacity':
      return { opacity: toNumber(v()) }
    case 'color': {
      const c = colorField(v())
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
      return { nowrap: pick(v(), { nowrap: true, normal: false }) }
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
    case 'pointer-events':
      return { pointerEventsNone: pick(v(), { none: true, auto: false }) }
    case 'visibility':
      return { visibilityHidden: pick(v(), { hidden: true, visible: false }) }
    case 'filter':
      return raw.includes('var(--tw-') || raw.trim() === 'none' ? 'ignore' : unsupported(raw)
    case 'object-fit':
      return { objectFitCover: pick(v(), { cover: true, contain: false, fill: false, none: false, 'scale-down': false }) }
    case 'z-index':
      return { zIndex: Math.round(toNumber(v())) }
    case 'translate':
      return raw.includes('var(--tw-translate') ? 'ignore' : unsupported(raw)
    case '-webkit-app-region':
      return { appRegion: pick(v(), { drag: 'drag', 'no-drag': 'noDrag' }) }
    case 'user-select':
      return { selectText: pick(v(), { text: true, none: false, auto: false }) }
    case '-webkit-user-select':
      return 'ignore' // vendor twin of user-select
    case '--tw-shadow':
      return { shadow: parseShadows(v()).filter(hasVisibleShadow) }
    case '--tw-ring-shadow': {
      const [ring] = parseShadows(v())
      return { ringWidth: ring.spread }
    }
    case '--tw-ring-color': {
      const c = colorField(v())
      return c ? { ringColor: c } : {}
    }
    case '--tw-grayscale': {
      const m = v().match(/^grayscale\((.*)\)$/i)
      return { grayscale: m && m[1].trim() ? toNumber(m[1]) : 1 }
    }
    case '--tw-translate-y': {
      const q = evalLength(v())
      if (q.unit === '%') return { translateYPct: round4(q.n) }
      throw new UnsupportedValue(`translate-y must be a percentage: ${raw}`)
    }
    default:
      throw new UnsupportedValue(`unsupported property ${prop}`)
  }
}

const hasVisibleShadow = (s: DeclJson): boolean => (s.color as Rgba)[3] > 0

function unsupported(raw: string): never {
  throw new UnsupportedValue(`unsupported ${raw}`)
}

function camel(prop: string): string {
  return prop.replace(/-([a-z])/g, (_, c: string) => c.toUpperCase())
}

/** Tailwind custom properties that carry styling nothing here maps; all other `--tw-*` are helpers. */
const DROPPED_TW_VARS =
  /^--tw-(?:shadow-color|inset-|ring-offset-|ring-inset|inset-ring|blur|brightness|contrast|hue-rotate|invert|saturate|sepia|drop-shadow|translate-x|scale|rotate|skew)/

/** Turns one rule's declarations into Decl fields; unsupported ones are returned as `dropped`. */
function declare(
  props: [string, string][],
  theme: ThemeLookup,
  lineHeightInPx: boolean
): { decl: DeclJson; dropped: string[] } {
  const decl: DeclJson = {}
  const dropped: string[] = []
  const ctx: Ctx = {
    theme,
    isLeading: props.some(([p]) => p === '--tw-leading'),
    fontSizePx: undefined
  }
  if (lineHeightInPx) {
    const fs = props.filter(([p]) => p === 'font-size').pop()
    if (fs) {
      try {
        ctx.fontSizePx = toPx(resolveVars(fs[1], theme))
      } catch {
        // an unsupported font-size is reported when its own declaration is mapped
      }
    }
  }
  for (const [prop, raw] of props) {
    if (prop.startsWith('--') && !MAPPED_VARS.has(prop)) {
      // Other --tw-* are helper variables of a property mapped elsewhere (--tw-leading, ...).
      if (!prop.startsWith('--tw-') || DROPPED_TW_VARS.test(prop)) dropped.push(`${prop}: ${raw}`)
      continue
    }
    try {
      const fields = mapDeclaration(prop, raw, ctx)
      if (fields !== 'ignore') Object.assign(decl, fields)
      if (prop === 'flex') {
        // Decl has no flex-basis: `flex: 1` means a 0% basis, which is lost; say so.
        const t = splitTop(resolveVars(raw, theme).trim().toLowerCase(), ' ')
        const basis = t[0] === 'none' || t[0] === 'auto' ? undefined : t.length <= 2 && /^[\d.]+$/.test(t[t.length - 1]) ? '0%' : t[2]
        if (basis !== undefined && basis !== 'auto') {
          dropped.push(`flex-basis: ${basis} (from flex: ${raw})`)
        }
      }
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
  '--tw-translate-y'
])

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

/** Lowers `@apply` and plain declarations of the entry's `body` / `#root` rules to a Decl. */
function compileRoot(
  cssText: string,
  ds: Awaited<ReturnType<typeof __unstable__loadDesignSystem>>,
  theme: ThemeLookup,
  dropped: Dropped[]
): DeclJson {
  const rules: Block[] = []
  const walk = (blocks: Block[]): void => {
    for (const b of blocks) {
      if (b.prelude.startsWith('@layer') && b.children) walk(b.children)
      else if (!b.children || CONFIG_AT_RULES.test(b.prelude)) continue
      else if (b.prelude.startsWith('@')) {
        dropped.push({ candidate: b.prelude.replace(/\s+/g, ' '), declaration: '(at-rule block)' })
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
    const r = declare([p], theme, false)
    Object.assign(root, r.decl)
    for (const declaration of r.dropped) dropped.push({ candidate: labels[i], declaration })
  })
  return root
}

export async function compileClasses(
  cssEntry: string,
  cssText: string,
  candidates: string[]
): Promise<{ table: StyleTableJson; dropped: Dropped[]; cssDropped: Dropped[] }> {
  const ds = await __unstable__loadDesignSystem(cssText, { base: dirname(cssEntry) })
  const theme: ThemeLookup = (name) => ds.resolveThemeValue(name)
  const dropped: Dropped[] = []
  const classes: Record<string, ClassEntry> = {}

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
      classes[candidate] = { variant, order, decl: { display: 'none' } }
      return
    }
    const { decl, dropped: drops } = declare(declarationsOf(css), theme, true)
    classes[candidate] = { variant, order, decl }
    for (const declaration of new Set(drops)) dropped.push({ candidate, declaration })
  })

  // The tail of `dropped` comes from the entry stylesheet's own rules, not from scanned classes.
  const cssStart = dropped.length
  const root = compileRoot(cssText, ds, theme, dropped)
  return { table: { classes, root }, dropped, cssDropped: dropped.slice(cssStart) }
}
