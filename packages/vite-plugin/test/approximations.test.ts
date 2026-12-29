import { describe, expect, it } from 'vitest'
import { approximationOf } from '../src/approximations.ts'

const ok = (candidate: string, declaration = '') => approximationOf({ candidate, declaration }) !== undefined

describe('approximationOf (D1 allow-list)', () => {
  const accepted: [string, string][] = [
    ['scale-125', 'scale: var(--tw-scale-x) var(--tw-scale-y)'],
    ['hover:scale-105', ''],
    ['x', 'transform: scale(1.05)'],
    ['x', 'transform: scale(1.05) scaleX(2)'],
    ['text-shadow-sm', ''],
    ['[text-shadow:0_2px_14px_rgb(0_0_0/0.7)]', ''],
    ['x', 'text-shadow: 0 1px black'],
    ['tracking-wide', ''],
    ['placeholder:tracking-normal', ''],
    ['x', 'letter-spacing: 0.1em'],
    ['::-webkit-scrollbar-track', 'background: #fff'],
    ['::-webkit-scrollbar-thumb:hover', 'background: #fff'],
    ['.x::-webkit-scrollbar', 'width: 8px'],
    ['[&::-webkit-scrollbar]:hidden', ''],
    ['body @apply antialiased', '-webkit-font-smoothing: antialiased'],
    ['x', '-moz-osx-font-smoothing: grayscale'],
    ['antialiased', ''],
    ['@media (prefers-reduced-motion: reduce)', '(at-rule block)'],
    ['translate-x-4', ''],
    ['-translate-y-1/2', ''],
    ['ring', ''],
    ['ring-2', ''],
    ['ring-ember', ''],
    ['ring-ember/50', ''],
    ['focus:ring-2', ''],
    // Task 6 controller rulings: no-op approximations.
    ['isolate', 'isolation: isolate'],
    ['overscroll-contain', 'overscroll-behavior: contain'],
    ['resize', 'resize: both'],
    ['resize-none', 'resize: none'],
    ['underline-offset-2', 'text-underline-offset: 2px'],
    ['list-none', 'list-style-type: none'],
    // Task 8 controller rulings: main.css rules the window already behaves like.
    ['html', 'height: 100%'],
    ['input, textarea', 'user-select: text'],
    ['motion-reduce:opacity-50', '@media (prefers-reduced-motion: reduce)']
  ]
  for (const [c, d] of accepted) it(`accepts ${c || d}`, () => expect(ok(c, d)).toBe(true))

  const rejected: [string, string][] = [
    ['translate-z-4', ''],
    // The unqualified rules are read: what cannot be read in them is unsupported.
    ['::-webkit-scrollbar', 'width: 1em'],
    ['::-webkit-scrollbar-thumb', 'border: 1px solid #000'],
    ['skew-x-3', '--tw-skew-x: skewX(3deg)'],
    ['x', 'transform: skew(3deg) scale(1.1)'],
    ['x', 'transform: rotate(3deg)'],
    ['ring-offset-2', ''],
    ['ring-inset', ''],
    ['@media (min-width: 400px)', '(at-rule block)'],
    ['@container (min-width: 400px)', '(at-rule block)'],
    ['uppercase', 'text-transform: uppercase'],
    ['animate-spin', 'animation: var(--animate-spin)'],
    // Near misses of the Task 6 rulings.
    ['isolation-auto', 'isolation: auto'],
    ['overscroll-none', 'overscroll-behavior: none'],
    ['resize-y', 'resize: vertical'],
    ['decoration-2', 'text-decoration-thickness: 2px'],
    ['list-decimal', 'list-style-type: decimal'],
    // `no-preference` always matches: it is compiled, not approximated away.
    ['@media (prefers-reduced-motion: no-preference)', '(at-rule block)'],
    ['motion-safe:opacity-50', ''],
    // The Task 8 rulings are scoped to the exact selector and declaration.
    ['html', 'width: 100%'],
    ['body', 'height: 100%'],
    ['input, textarea', 'user-select: none'],
    ['input', 'user-select: text'],
    ['x', 'user-select: text'],
    // Task 24: blur is drawn now, so nothing about it is approximated any more.
    ['backdrop-blur-sm', 'backdrop-filter: blur(8px)'],
    ['backdrop-blur-[2px]', ''],
    ['x', 'backdrop-filter: blur(2px)'],
    ['blur', '--tw-blur: blur(8px)'],
    ['blur-2xl', '--tw-blur: blur(40px)'],
    ['[filter:blur(4px)]', 'filter: blur(4px)']
  ]
  for (const [c, d] of rejected) it(`rejects ${c || d}`, () => expect(ok(c, d)).toBe(false))
})
