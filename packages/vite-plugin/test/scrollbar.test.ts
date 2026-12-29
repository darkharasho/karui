import { join } from 'node:path'
import { describe, expect, it } from 'vitest'
import { compileClasses } from '../src/compileClasses.ts'

// Only its folder matters: `tailwindcss` resolves from there.
const ENTRY = join(import.meta.dirname, 'main.css')
const compile = (rules: string, candidates: string[] = []) =>
  compileClasses(ENTRY, `@import 'tailwindcss';\n@theme { --color-line: #29404a; }\n${rules}`, candidates)

/** HML's three rules, where it has them. */
const HML_RULES = `@layer base {
  ::-webkit-scrollbar {
    width: 10px;
    height: 10px;
  }
  ::-webkit-scrollbar-thumb {
    background: var(--color-line);
    border-radius: 999px;
    border: 3px solid transparent;
    background-clip: content-box;
  }
}`

describe('::-webkit-scrollbar', () => {
  it("reads HML's rules, with a live thumb colour", async () => {
    const { table, dropped } = await compile(HML_RULES, ['bg-line'])
    const lineColour = table.classes['bg-line'].decl.background
    expect(lineColour).toEqual({ color: { var: '--color-line', fallback: '#29404aff' } })
    expect(table.scrollbar).toEqual({ width: 10, height: 10, thumbInset: 3, thumb: { background: lineColour, borderRadius: 999 } })
    expect(dropped).toEqual([])
  })

  it('leaves every other scrollbar rule in dropped', async () => {
    const { table, dropped } = await compile(`
      ::-webkit-scrollbar-track { background: red; }
      .x::-webkit-scrollbar { width: 4px; }
      ::-webkit-scrollbar-thumb:hover { background: red; }
    `)
    expect(dropped).toEqual([
      { candidate: '::-webkit-scrollbar-track', declaration: 'background: red' },
      { candidate: '.x::-webkit-scrollbar', declaration: 'width: 4px' },
      { candidate: '::-webkit-scrollbar-thumb:hover', declaration: 'background: red' }
    ])
    expect(table.scrollbar).toBeUndefined()
  })

  it.each([
    'border: 3px solid transparent',
    'border: 1px solid #000'
  ])('drops `%s` without content-box', async (border) => {
    const { table, dropped } = await compile(`::-webkit-scrollbar-thumb { background: #fff; ${border}; }`)
    expect(dropped).toEqual([{ candidate: '::-webkit-scrollbar-thumb', declaration: border }])
    expect(table.scrollbar).toEqual({ thumb: { background: { color: [1, 1, 1, 1] } }, thumbInset: 0 })
  })

  it('drops an opaque border with content-box, and what it cannot read', async () => {
    const { table, dropped } = await compile(`
      ::-webkit-scrollbar { width: 1em; background: #000; }
      ::-webkit-scrollbar-thumb { border: 1px solid #000; background-clip: content-box; }
    `)
    expect(dropped).toEqual([
      { candidate: '::-webkit-scrollbar', declaration: 'width: 1em' },
      { candidate: '::-webkit-scrollbar', declaration: 'background: #000' },
      { candidate: '::-webkit-scrollbar-thumb', declaration: 'border: 1px solid #000' }
    ])
    expect(table.scrollbar).toBeUndefined()
  })

  it('gives no scrollbar without rules', async () => {
    const { table } = await compile('body { color: red; }', ['flex'])
    expect(table).not.toHaveProperty('scrollbar')
  })

  it('tells auto from scroll', async () => {
    const { table } = await compile('', ['overflow-auto', 'overflow-scroll', 'overflow-x-auto', 'overflow-y-scroll'])
    const decl = (name: string) => table.classes[name].decl
    expect(decl('overflow-auto')).toEqual({ overflowX: 'auto', overflowY: 'auto' })
    expect(decl('overflow-scroll')).toEqual({ overflowX: 'scroll', overflowY: 'scroll' })
    expect(decl('overflow-x-auto')).toEqual({ overflowX: 'auto' })
    expect(decl('overflow-y-scroll')).toEqual({ overflowY: 'scroll' })
  })
})
