import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { beforeAll, describe, expect, it } from 'vitest'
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
const near = (got: number[], want: number[], tol = 0.002) => {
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
    expect(decl('text-sm')).toEqual({ fontSize: 14, lineHeight: { px: 20 } })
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
    const g = decl('bg-[linear-gradient(160deg,#1f3a43,#132329)]').background.linear
    expect(g.angle).toBe(160)
    near(g.from, [0.1216, 0.2275, 0.2627, 1])
    near(g.to, [0.0745, 0.1373, 0.1608, 1])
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
    expect(decl('sr-only')).toEqual({ display: 'none' })
    expect(decl('select-text')).toEqual({ selectText: true })
    expect(decl('grayscale-[0.7]')).toEqual({ grayscale: 0.7 })
    expect(decl('grid-cols-2')).toEqual({ gridCols: { repeat: 2 } })
    expect(decl('rounded-full')).toEqual({ radius: 9999 })
    expect(decl('group')).toEqual({})
    expect(cls('group').group).toBe(true)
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
  hmlIt('rules outside the subset and lossy flex are reported in dropped', () => {
    const d = out.dropped
    expect(d.filter((x) => x.candidate === '::-webkit-scrollbar').map((x) => x.declaration)).toContain('width: 10px')
    expect(d.some((x) => x.candidate === '::-webkit-scrollbar-thumb')).toBe(true)
    expect(d.some((x) => x.candidate === ':focus-visible')).toBe(true)
    expect(d.some((x) => x.candidate === 'input, textarea')).toBe(true)
    expect(d.some((x) => x.candidate.startsWith('@media') || x.candidate.startsWith('@keyframes'))).toBe(true)
    expect(d).toContainEqual({ candidate: 'flex-1', declaration: 'flex-basis: 0% (from flex: 1)' })
  })
  hmlIt('the html selector of a shared body/#root rule is reported', () => {
    expect(out.dropped).toContainEqual({ candidate: 'html', declaration: 'height: 100%' })
  })
  hmlIt('two-token flex implies a lost 0% basis', async () => {
    const r = await compileClasses(entry, readFileSync(entry, 'utf8'), ['[flex:1_1]'])
    expect(r.table.classes['[flex:1_1]'].decl).toEqual({ flexGrow: 1, flexShrink: 1 })
    expect(r.dropped).toContainEqual({ candidate: '[flex:1_1]', declaration: 'flex-basis: 0% (from flex: 1 1)' })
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
    expect(r.table.classes['max-[1000px]:sr-only'].decl).toEqual({ display: 'none' })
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
