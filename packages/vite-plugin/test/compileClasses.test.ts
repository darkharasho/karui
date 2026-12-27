import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { beforeAll, describe, expect, it } from 'vitest'
import { approximationOf } from '../src/approximations.ts'
import { compileClasses } from '../src/compileClasses.ts'
import { hmlGridClasses } from './hmlGridClasses.ts'

type Table = Awaited<ReturnType<typeof compileClasses>>

const HML_DIR = process.env.HML_DIR
const entry = HML_DIR ? join(HML_DIR, 'src/renderer/src/assets/main.css') : ''
let out: Table

const INK = [0.0588, 0.098, 0.1137, 1]

/** An HML-dependent test: prints SKIPPED without HML_DIR, and fails instead under KARUI_REQUIRE_HML=1. */
function hmlIt(name: string, fn: () => void | Promise<void>): void {
  it(name, async () => {
    if (!HML_DIR) {
      if (process.env.KARUI_REQUIRE_HML === '1') throw new Error('HML_DIR not set (KARUI_REQUIRE_HML=1)')
      console.log('SKIPPED: HML_DIR not set')
      return
    }
    await fn()
  })
}

const cls = (name: string) => {
  const e = out.table.classes[name]
  expect(e, `no table entry for ${name}`).toBeDefined()
  return e
}
const decl = (name: string) => cls(name).decl as Record<string, any>
/** A colour as [r,g,b,a]: a live `{var, fallback, alpha?}` form reads as its fallback. */
const rgba = (c: any): number[] => {
  if (Array.isArray(c) || typeof c?.fallback !== 'string') return c
  const h = c.fallback.slice(1)
  const v = [0, 2, 4, 6].map((i) => parseInt(h.slice(i, i + 2), 16) / 255)
  return [v[0], v[1], v[2], v[3] * (c.alpha ?? 1)]
}
const near = (colour: any, want: number[], tol = 0.002) => {
  const got = rgba(colour)
  expect(got).toHaveLength(want.length)
  want.forEach((w, i) => expect(Math.abs(got[i] - w)).toBeLessThan(tol))
}

describe('compileClasses (HML main.css)', () => {
  beforeAll(async () => {
    if (!HML_DIR) return
    const candidates = [
      ...hmlGridClasses,
      'leading-snug',
      'px-3',
      'pl-0',
      'text-white',
      'ring-1',
      'ring-line',
      'group-hover:ring-ember/70',
      'disabled:hover:bg-transparent',
      'size-3.5',
      'h-[38px]',
      'text-sm',
      'text-3xl',
      'text-[8px]',
      'leading-[18px]',
      'leading-6',
      'hover:bg-raised',
      'flex',
      'tracking-tight',
      'shadow-[0_16px_40px_-12px_rgba(0,0,0,0.7)]',
      'line-clamp-2',
      'grid-cols-2'
    ]
    out = await compileClasses(entry, readFileSync(entry, 'utf8'), candidates)
  })

  hmlIt('flex', () => expect(decl('flex')).toEqual({ display: 'flex' }))
  hmlIt('px-6', () => {
    expect(decl('px-6')).toEqual({ paddingLeft: { px: 24 }, paddingRight: { px: 24 } })
  })
  hmlIt('size-3.5', () => {
    expect(decl('size-3.5')).toEqual({ width: { px: 14 }, height: { px: 14 } })
  })
  hmlIt('h-[38px]', () => expect(decl('h-[38px]')).toEqual({ height: { px: 38 } }))
  hmlIt('text-sm', () => {
    // A unitless line-height stays a ratio (1.25 / 0.875), as CSS computes and inherits it.
    expect(decl('text-sm')).toEqual({ fontSize: 14, lineHeight: { pct: 142.85714286 } })
  })
  hmlIt('text-3xl then text-[8px] keeps the ratio for the later size', () => {
    expect(decl('text-3xl')).toEqual({ fontSize: 30, lineHeight: { pct: 120 } })
    expect(decl('text-[8px]')).toEqual({ fontSize: 8 })
    // Tailwind's CSS order: the size-only rule comes later, so its font size wins and the
    // line-height of text-3xl still applies to it.
    expect(cls('text-3xl').order).toBeLessThan(cls('text-[8px]').order)
  })
  hmlIt('a px line-height stays px', () => {
    expect(decl('leading-[18px]')).toEqual({ leading: { px: 18 } })
    expect(decl('leading-6')).toEqual({ leading: { px: 24 } })
  })
  hmlIt('leading-snug', () => expect(decl('leading-snug')).toEqual({ leading: { pct: 137.5 } }))
  hmlIt('bg-ink', () => near(decl('bg-ink').background.color, INK))
  hmlIt('bg-ink/85', () => near(decl('bg-ink/85').background.color, [...INK.slice(0, 3), 0.85]))
  hmlIt('text-white', () => expect(decl('text-white').color).toEqual([1, 1, 1, 1]))
  hmlIt('ring-1', () => expect(decl('ring-1')).toEqual({ ringWidth: 1 }))
  hmlIt('ring-line', () => near(decl('ring-line').ringColor, [0.1608, 0.251, 0.2902, 1])) // #29404a
  hmlIt('group-hover:ring-ember/70', () => {
    expect(cls('group-hover:ring-ember/70').variant).toBe('group-hover')
    near(decl('group-hover:ring-ember/70').ringColor, [1, 0.6039, 0.2353, 0.7]) // #ff9a3c at 70%
  })
  hmlIt('hover:bg-raised', () => expect(cls('hover:bg-raised').variant).toBe('hover'))
  hmlIt('disabled:hover:bg-transparent', () => {
    expect(cls('disabled:hover:bg-transparent').variant).toBe('disabled-hover')
    expect(decl('disabled:hover:bg-transparent').background.color[3]).toBe(0)
  })
  hmlIt('grid-cols auto-fill', () => {
    expect(decl('grid-cols-[repeat(auto-fill,minmax(148px,1fr))]')).toEqual({
      gridCols: { autoFill: { minPx: 148 } }
    })
  })
  hmlIt('-translate-y-1/2', () => expect(decl('-translate-y-1/2')).toEqual({ translateYPct: -50 }))
  hmlIt('aspect-[3/4]', () => expect(decl('aspect-[3/4]')).toEqual({ aspectRatio: 0.75 }))
  hmlIt('line-clamp-2', () => expect(decl('line-clamp-2').lineClamp).toBe(2))
  hmlIt('linear gradient', () => {
    const [g, ...rest] = decl('bg-[linear-gradient(160deg,#1f3a43,#132329)]').backgroundImage
    expect(rest).toEqual([])
    expect(g.angle).toBe(160)
    expect(g.stops.map((s: any) => s.at)).toEqual([0, 100])
    near(g.stops[0].color, [0.1216, 0.2275, 0.2627, 1])
    near(g.stops[1].color, [0.0745, 0.1373, 0.1608, 1])
  })
  hmlIt('arbitrary shadow', () => {
    const [s, ...rest] = decl('shadow-[0_16px_40px_-12px_rgba(0,0,0,0.7)]').shadow
    expect(rest).toEqual([])
    expect([s.x, s.y, s.blur, s.spread]).toEqual([0, 16, 40, -12])
    near(s.color, [0, 0, 0, 0.7], 0.0001)
  })
  hmlIt('shadow preset', () => {
    const list = decl('shadow').shadow
    expect(list).toHaveLength(2)
    expect(list[0]).toMatchObject({ x: 0, y: 1, blur: 3, spread: 0 })
  })
  hmlIt('app region', () => {
    expect(decl('[-webkit-app-region:drag]')).toEqual({ appRegion: 'drag' })
    expect(decl('[-webkit-app-region:no-drag]')).toEqual({ appRegion: 'noDrag' })
  })
  hmlIt('misc families', () => {
    expect(decl('place-items-center')).toEqual({ alignItems: 'center', justifyContent: 'center' })
    expect(decl('select-text')).toEqual({ selectText: true })
    expect(decl('grayscale-[0.7]')).toEqual({ grayscale: 0.7 })
    expect(decl('grid-cols-2')).toEqual({ gridCols: { repeat: 2 } })
    expect(decl('rounded-full')).toEqual({ radius: 9999 })
    expect(decl('group')).toEqual({})
    expect(cls('group').group).toBe(true)
  })
  hmlIt('sr-only compiles to srOnly', () => {
    expect(decl('sr-only')).toEqual({ srOnly: true })
  })
  hmlIt('tracking-tight', () => {
    expect(decl('tracking-tight')).toEqual({})
    expect(out.dropped).toContainEqual(
      expect.objectContaining({ candidate: 'tracking-tight', declaration: expect.stringContaining('letter-spacing') })
    )
  })
  hmlIt('order_follows_tailwind', () => {
    expect(cls('px-3').order).toBeLessThan(cls('pl-0').order)
  })
  hmlIt('root_from_main_css', () => {
    const root = out.table.root as Record<string, any>
    near(root.background.color, INK)
    near(root.color, [0.8902, 0.9255, 0.9137, 1]) // #e3ece9
    expect(root.fontSize).toBe(14)
    expect(root.fontFamily[0]).toBe('Inter Variable')
    expect(root.lineHeight).toEqual({ pct: 145 })
    expect(root.height).toEqual({ pct: 100 })
  })
  hmlIt('every_grid_class_compiles', () => {
    const missing = hmlGridClasses.filter((c) => !out.table.classes[c])
    expect(missing).toEqual([])
  })
  hmlIt('grid snapshot is current (regenerate with scripts/dump.mjs)', async () => {
    const r = await compileClasses(entry, readFileSync(entry, 'utf8'), hmlGridClasses)
    const snap = JSON.parse(readFileSync(join(import.meta.dirname, '__snapshots__/hml-grid.json'), 'utf8'))
    expect(r.table).toEqual(snap)
  })
  hmlIt('rules outside the subset are reported in dropped', () => {
    const d = out.dropped
    expect(d.filter((x) => x.candidate === '::-webkit-scrollbar').map((x) => x.declaration)).toContain('width: 10px')
    expect(d.some((x) => x.candidate === '::-webkit-scrollbar-thumb')).toBe(true)
    expect(d.some((x) => x.candidate === 'input, textarea')).toBe(true)
    expect(d.some((x) => x.candidate.startsWith('@media') || x.candidate.startsWith('@keyframes'))).toBe(true)
    expect(d.some((x) => x.candidate === 'flex-1')).toBe(false)
  })
  hmlIt('the html selector of a shared body/#root rule is reported', () => {
    expect(out.dropped).toContainEqual({ candidate: 'html', declaration: 'height: 100%' })
  })
  hmlIt('two-token flex implies a 0% basis, three tokens name it', async () => {
    const r = await compileClasses(entry, readFileSync(entry, 'utf8'), ['[flex:1_1]', '[flex:2_0_3rem]', 'flex-auto', 'flex-none'])
    expect(r.table.classes['[flex:1_1]'].decl).toEqual({ flexGrow: 1, flexShrink: 1, flexBasis: { pct: 0 } })
    expect(r.table.classes['[flex:2_0_3rem]'].decl).toEqual({ flexGrow: 2, flexShrink: 0, flexBasis: { px: 48 } })
    expect(r.table.classes['flex-auto'].decl).toEqual({ flexGrow: 1, flexShrink: 1, flexBasis: 'auto' })
    expect(r.table.classes['flex-none'].decl).toEqual({ flexGrow: 0, flexShrink: 0, flexBasis: 'auto' })
    expect(r.dropped.filter((x) => x.candidate.includes('flex'))).toEqual([])
  })
  hmlIt('unsupported variants are dropped, not tabled', async () => {
    const r = await compileClasses(entry, readFileSync(entry, 'utf8'), ['print:flex', 'flex'])
    expect(r.table.classes['print:flex']).toBeUndefined()
    expect(r.dropped.map((d) => d.candidate)).toContain('print:flex')
  })
})

describe('compileClasses state and width variants (Task 5)', () => {
  // Each spelling HML uses (and the width and root-attribute generalisations) -> its `variant` key.
  const VARIANT_KEYS: Record<string, string> = {
    'group-focus-within:text-fg': 'group-focus-within',
    'group-focus-within:opacity-100': 'group-focus-within',
    'group-focus-visible:visible': 'group-focus-visible',
    'peer-checked:bg-ember': 'peer-checked',
    'peer-checked:border-ember': 'peer-checked',
    'has-[:checked]:ring-1': 'has-checked',
    'has-[:disabled]:opacity-60': 'has-disabled',
    'has-[:focus-visible]:ring-1': 'has-focus-visible',
    '[&[open]]:bg-raised': 'open',
    '[[open]>&]:bg-raised': 'parent-open',
    'last:border-b-0': 'last',
    'not-last:border-b': 'not-last',
    'max-[1000px]:sr-only': 'max-w:1000',
    'min-[700px]:flex': 'min-w:700',
    'sm:flex': 'min-w:640',
    'md:flex': 'min-w:768',
    'lg:flex': 'min-w:1024',
    'xl:flex': 'min-w:1280',
    '2xl:flex': 'min-w:1536',
    '[:root[data-game-colors]_&]:ring-1': 'root-attr:data-game-colors'
  }
  let r: Table
  beforeAll(async () => {
    if (!HML_DIR) return
    r = await compileClasses(entry, readFileSync(entry, 'utf8'), [
      ...Object.keys(VARIANT_KEYS),
      'peer',
      '[&::-webkit-details-marker]:hidden',
      'after:bg-ember',
      'peer-checked:after:opacity-100'
    ])
  })
  for (const [candidate, key] of Object.entries(VARIANT_KEYS)) {
    hmlIt(candidate, () => {
      expect(r.table.classes[candidate], `no table entry for ${candidate}`).toBeDefined()
      expect(r.table.classes[candidate].variant).toBe(key)
      expect(r.dropped.map((d) => d.candidate)).not.toContain(candidate)
    })
  }
  hmlIt('variant decls are the utility decls', () => {
    expect(r.table.classes['max-[1000px]:sr-only'].decl).toEqual({ srOnly: true })
    expect(r.table.classes['has-[:checked]:ring-1'].decl).toEqual({ ringWidth: 1 })
    expect(r.table.classes['md:flex'].decl).toEqual({ display: 'flex' })
  })
  hmlIt('peer is a marker class', () => {
    expect(r.table.classes['peer']).toEqual({ variant: 'base', order: 0, decl: {}, peer: true })
  })
  hmlIt('the details marker variant compiles to nothing, silently', () => {
    expect(r.table.classes['[&::-webkit-details-marker]:hidden']).toEqual({ variant: 'base', order: 0, decl: {} })
    expect(r.dropped.map((d) => d.candidate)).not.toContain('[&::-webkit-details-marker]:hidden')
  })
  hmlIt('pseudo-elements stay unsupported', () => {
    const dropped = r.dropped.map((d) => d.candidate)
    expect(dropped).toContain('after:bg-ember')
    expect(dropped).toContain('peer-checked:after:opacity-100')
    expect(r.table.classes['after:bg-ember']).toBeUndefined()
  })
})

describe('compileClasses missing properties and length forms (Task 6)', () => {
  const EMBER = [1, 0.6039, 0.2353, 1]
  let r: Table
  const d = (name: string) => {
    const e = r.table.classes[name]
    expect(e, `no table entry for ${name}`).toBeDefined()
    expect(r.dropped.filter((x) => x.candidate === name)).toEqual([])
    return e.decl as Record<string, any>
  }
  beforeAll(async () => {
    if (!HML_DIR) return
    r = await compileClasses(entry, readFileSync(entry, 'utf8'), [
      'basis-0',
      'flex-1',
      'tabular-nums',
      'uppercase',
      'lowercase',
      'normal-case',
      'placeholder:normal-case',
      'whitespace-pre',
      'whitespace-pre-wrap',
      'whitespace-pre-line',
      'whitespace-nowrap',
      'truncate',
      'w-fit',
      'h-fit',
      'object-[center_35%]',
      'aspect-[3/4]',
      'max-w-[calc(100vw-2rem)]',
      'h-[50vh]',
      'w-[calc(100%-2rem)]',
      'outline-2',
      'outline-ember',
      'outline-none',
      'focus:outline-none',
      'has-[:focus-visible]:outline-2',
      'outline-offset-2',
      'divide-y',
      'divide-line',
      'border-dashed',
      'items-baseline',
      '[grid-area:1/1]',
      '[overflow-wrap:anywhere]',
      'break-words',
      'list-disc',
      'accent-ember',
      'select-all',
      'appearance-none'
    ])
  })
  hmlIt('basis-0', () => expect(d('basis-0')).toEqual({ flexBasis: { px: 0 } }))
  hmlIt('flex-1 has a zero basis', () => expect(d('flex-1')).toEqual({ flexGrow: 1, flexShrink: 1, flexBasis: { pct: 0 } }))
  hmlIt('tabular-nums', () => expect(d('tabular-nums')).toEqual({ fontVariantNumeric: 'tabular-nums' }))
  hmlIt('text-transform', () => {
    expect(d('uppercase')).toEqual({ textTransform: 'uppercase' })
    expect(d('lowercase')).toEqual({ textTransform: 'lowercase' })
    expect(d('normal-case')).toEqual({ textTransform: 'none' })
    expect(r.table.classes['placeholder:normal-case']).toEqual(expect.objectContaining({ variant: 'placeholder' }))
  })
  hmlIt('white-space', () => {
    expect(d('whitespace-pre')).toEqual({ whiteSpace: 'pre' })
    expect(d('whitespace-pre-wrap')).toEqual({ whiteSpace: 'pre-wrap' })
    expect(d('whitespace-pre-line')).toEqual({ whiteSpace: 'pre-line' })
    expect(d('whitespace-nowrap')).toEqual({ whiteSpace: 'nowrap' })
    expect(d('truncate')).toEqual({ overflowX: 'hidden', overflowY: 'hidden', truncate: true, whiteSpace: 'nowrap' })
  })
  hmlIt('fit sizes', () => {
    expect(d('w-fit')).toEqual({ width: 'fit' })
    expect(d('h-fit')).toEqual({ height: 'fit' })
  })
  hmlIt('object-position', () => expect(d('object-[center_35%]')).toEqual({ objectPosition: [50, 35] }))
  hmlIt('aspect ratio', () => expect(d('aspect-[3/4]')).toEqual({ aspectRatio: 0.75 }))
  hmlIt('calc and viewport lengths', () => {
    expect(d('max-w-[calc(100vw-2rem)]')).toEqual({ maxWidth: { calc: [{ px: -32 }, { vw: 100 }] } })
    expect(d('h-[50vh]')).toEqual({ height: { vh: 50 } })
    expect(d('w-[calc(100%-2rem)]')).toEqual({ width: { calc: [{ px: -32 }, { pct: 100 }] } })
  })
  hmlIt('outline', () => {
    const o = { ...d('outline-2'), ...d('outline-ember') }
    expect(o.outlineWidth).toBe(2)
    expect(o.outlineStyle).toBe('solid')
    near(o.outlineColor, EMBER)
    expect(d('outline-none')).toEqual({ outlineStyle: 'none' })
    expect(d('focus:outline-none')).toEqual({ outlineStyle: 'none' })
    expect(r.table.classes['has-[:focus-visible]:outline-2'].variant).toBe('has-focus-visible')
    expect(d('outline-offset-2')).toEqual({ outlineOffset: 2 })
  })
  hmlIt(':focus-visible outline from main.css', () => {
    const fv = (r.table as any).focusVisible
    expect(fv.outlineWidth).toBe(2)
    expect(fv.outlineStyle).toBe('solid')
    expect(fv.outlineOffset).toBe(2)
    near(fv.outlineColor, EMBER)
    expect(r.dropped.some((x) => x.candidate === ':focus-visible')).toBe(false)
  })
  hmlIt('divide', () => {
    expect(d('divide-y')).toEqual({ divideY: 1 })
    near(d('divide-line').divideColor, [0.1608, 0.251, 0.2902, 1])
  })
  hmlIt('border-dashed', () => expect(d('border-dashed')).toEqual({ borderStyle: 'dashed' }))
  hmlIt('items-baseline', () => expect(d('items-baseline')).toEqual({ alignItems: 'baseline' }))
  hmlIt('grid-area', () => expect(d('[grid-area:1/1]')).toEqual({ gridRow: 1, gridColumn: 1 }))
  hmlIt('overflow-wrap', () => {
    expect(d('[overflow-wrap:anywhere]')).toEqual({ overflowWrap: 'anywhere' })
    expect(d('break-words')).toEqual({ overflowWrap: 'break-word' })
  })
  hmlIt('list-disc', () => expect(d('list-disc')).toEqual({ listStyle: 'disc' }))
  hmlIt('accent-ember', () => near(d('accent-ember').accentColor, EMBER))
  hmlIt('select-all', () => expect(d('select-all')).toEqual({ selectText: true, selectAll: true }))
  hmlIt('appearance-none', () => expect(d('appearance-none')).toEqual({ appearanceNone: true }))
})

describe('compileClasses blur (Task 24)', () => {
  let r: Table
  const d = (name: string) => {
    const e = r.table.classes[name]
    expect(e, `no table entry for ${name}`).toBeDefined()
    expect(r.dropped.filter((x) => x.candidate === name)).toEqual([])
    return e.decl as Record<string, any>
  }
  beforeAll(async () => {
    if (!HML_DIR) return
    r = await compileClasses(entry, readFileSync(entry, 'utf8'), [
      'blur',
      'blur-sm',
      'blur-2xl',
      'blur-[3px]',
      'blur-none',
      'backdrop-blur-sm',
      'backdrop-blur-[2px]',
      'backdrop-blur-none',
      'hover:backdrop-blur-[8px]',
      '[filter:blur(4px)]',
      '[backdrop-filter:blur(6px)]',
      '[filter:blur(4px)_grayscale(1)]'
    ])
  })
  hmlIt('filter blur is sigma in px', () => {
    expect(d('blur')).toEqual({ blur: 8 })
    expect(d('blur-sm')).toEqual({ blur: 8 })
    expect(d('blur-2xl')).toEqual({ blur: 40 })
    expect(d('blur-[3px]')).toEqual({ blur: 3 })
    expect(d('blur-none')).toEqual({ blur: 0 })
    expect(d('[filter:blur(4px)]')).toEqual({ blur: 4 })
  })
  hmlIt('backdrop blur is sigma in px', () => {
    expect(d('backdrop-blur-sm')).toEqual({ backdropBlur: 8 })
    expect(d('backdrop-blur-[2px]')).toEqual({ backdropBlur: 2 })
    expect(d('backdrop-blur-none')).toEqual({ backdropBlur: 0 })
    expect(d('[backdrop-filter:blur(6px)]')).toEqual({ backdropBlur: 6 })
    expect(r.table.classes['hover:backdrop-blur-[8px]']).toEqual(expect.objectContaining({ variant: 'hover', decl: { backdropBlur: 8 } }))
  })
  hmlIt('a filter list beyond blur stays unsupported', () => {
    expect(r.dropped.map((x) => x.candidate)).toContain('[filter:blur(4px)_grayscale(1)]')
  })
})

describe('compileClasses live theme variables and gradients (Task 7)', () => {
  const LAUNCH_BAR =
    'bg-[linear-gradient(90deg,var(--color-ink)_0%,color-mix(in_srgb,var(--color-ink)_65%,transparent)_45%,transparent_90%),linear-gradient(0deg,var(--color-ink)_0%,transparent_75%)]'
  let r: Table
  const d = (name: string) => {
    const e = r.table.classes[name]
    expect(e, `no table entry for ${name}`).toBeDefined()
    expect(r.dropped.filter((x) => x.candidate === name)).toEqual([])
    return e.decl as Record<string, any>
  }
  beforeAll(async () => {
    if (!HML_DIR) return
    r = await compileClasses(entry, readFileSync(entry, 'utf8'), [
      'bg-ember',
      'bg-ember/30',
      'text-red-500',
      '[color:color-mix(in_oklab,var(--color-ember)_82%,white)]',
      '[color:color-mix(in_oklab,#ff0000_50%,#0000ff)]',
      'bg-gradient-to-b',
      'bg-gradient-to-r',
      'from-panel/30',
      'via-ember',
      'to-panel',
      'from-10%',
      LAUNCH_BAR,
      '[:root[data-game-colors]_&]:shadow-[0_8px_22px_-8px_var(--color-ember)]',
      'shadow-[0_16px_40px_-12px_rgba(0,0,0,0.7)]',
      'shadow-ember/30',
      'bg-[linear-gradient(to_top_right,#ff0000,#0000ff)]',
      'bg-[linear-gradient(90deg,#ff0000_10px,#0000ff)]',
      'bg-[linear-gradient(45deg,#ff0000,#00ff00,#0000ff)]',
      'hover:bg-gradient-to-b',
      'hover:from-ember',
      'focus:via-ember',
      'group-hover:to-panel',
      'hover:bg-[linear-gradient(90deg,#ff0000,#0000ff)]',
      'has-[:checked]:from-ember',
      'hover:bg-raised'
    ])
  })
  hmlIt('a token shadow colour stays live', () => {
    const [s, ...rest] = d('[:root[data-game-colors]_&]:shadow-[0_8px_22px_-8px_var(--color-ember)]').shadow
    expect(rest).toEqual([])
    expect([s.x, s.y, s.blur, s.spread]).toEqual([0, 8, 22, -8])
    expect(s.color).toEqual({ var: '--color-ember', fallback: '#ff9a3cff' })
    near(d('shadow-[0_16px_40px_-12px_rgba(0,0,0,0.7)]').shadow[0].color, [0, 0, 0, 0.7], 0.0001)
    // An opacity modifier on a shadow colour is still not drawn.
    expect(r.dropped.map((x) => x.candidate)).toContain('shadow-ember/30')
  })
  hmlIt('gradients the host cannot draw are build errors', () => {
    const dropped = r.dropped.map((x) => x.candidate)
    expect(dropped).toContain('bg-[linear-gradient(to_top_right,#ff0000,#0000ff)]')
    expect(dropped).toContain('bg-[linear-gradient(90deg,#ff0000_10px,#0000ff)]')
    expect(dropped).toContain('bg-[linear-gradient(45deg,#ff0000,#00ff00,#0000ff)]')
  })
  hmlIt('gradients in GPUI-state variants are build errors; table state variants are fine', () => {
    const dropped = r.dropped.map((x) => x.candidate)
    for (const c of ['hover:bg-gradient-to-b', 'hover:from-ember', 'focus:via-ember', 'group-hover:to-panel', 'hover:bg-[linear-gradient(90deg,#ff0000,#0000ff)]']) {
      expect(dropped, c).toContain(c)
      expect(r.table.classes[c], c).toBeUndefined()
    }
    expect(d('has-[:checked]:from-ember')).toEqual({ gradientFrom: { var: '--color-ember', fallback: '#ff9a3cff' } })
    expect(d('hover:bg-raised').background.color.var).toBe('--color-raised')
  })
  hmlIt('theme colour referencing @theme token compiles to var form', () => {
    expect(d('bg-ember')).toEqual({ background: { color: { var: '--color-ember', fallback: '#ff9a3cff' } } })
    // Tailwind's own palette is not an @theme token of the app: it stays baked.
    expect(Array.isArray(d('text-red-500').color)).toBe(true)
  })
  hmlIt('an opacity modifier on a token is the var form with alpha', () => {
    expect(d('bg-ember/30')).toEqual({ background: { color: { var: '--color-ember', fallback: '#ff9a3cff', alpha: 0.3 } } })
  })
  hmlIt('color-mix with a var compiles to mix form', () => {
    expect(d('[color:color-mix(in_oklab,var(--color-ember)_82%,white)]')).toEqual({
      color: { mix: [{ var: '--color-ember', fallback: '#ff9a3cff' }, [1, 1, 1, 1], 82], space: 'oklab' }
    })
  })
  hmlIt('color-mix of constants is baked', () => {
    const c = d('[color:color-mix(in_oklab,#ff0000_50%,#0000ff)]').color
    expect(Array.isArray(c)).toBe(true)
    expect(c[3]).toBe(1)
    expect(c[0]).toBeGreaterThan(0.3)
    expect(c[2]).toBeGreaterThan(0.3)
  })
  hmlIt('main.css :focus-visible outline follows the ember token live', () => {
    expect((r.table as any).focusVisible.outlineColor).toEqual({ var: '--color-ember', fallback: '#ff9a3cff' })
  })
  hmlIt('tailwind gradient: direction class and stop classes', () => {
    expect(d('bg-gradient-to-b')).toEqual({ backgroundImage: [{ angle: 180, space: 'oklab', stops: 'tw' }] })
    expect(d('bg-gradient-to-r')).toEqual({ backgroundImage: [{ angle: 90, space: 'oklab', stops: 'tw' }] })
    expect(d('from-panel/30')).toEqual({ gradientFrom: { var: '--color-panel', fallback: '#15232aff', alpha: 0.3 } })
    expect(d('via-ember')).toEqual({ gradientVia: { var: '--color-ember', fallback: '#ff9a3cff' } })
    expect(d('to-panel')).toEqual({ gradientTo: { var: '--color-panel', fallback: '#15232aff' } })
  })
  hmlIt('gradient stop positions are not drawn: from-10% is reported', () => {
    expect(r.dropped.map((x) => x.candidate)).toContain('from-10%')
  })
  hmlIt('LaunchBar two-layer gradient with var and color-mix stops', () => {
    const ink = { var: '--color-ink', fallback: '#0f191dff' }
    expect(d(LAUNCH_BAR)).toEqual({
      backgroundImage: [
        {
          angle: 90,
          space: 'srgb',
          stops: [
            { color: ink, at: 0 },
            { color: { ...ink, alpha: 0.65 }, at: 45 },
            { color: [0, 0, 0, 0], at: 90 }
          ]
        },
        {
          angle: 0,
          space: 'srgb',
          stops: [
            { color: ink, at: 0 },
            { color: [0, 0, 0, 0], at: 75 }
          ]
        }
      ]
    })
  })
})

describe('compileClasses transitions and keyframe animations (Task 8)', () => {
  /** Tailwind's default transition curve (`--default-transition-timing-function`), kept exactly. */
  const TW = { cubicBezier: [0.4, 0, 0.2, 1] }
  let r: Table
  const d = (name: string) => {
    const e = r.table.classes[name]
    expect(e, `no table entry for ${name}`).toBeDefined()
    expect(r.dropped.filter((x) => x.candidate === name)).toEqual([])
    return e.decl as Record<string, any>
  }
  const droppedOf = (name: string) => r.dropped.filter((x) => x.candidate === name)
  const EXTRA_CSS = `
@keyframes wobble {
  to { width: 10px; }
}
@keyframes slide {
  0%, 100% { translate: 0 0; }
  40% { transform: translateX(-4px) rotate(90deg) scale(1.1); opacity: 0.5; }
}
@media (prefers-reduced-motion: no-preference) {
  body { font-size: 15px; }
}
`
  beforeAll(async () => {
    if (!HML_DIR) return
    r = await compileClasses(entry, readFileSync(entry, 'utf8') + EXTRA_CSS, [
      '[animation:dialog-in_160ms_ease-out]',
      '[animation:toast-in_180ms_ease-out]',
      'animate-pulse',
      'animate-spin',
      'duration-300',
      'ease-out',
      'ease-[cubic-bezier(0.25,0.1,0.25,1)]',
      'ease-linear',
      'ease-[steps(4)]',
      'transition-[width]',
      'transition-colors',
      'transition-opacity',
      'transition-transform',
      'transition-none',
      '[transition-property:filter]',
      '[animation:nope_1s_linear]',
      '[animation:wobble_1s]',
      '[animation:slide_2s_3]',
      'translate-x-4',
      '-translate-y-2',
      'motion-safe:opacity-50',
      'motion-reduce:opacity-50'
    ])
  })

  hmlIt("HML's @keyframes toast-in and dialog-in compile (scale approximated away)", () => {
    expect(r.table.keyframes?.['toast-in']).toEqual([{ at: 0, opacity: 0, offsetY: 8 }])
    expect(r.table.keyframes?.['dialog-in']).toEqual([{ at: 0, opacity: 0 }])
    // The keyframes are no longer unsupported at-rule blocks; dialog-in's scale is reported.
    expect(r.dropped.filter((x) => x.declaration === '(at-rule block)' && x.candidate.startsWith('@keyframes'))).toEqual([])
    const scale = r.dropped.filter((x) => x.candidate === '@keyframes dialog-in')
    expect(scale).toEqual([{ candidate: '@keyframes dialog-in', declaration: 'transform: scale(.97)' }])
    expect(approximationOf(scale[0])).toBe('none')
  })
  hmlIt('arbitrary animations name a keyframes rule', () => {
    expect(d('[animation:dialog-in_160ms_ease-out]')).toEqual({
      animation: { name: 'dialog-in', ms: 160, iterations: 1, ease: 'ease-out' }
    })
    expect(d('[animation:toast-in_180ms_ease-out]')).toEqual({
      animation: { name: 'toast-in', ms: 180, iterations: 1, ease: 'ease-out' }
    })
  })
  hmlIt('animate-pulse and animate-spin bring their Tailwind keyframes', () => {
    expect(d('animate-pulse')).toEqual({ animation: { name: 'pulse', ms: 2000, iterations: 'infinite', ease: { cubicBezier: [0.4, 0, 0.6, 1] } } })
    expect(r.table.keyframes?.pulse).toEqual([{ at: 0.5, opacity: 0.5 }])
    expect(d('animate-spin')).toEqual({ animation: { name: 'spin', ms: 1000, iterations: 'infinite', ease: 'linear' } })
    expect(r.table.keyframes?.spin).toEqual([{ at: 1, rotate: 360 }])
  })
  hmlIt('transition-[width] and its duration', () => {
    expect(d('transition-[width]')).toEqual({ transition: { props: ['width'], ms: 150, ease: TW } })
    expect(d('duration-300')).toEqual({ transition: { ms: 300 } })
    expect(d('ease-out')).toEqual({ transition: { ease: { cubicBezier: [0, 0, 0.2, 1] } } })
    // A cubic-bezier() is kept exactly, even one a keyword stands for; keywords stay keywords.
    expect(d('ease-[cubic-bezier(0.25,0.1,0.25,1)]')).toEqual({ transition: { ease: { cubicBezier: [0.25, 0.1, 0.25, 1] } } })
    expect(d('ease-linear')).toEqual({ transition: { ease: 'linear' } })
    expect(droppedOf('ease-[steps(4)]').length).toBe(1)
  })
  hmlIt('transition lists keep the properties the host can transition', () => {
    expect(d('transition-colors')).toEqual({
      transition: { props: ['color', 'backgroundColor', 'borderColor'], ms: 150, ease: TW }
    })
    expect(d('transition-opacity')).toEqual({ transition: { props: ['opacity'], ms: 150, ease: TW } })
    expect(d('transition-transform')).toEqual({ transition: { props: ['offset'], ms: 150, ease: TW } })
    expect(d('transition-none').transition.props).toEqual([])
    // Nothing left that the host can transition: reported.
    expect(droppedOf('[transition-property:filter]').map((x) => x.declaration)).toEqual(['transition-property: filter'])
  })
  hmlIt('unknown keyframes and keyframes of other properties are reported', () => {
    expect(droppedOf('[animation:nope_1s_linear]').map((x) => x.declaration)).toEqual(['animation: nope 1s linear'])
    expect(r.dropped).toContainEqual({ candidate: '@keyframes wobble', declaration: 'width: 10px' })
    expect(approximationOf({ candidate: '@keyframes wobble', declaration: 'width: 10px' })).toBeUndefined()
    expect(r.table.keyframes?.wobble).toBeUndefined()
    expect(droppedOf('[animation:wobble_1s]').map((x) => x.declaration)).toEqual(['animation: wobble 1s'])
  })
  hmlIt('keyframe selector lists, translate, rotate and iteration counts', () => {
    expect(r.table.keyframes?.slide).toEqual([
      { at: 0, offsetX: 0, offsetY: 0 },
      { at: 0.4, offsetX: -4, rotate: 90, opacity: 0.5 },
      { at: 1, offsetX: 0, offsetY: 0 }
    ])
    expect(r.dropped).toContainEqual({ candidate: '@keyframes slide', declaration: 'transform: scale(1.1)' })
    expect(d('[animation:slide_2s_3]')).toEqual({ animation: { name: 'slide', ms: 2000, iterations: 3, ease: 'ease' } })
  })
  hmlIt('translate in px is an offset', () => {
    expect(d('translate-x-4')).toEqual({ offsetX: 16 })
    expect(d('-translate-y-2')).toEqual({ offsetY: -8 })
  })
  hmlIt('prefers-reduced-motion: no-preference always matches, reduce never does', () => {
    expect(r.table.classes['motion-safe:opacity-50']).toMatchObject({ variant: 'base', decl: { opacity: 0.5 } })
    expect(r.table.classes['motion-reduce:opacity-50']?.decl).toEqual({})
    const reduce = droppedOf('motion-reduce:opacity-50')
    expect(reduce).toHaveLength(1)
    expect(approximationOf(reduce[0])).toBe('never matches')
    // main.css's no-preference block is compiled as if it were not in a media query.
    expect(r.table.root.fontSize).toBe(15)
    expect(r.dropped.filter((x) => x.candidate.includes('no-preference'))).toEqual([])
  })
  hmlIt('webOnly selector roots are skipped and listed', async () => {
    const w = await compileClasses(entry, readFileSync(entry, 'utf8'), ['flex'], { webOnly: ['.md'] })
    expect(w.dropped.filter((x) => x.candidate.startsWith('.md'))).toEqual([])
    expect(w.webOnly).toEqual(['.md'])
    const all = await compileClasses(entry, readFileSync(entry, 'utf8'), ['flex'])
    expect(all.dropped.some((x) => x.candidate === '.md')).toBe(true)
    expect(all.webOnly).toEqual([])
  })
})
