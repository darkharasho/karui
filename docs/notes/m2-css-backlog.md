# M2 CSS backlog


Unsupported CSS found by the strict build of HML's KarUI renderer (`KARUI_CSS_STRICT=1`, HML 634a969) at Task 4, outside the D1 allow-list. Tasks 5-8 burn it down; Task 8 turns `strict` on in `apps/hml/vite.config.ts`.


Task 5 (state and width variants) resolved every variant row except the `after:` pseudo-element ones, which HML replaces in Task 20.


Task 6 (missing properties and length forms) resolved every layout, text, paint and filter row except gradients and `color-mix` (Task 7): flex-basis, fit sizes, calc/vw lengths, `items-baseline`, `divide-y`, `[grid-area:1/1]`, text-transform, white-space, tabular-nums, overflow-wrap, `list-disc`, `select-all`, `object-position`, `accent-color`, `border-dashed`, outline (including main.css's `:focus-visible` rule, now the table's `focusVisible`). `blur`, `isolate`, `overscroll-contain`, `resize`, `underline-offset-*` and `list-none` joined the approximation list (`packages/vite-plugin/src/approximations.ts`).


What is left: `after:` variants, animations and keyframes, transitions, gradients and `color-mix`, and main.css rules outside body/#root (`html`, `input, textarea`, `.md`).


48 items. Columns: candidate or rule, declaration, file:line, category.


| Candidate / rule | Declaration | Location | Category |
|---|---|---|---|
| `after:bg-ember` | `(unsupported variant after:)` | src/components/GithubDialog.tsx:19 | variant |
| `after:opacity-0` | `(unsupported variant after:)` | src/components/GithubDialog.tsx:19 | variant |
| `after:rounded-full` | `(unsupported variant after:)` | src/components/GithubDialog.tsx:19 | variant |
| `after:size-2` | `(unsupported variant after:)` | src/components/GithubDialog.tsx:19 | variant |
| `peer-checked:after:opacity-100` | `(unsupported variant peer-checked:after:)` | src/components/GithubDialog.tsx:19 | variant |
| `[animation:dialog-in_160ms_ease-out]` | `animation: dialog-in 160ms ease-out` | src/components/ui.tsx:113 | animation |
| `[animation:toast-in_180ms_ease-out]` | `animation: toast-in 180ms ease-out` | src/components/Toast.tsx:23 | animation |
| `animate-pulse` | `animation: var(--animate-pulse)` | src/components/ImportDialog.tsx:398 | animation |
| `animate-spin` | `animation: var(--animate-spin)` | src/components/Browse.tsx:251 | animation |
| `bg-[linear-gradient(90deg,var(--color-ink)_0%,color-mix(in_srgb,var(--color-ink)_65%,transparent)_45%,transparent_90%),linear-gradient(0deg,var(--color-ink)_0%,transparent_75%)]` | `background-image: linear-gradient(90deg,var(--color-ink) 0%,color-mix(in srgb,var(--color-ink) 65%,transparent) 45%,transparent 90%),linear-gradient(0deg,var(--color-ink) 0%,transparent 75%)` | src/components/LaunchBar.tsx:292 | paint |
| `bg-gradient-to-b` | `background-image: linear-gradient(var(--tw-gradient-stops))` | src/components/ProfileSidebar.tsx:106 | paint |
| `duration-300` | `transition-duration: 300ms` | src/components/ImportDialog.tsx:403 | transition |
| `transition-[width]` | `transition-property: width` | src/components/ImportDialog.tsx:403 | transition |
| `transition-[width]` | `transition-timing-function: var(--tw-ease, var(--default-transition-timing-function))` | src/components/ImportDialog.tsx:403 | transition |
| `transition-[width]` | `transition-duration: var(--tw-duration, var(--default-transition-duration))` | src/components/ImportDialog.tsx:403 | transition |
| `transition-colors` | `transition-property: color, background-color, border-color, outline-color, text-decoration-color, fill, stroke, --tw-gradient-from, --tw-gradient-via, --tw-gradient-to` | src/components/ProfileSidebar.tsx:186 | transition |
| `transition-colors` | `transition-timing-function: var(--tw-ease, var(--default-transition-timing-function))` | src/components/ProfileSidebar.tsx:186 | transition |
| `transition-colors` | `transition-duration: var(--tw-duration, var(--default-transition-duration))` | src/components/ProfileSidebar.tsx:186 | transition |
| `transition-opacity` | `transition-property: opacity` | src/components/Browse.tsx:353 | transition |
| `transition-opacity` | `transition-timing-function: var(--tw-ease, var(--default-transition-timing-function))` | src/components/Browse.tsx:353 | transition |
| `transition-opacity` | `transition-duration: var(--tw-duration, var(--default-transition-duration))` | src/components/Browse.tsx:353 | transition |
| `transition-transform` | `transition-property: transform, translate, scale, rotate` | src/components/ui.tsx:438 | transition |
| `transition-transform` | `transition-timing-function: var(--tw-ease, var(--default-transition-timing-function))` | src/components/ui.tsx:438 | transition |
| `transition-transform` | `transition-duration: var(--tw-duration, var(--default-transition-duration))` | src/components/ui.tsx:438 | transition |
| `html` | `height: 100%` | src/assets/main.css:22 | stylesheet |
| `input, textarea` | `user-select: text` | src/assets/main.css:33 | stylesheet |
| `@keyframes toast-in` | `(at-rule block)` | src/assets/main.css:62 | animation |
| `@keyframes dialog-in` | `(at-rule block)` | src/assets/main.css:68 | animation |
| `.md` | `color: color-mix(in oklab, var(--color-fg) 90%, transparent)` | src/assets/main.css:76 | stylesheet |
| `.md` | `overflow-wrap: anywhere` | src/assets/main.css:76 | stylesheet |
| `.md` | `> :first-child { ... } (nested rule)` | src/assets/main.css:76 | stylesheet |
| `.md` | `:is(h1, h2, h3, h4, h5, h6) { ... } (nested rule)` | src/assets/main.css:76 | stylesheet |
| `.md` | `h1 { ... } (nested rule)` | src/assets/main.css:76 | stylesheet |
| `.md` | `h2 { ... } (nested rule)` | src/assets/main.css:76 | stylesheet |
| `.md` | `h3 { ... } (nested rule)` | src/assets/main.css:76 | stylesheet |
| `.md` | `:is(p, ul, ol, pre, blockquote, table) { ... } (nested rule)` | src/assets/main.css:76 | stylesheet |
| `.md` | `ul { ... } (nested rule)` | src/assets/main.css:76 | stylesheet |
| `.md` | `ol { ... } (nested rule)` | src/assets/main.css:76 | stylesheet |
| `.md` | `li + li { ... } (nested rule)` | src/assets/main.css:76 | stylesheet |
| `.md` | `a { ... } (nested rule)` | src/assets/main.css:76 | stylesheet |
| `.md` | `code { ... } (nested rule)` | src/assets/main.css:76 | stylesheet |
| `.md` | `pre { ... } (nested rule)` | src/assets/main.css:76 | stylesheet |
| `.md` | `blockquote { ... } (nested rule)` | src/assets/main.css:76 | stylesheet |
| `.md` | `img { ... } (nested rule)` | src/assets/main.css:76 | stylesheet |
| `.md` | `hr { ... } (nested rule)` | src/assets/main.css:76 | stylesheet |
| `.md` | `table { ... } (nested rule)` | src/assets/main.css:76 | stylesheet |
| `.md` | `:is(th, td) { ... } (nested rule)` | src/assets/main.css:76 | stylesheet |
| `.md` | `th { ... } (nested rule)` | src/assets/main.css:76 | stylesheet |
