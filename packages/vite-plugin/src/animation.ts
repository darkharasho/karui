// Transitions, animations and `@keyframes` (Task 8): the `transition` / `animation` Decl fields and
// the table's `keyframes`. The host animates opacity, colours, width and a relative offset, and
// rotates SVGs; a keyframe `scale` is approximated away (D1). Everything else is unsupported.

import { transform } from 'lightningcss'
import { approximationOf } from './approximations.ts'
import { parseBlocks, parseDeclaration, round4, splitTop, toNumber, toPx, UnsupportedValue, type Block } from './cssValue.ts'

export type Ease = 'linear' | 'ease' | 'ease-in' | 'ease-out' | 'ease-in-out'
export type TransitionProp = 'opacity' | 'color' | 'backgroundColor' | 'borderColor' | 'width' | 'offset'
export interface TransitionJson {
  props?: TransitionProp[]
  ms?: number
  ease?: Ease
}
export interface AnimationJson {
  name: string
  ms: number
  iterations: number | 'infinite'
  ease: Ease
}
export interface KeyframeJson {
  /** 0..1 along one iteration. */
  at: number
  opacity?: number
  offsetX?: number
  offsetY?: number
  /** Degrees, clockwise. */
  rotate?: number
}

const KEYWORDS: Ease[] = ['linear', 'ease', 'ease-in', 'ease-out', 'ease-in-out']

/** `cubic-bezier()` curves the host draws as a keyword: CSS's own, and Tailwind's `--ease-in`,
 * `--ease-out`, `--ease-in-out` (also `--default-transition-timing-function`) and `animate-pulse`'s,
 * which are within 0.02 of the keyword's control points. */
const BEZIERS: Record<string, Ease> = {
  '0,0,1,1': 'linear',
  '0.25,0.1,0.25,1': 'ease',
  '0.42,0,1,1': 'ease-in',
  '0,0,0.58,1': 'ease-out',
  '0.42,0,0.58,1': 'ease-in-out',
  '0.4,0,1,1': 'ease-in',
  '0,0,0.2,1': 'ease-out',
  '0.4,0,0.2,1': 'ease-in-out',
  '0.4,0,0.6,1': 'ease-in-out'
}

export function parseEase(value: string): Ease {
  const v = value.trim().toLowerCase()
  if ((KEYWORDS as string[]).includes(v)) return v as Ease
  const m = v.match(/^cubic-bezier\((.*)\)$/)
  if (m) {
    const key = m[1]
      .split(',')
      .map((n) => String(parseFloat(n)))
      .join(',')
    const e = BEZIERS[key]
    if (e) return e
  }
  throw new UnsupportedValue(`timing function ${value}`)
}

const isTime = (t: string): boolean => /^-?[\d.]+m?s$/i.test(t.trim())
const isEase = (t: string): boolean => {
  try {
    parseEase(t)
    return true
  } catch {
    return /^cubic-bezier\(/i.test(t.trim()) || /^steps\(/i.test(t.trim()) || /^step-(?:start|end)$/i.test(t.trim())
  }
}

/** A `<time>` in whole milliseconds. */
export function toMs(value: string): number {
  const m = value.trim().match(/^(-?[\d.]+)(ms|s)$/i)
  if (!m) throw new UnsupportedValue(`not a time: ${value}`)
  const ms = parseFloat(m[1]) * (m[2].toLowerCase() === 's' ? 1000 : 1)
  if (!(ms >= 0)) throw new UnsupportedValue(`negative time ${value}`)
  return Math.round(ms)
}

/** A list property (`150ms, 150ms`) the host keeps one value of: all entries must agree. */
function single(value: string): string {
  const parts = splitTop(value, ',').map((p) => p.trim())
  if (parts.some((p) => p !== parts[0])) throw new UnsupportedValue(`per-property values ${value}`)
  return parts[0]
}

/** CSS transition properties to what the host can transition; the others are ignored as long as
 * one of the list is left (Tailwind's `transition-colors` also names outline-color, fill, ...). */
const TRANSITIONABLE: Record<string, TransitionProp[]> = {
  opacity: ['opacity'],
  color: ['color'],
  'background-color': ['backgroundColor'],
  'border-color': ['borderColor'],
  width: ['width'],
  translate: ['offset'],
  all: ['opacity', 'color', 'backgroundColor', 'borderColor', 'width', 'offset']
}

/** One transition declaration as the `transition` field's part, `'ignore'`, or throws. */
export function mapTransition(prop: string, value: string): { transition: TransitionJson } | 'ignore' {
  switch (prop) {
    case 'transition-property': {
      const names = splitTop(value, ',').map((p) => p.trim().toLowerCase())
      if (names.length === 1 && names[0] === 'none') return { transition: { props: [] } }
      const props = [...new Set(names.flatMap((n) => TRANSITIONABLE[n] ?? []))]
      if (props.length === 0) throw new UnsupportedValue(`no transitionable property in ${value}`)
      return { transition: { props } }
    }
    case 'transition-duration':
      return { transition: { ms: toMs(single(value)) } }
    case 'transition-timing-function':
      return { transition: { ease: parseEase(single(value)) } }
    case 'transition-delay':
      if (toMs(single(value)) === 0) return 'ignore'
      throw new UnsupportedValue(`transition-delay ${value}`)
    case 'transition-behavior':
      return 'ignore'
    default:
      throw new UnsupportedValue(`unsupported property ${prop}`)
  }
}

/** The `animation` shorthand (one animation) as the `animation` field. `hasKeyframes` says
 * whether a usable `@keyframes` rule of that name exists. */
export function mapAnimation(value: string, hasKeyframes: (name: string) => boolean): { animation: AnimationJson } {
  if (splitTop(value, ',').length !== 1) throw new UnsupportedValue(`several animations: ${value}`)
  let ms: number | undefined
  let ease: Ease = 'ease'
  let iterations: number | 'infinite' = 1
  let name: string | undefined
  for (const tok of splitTop(value.trim(), ' ').filter(Boolean)) {
    const t = tok.toLowerCase()
    if (isTime(t)) {
      if (ms === undefined) ms = toMs(t)
      else if (toMs(t) !== 0) throw new UnsupportedValue(`animation-delay ${tok}`)
    } else if (isEase(t)) {
      ease = parseEase(t)
    } else if (t === 'infinite') {
      iterations = 'infinite'
    } else if (/^[\d.]+$/.test(t)) {
      const n = parseFloat(t)
      if (!Number.isInteger(n) || n < 1) throw new UnsupportedValue(`animation-iteration-count ${tok}`)
      iterations = n
    } else if (t === 'normal' || t === 'running') {
      // the defaults
    } else if (/^(?:none|alternate|alternate-reverse|reverse|forwards|backwards|both|paused)$/.test(t) || name !== undefined) {
      throw new UnsupportedValue(`animation ${tok}`)
    } else {
      name = tok
    }
  }
  if (name === undefined || !ms) throw new UnsupportedValue(`animation without a name or duration: ${value}`)
  if (!hasKeyframes(name)) throw new UnsupportedValue(`no usable @keyframes ${name}`)
  return { animation: { name, ms, iterations, ease } }
}

/** An `<angle>` in degrees. */
function toDeg(value: string): number {
  const m = value.trim().match(/^(-?[\d.]+)(deg|turn|rad|grad)?$/i)
  if (!m || (m[2] === undefined && parseFloat(m[1]) !== 0)) throw new UnsupportedValue(`not an angle: ${value}`)
  const n = parseFloat(m[1])
  const unit = (m[2] ?? 'deg').toLowerCase()
  return round4(unit === 'turn' ? n * 360 : unit === 'rad' ? (n * 180) / Math.PI : unit === 'grad' ? n * 0.9 : n)
}

/** One keyframe declaration into `frame`; returns the declaration texts it could not map. */
function keyframeDeclaration(prop: string, value: string, frame: KeyframeJson): string[] {
  const set = (fields: Partial<KeyframeJson>): string[] => {
    Object.assign(frame, fields)
    return []
  }
  try {
    switch (prop) {
      case 'opacity':
        return set({ opacity: toNumber(value) })
      case 'translate': {
        const [x, y = '0'] = splitTop(value, ' ')
        if (splitTop(value, ' ').length > 2) throw new UnsupportedValue('translate z')
        return set({ offsetX: toPx(x), offsetY: toPx(y) })
      }
      case 'rotate':
        return set({ rotate: toDeg(value) })
      case 'transform': {
        // Each function on its own: translate and rotate are mapped, the rest is reported.
        const left: string[] = []
        for (const fn of splitTop(value, ' ').filter(Boolean)) {
          const m = fn.match(/^([a-zA-Z0-9]+)\((.*)\)$/)
          const args = m ? splitTop(m[2], ',').map((a) => a.trim()) : []
          const name = m?.[1].toLowerCase()
          try {
            if (name === 'translatex' && args.length === 1) Object.assign(frame, { offsetX: toPx(args[0]) })
            else if (name === 'translatey' && args.length === 1) Object.assign(frame, { offsetY: toPx(args[0]) })
            else if (name === 'translate' && args.length >= 1 && args.length <= 2) {
              Object.assign(frame, { offsetX: toPx(args[0]), offsetY: toPx(args[1] ?? '0') })
            } else if ((name === 'rotate' || name === 'rotatez') && args.length === 1) Object.assign(frame, { rotate: toDeg(args[0]) })
            else left.push(fn)
          } catch (e) {
            if (!(e instanceof UnsupportedValue)) throw e
            left.push(fn)
          }
        }
        return left.length ? [`transform: ${left.join(' ')}`] : []
      }
      default:
        return [`${prop}: ${value}`]
    }
  } catch (e) {
    if (!(e instanceof UnsupportedValue)) throw e
    return [`${prop}: ${value}`]
  }
}

/** A keyframe selector (`from`, `to`, `40%`) as 0..1. */
function keyframeAt(selector: string): number {
  const s = selector.trim().toLowerCase()
  if (s === 'from') return 0
  if (s === 'to') return 1
  const m = s.match(/^([\d.]+)%$/)
  if (!m || parseFloat(m[1]) > 100) throw new UnsupportedValue(`keyframe selector ${selector}`)
  return round4(parseFloat(m[1]) / 100)
}

/**
 * One `@keyframes` rule (CSS text, normalised by lightningcss first) as its frames, sorted by
 * `at` (frames at the same offset merged, the later winning), and the declarations it dropped.
 * `usable` is false when a dropped declaration is not an approximation: the host gets no frames.
 */
export function compileKeyframes(name: string, css: string): { frames: KeyframeJson[]; dropped: string[]; usable: boolean } {
  const code = transform({ filename: 'keyframes.css', code: Buffer.from(css) }).code.toString()
  const rule = parseBlocks(code).find((b) => b.prelude.startsWith('@keyframes'))
  const byAt = new Map<number, KeyframeJson>()
  const dropped: string[] = []
  for (const block of rule?.children ?? []) {
    if (!block.children) continue
    let ats: number[]
    try {
      ats = splitTop(block.prelude, ',').map(keyframeAt)
    } catch {
      dropped.push(`${block.prelude} { ... } (keyframe selector)`)
      continue
    }
    for (const at of ats) {
      const frame = byAt.get(at) ?? { at }
      byAt.set(at, frame)
      for (const item of block.children) {
        const d = item.children ? null : parseDeclaration(item.prelude)
        if (!d) {
          dropped.push(item.prelude)
          continue
        }
        for (const text of keyframeDeclaration(d[0], d[1], frame)) if (!dropped.includes(text)) dropped.push(text)
      }
    }
  }
  const frames = [...byAt.values()].filter((f) => Object.keys(f).length > 1).sort((a, b) => a.at - b.at)
  const usable = dropped.every((declaration) => approximationOf({ candidate: `@keyframes ${name}`, declaration }) !== undefined)
  return { frames, dropped, usable }
}

/** Tailwind's design-system AST (`theme.getKeyframes()`) back to CSS text. */
export function astToCss(node: { kind: string; name?: string; params?: string; selector?: string; property?: string; value?: string; important?: boolean; nodes?: unknown[] }): string {
  const kids = (): string => (node.nodes ?? []).map((n) => astToCss(n as typeof node)).join(' ')
  switch (node.kind) {
    case 'at-rule':
      return `${node.name} ${node.params ?? ''} { ${kids()} }`
    case 'rule':
      return `${node.selector} { ${kids()} }`
    case 'declaration':
      return `${node.property}: ${node.value}${node.important ? ' !important' : ''};`
    default:
      return ''
  }
}

/** The `@keyframes` rules of a stylesheet (at its top level or in an `@layer`), by name, as text. */
export function keyframesIn(blocks: Block[], out = new Map<string, string>()): Map<string, string> {
  const text = (b: Block): string =>
    b.children ? `${b.prelude} { ${b.children.map(text).join(' ')} }` : `${b.prelude};`
  for (const b of blocks) {
    if (!b.children) continue
    const m = b.prelude.match(/^@keyframes\s+(\S+)$/)
    if (m) out.set(m[1], text(b))
    else if (b.prelude.startsWith('@layer')) keyframesIn(b.children, out)
  }
  return out
}
