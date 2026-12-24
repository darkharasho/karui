// The CSS features the KarUI build accepts with a fixed approximation (D1 of the M2 constraints).
// Anything else GPUI cannot render is a build error in strict mode (spec 5.5). Approximated items
// are still listed in karui-styles.report.txt, under `approximated:`.
//
// `match` is tested against a dropped item's declaration text (`prop: value`) and against its
// candidate (a Tailwind class, or the selector / at-rule prelude of a main.css rule).

export const APPROXIMATED: { match: (decl: string) => boolean; note: string }[] = [
  { match: (d) => /^(?:-webkit-)?backdrop-filter\s*:/.test(d) || /^(?:[\w-]+:)*backdrop-blur(?:-|$)/.test(d), note: 'none' },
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
  { match: (d) => /::-webkit-scrollbar/.test(d), note: 'ignored' },
  { match: (d) => /^(?:-webkit-|-moz-(?:osx-)?)font-smoothing\s*:/.test(d) || /^(?:[\w-]+:)*antialiased$/.test(d), note: 'ignored' },
  { match: (d) => /^@media\b.*\bprefers-reduced-motion\b/.test(d), note: 'never matches' },
  { match: (d) => /^(?:[\w-]+:)*-?translate-[xy]-[\w.[\]%/-]+$/.test(d), note: 'relative offset' },
  { match: (d) => /^(?:[\w-]+:)*ring(?:-(?!offset|inset)[\w.[\]%#-]+(?:\/[\w.[\]%]+)?)?$/.test(d), note: 'spread shadow' },
  // Task 6 controller rulings: features with nothing to draw in a GPUI window.
  { match: (d) => /^--tw-blur\s*:/.test(d) || /^(?:[\w-]+:)*blur(?:-[\w.[\]%-]+)?$/.test(d), note: 'none (filter blur)' },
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
  { match: (d) => /^list-style-type\s*:\s*none$/.test(d) || /^(?:[\w-]+:)*list-none$/.test(d), note: 'none (no marker is the default)' }
]

export function approximationOf(item: { candidate: string; declaration: string }): string | undefined {
  for (const a of APPROXIMATED) if (a.match(item.declaration) || a.match(item.candidate)) return a.note
  return undefined
}
