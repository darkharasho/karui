// The app's `::-webkit-scrollbar` rules, for the scrollbars KarUI draws. Only the unqualified
// scrollbar's size and its thumb's look are read; what is not given here, the host fills in.

import { liveColor, type ColorJson, type ColorScope } from './liveColor.ts'
import { parseDeclaration, resolveVars, splitTop, toPx, UnsupportedValue, type Block } from './cssValue.ts'

export interface ScrollbarJson {
  width?: number
  height?: number
  /** The thumb's `background` and `borderRadius`. */
  thumb?: { background?: { color: ColorJson }; borderRadius?: number }
  /** The width of the thumb's transparent border. */
  thumbInset?: number
}

const BAR = '::-webkit-scrollbar'
const THUMB = '::-webkit-scrollbar-thumb'
/** The selectors read here, exactly: every other scrollbar rule is outside the subset. */
export const SCROLLBAR_SELECTORS: readonly string[] = [BAR, THUMB]

/** The width of a `<px> solid <transparent>` border. */
function clearBorder(raw: string, scope: ColorScope): number {
  const tokens = splitTop(resolveVars(raw, scope.theme), ' ')
  const rest = tokens.filter((t) => t !== 'solid')
  if (tokens.length !== 3 || rest.length !== 2) throw new UnsupportedValue(`border ${raw}`)
  const [width, colour] = /^[\d.]/.test(rest[0]) ? rest : [rest[1], rest[0]]
  const c = liveColor(colour, scope)
  if (!Array.isArray(c) || c[3] !== 0) throw new UnsupportedValue(`border ${raw}`)
  return toPx(width)
}

/** Lowers the rules of `SCROLLBAR_SELECTORS`; `drop` takes each declaration that is not read. */
export function compileScrollbar(
  rules: Block[],
  scope: ColorScope,
  drop: (candidate: string, declaration: string) => void
): ScrollbarJson | undefined {
  const out: ScrollbarJson = {}
  const thumb: NonNullable<ScrollbarJson['thumb']> = {}
  // A border is read only if the background is also clipped to the content box.
  let border: { raw: string; declaration: string } | undefined
  let clipped = false
  for (const rule of rules) {
    const selector = rule.prelude.trim()
    for (const item of rule.children ?? []) {
      const d = item.children ? null : parseDeclaration(item.prelude)
      if (!d) {
        drop(selector, item.children ? `${item.prelude} { ... } (nested rule)` : item.prelude)
        continue
      }
      const [prop, raw] = d
      try {
        if (selector === BAR && (prop === 'width' || prop === 'height')) out[prop] = toPx(resolveVars(raw, scope.theme))
        else if (selector === THUMB && (prop === 'background' || prop === 'background-color')) {
          const color = liveColor(raw, scope)
          if (color === 'current') throw new UnsupportedValue(raw)
          thumb.background = { color }
        } else if (selector === THUMB && prop === 'border-radius') {
          // Capped as a class's radius is: `calc(infinity * 1px)` is a pill.
          thumb.borderRadius = Math.min(toPx(resolveVars(raw, scope.theme)), 9999)
        } else if (selector === THUMB && prop === 'border') border = { raw, declaration: item.prelude }
        else if (selector === THUMB && prop === 'background-clip' && raw === 'content-box') clipped = true
        else drop(selector, item.prelude)
      } catch (e) {
        if (!(e instanceof UnsupportedValue)) throw e
        drop(selector, item.prelude)
      }
    }
  }
  if (border) {
    try {
      if (!clipped) throw new UnsupportedValue('border without content-box')
      out.thumbInset = clearBorder(border.raw, scope)
    } catch (e) {
      if (!(e instanceof UnsupportedValue)) throw e
      drop(THUMB, border.declaration)
    }
  }
  if (Object.keys(thumb).length > 0) {
    out.thumb = thumb
    // A thumb of the app's own with no border is not inset, whatever the host's default is.
    out.thumbInset ??= 0
  }
  return Object.keys(out).length > 0 ? out : undefined
}
