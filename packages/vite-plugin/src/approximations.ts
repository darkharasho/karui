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
  { match: (d) => /^(?:[\w-]+:)*ring(?:-(?!offset|inset)[\w.[\]%#-]+(?:\/[\w.[\]%]+)?)?$/.test(d), note: 'spread shadow' }
]

export function approximationOf(item: { candidate: string; declaration: string }): string | undefined {
  for (const a of APPROXIMATED) if (a.match(item.declaration) || a.match(item.candidate)) return a.note
  return undefined
}
