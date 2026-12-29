// The CSS features the KarUI build accepts with a fixed approximation (D1 of the M2 constraints).
// Anything else GPUI cannot render is a build error in strict mode (spec 5.5). Approximated items
// are still listed in karui-styles.report.txt, under `approximated:`.
//
// `match` is tested against a dropped item's declaration text (`prop: value`) and against its
// candidate (a Tailwind class, or the selector / at-rule prelude of a main.css rule). `item`, when
// given instead, is tested against the pair: a ruling scoped to one selector and declaration.

import { SCROLLBAR_SELECTORS } from './scrollbar.ts'

type Item = { candidate: string; declaration: string }

export const APPROXIMATED: ({ match: (decl: string) => boolean; note: string } | { item: (i: Item) => boolean; note: string })[] = [
  {
    match: (d) =>
      /^scale\s*:/.test(d) ||
      /^--tw-scale-[xyz]\s*:/.test(d) ||
      /^(?:[\w-]+:)*-?scale-(?:x-|y-|z-)?[\w.[\]%-]+$/.test(d) ||
      /^transform\s*:\s*(?:scale(?:3d|[XYZ])?\([^)]*\)\s*)+$/.test(d),
    note: 'none'
  },
  { match: (d) => /^text-shadow\s*:/.test(d) || /^(?:[\w-]+:)*(?:text-shadow(?:-|$)|\[text-shadow:)/.test(d), note: 'none' },
  { match: (d) => /^letter-spacing\s*:/.test(d) || /^(?:[\w-]+:)*tracking-[\w.[\]%-]+$/.test(d), note: 'none (GPUI has no letter spacing)' },
  // The unqualified scrollbar and thumb rules are read (scrollbar.ts): what is dropped from them
  // is unsupported like any other declaration.
  {
    item: (i) => !SCROLLBAR_SELECTORS.includes(i.candidate) && /::-webkit-scrollbar/.test(`${i.candidate} ${i.declaration}`),
    note: 'ignored'
  },
  { match: (d) => /^(?:-webkit-|-moz-(?:osx-)?)font-smoothing\s*:/.test(d) || /^(?:[\w-]+:)*antialiased$/.test(d), note: 'ignored' },
  // `reduce` never matches; `no-preference` (motion-safe:) always does, so it is compiled instead.
  { match: (d) => /^@media\b.*\bprefers-reduced-motion\s*:\s*reduce\b/.test(d), note: 'never matches' },
  { match: (d) => /^(?:[\w-]+:)*-?translate-[xy]-[\w.[\]%/-]+$/.test(d), note: 'relative offset' },
  { match: (d) => /^(?:[\w-]+:)*ring(?:-(?!offset|inset)[\w.[\]%#-]+(?:\/[\w.[\]%]+)?)?$/.test(d), note: 'spread shadow' },
  // Task 6 controller rulings: features with nothing to draw in a GPUI window.
  { match: (d) => /^isolation\s*:\s*isolate$/.test(d) || /^(?:[\w-]+:)*isolate$/.test(d), note: 'none (GPUI paints in tree order)' },
  {
    match: (d) => /^overscroll-behavior(?:-[xy])?\s*:\s*contain$/.test(d) || /^(?:[\w-]+:)*overscroll-(?:[xy]-)?contain$/.test(d),
    note: 'none (no scroll chaining)'
  },
  { match: (d) => /^resize\s*:\s*(?:both|none)$/.test(d) || /^(?:[\w-]+:)*resize(?:-none)?$/.test(d), note: 'none (no resize handle)' },
  {
    match: (d) => /^text-underline-offset\s*:/.test(d) || /^(?:[\w-]+:)*underline-offset-[\w.[\]%-]+$/.test(d),
    note: 'none (GPUI underlines at a fixed offset)'
  },
  { match: (d) => /^list-style-type\s*:\s*none$/.test(d) || /^(?:[\w-]+:)*list-none$/.test(d), note: 'none (no marker is the default)' },
  // Task 8 controller rulings: main.css rules a KarUI window already behaves like.
  { item: (i) => i.candidate === 'html' && i.declaration === 'height: 100%', note: 'none (the root fills the window)' },
  {
    item: (i) => i.candidate === 'input, textarea' && i.declaration === 'user-select: text',
    note: 'none (text fields are selectable natively)'
  }
]

export function approximationOf(item: Item): string | undefined {
  for (const a of APPROXIMATED) {
    if ('item' in a ? a.item(item) : a.match(item.declaration) || a.match(item.candidate)) return a.note
  }
  return undefined
}
