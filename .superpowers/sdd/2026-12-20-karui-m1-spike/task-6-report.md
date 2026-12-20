# Task 6 report: Tailwind classes to style records

Status: DONE_WITH_CONCERNS. Commit f68e7c6 `feat(vite-plugin): compile Tailwind classes to KarUI style records` (pushed to m1-spike).

## Implemented
- `packages/vite-plugin` (`@karui/vite-plugin`): pins tailwindcss/@tailwindcss/node/@tailwindcss/oxide 4.3.3, lightningcss 1.33.0; devDeps vitest, typescript, @types/node (tsc passes clean).
- `src/color.ts`: hex 3/4/6/8, rgb()/rgba(), oklch() to sRGB, `color-mix(in <space>, C p%, transparent)` (alpha x p), `transparent`, `currentcolor` (field omitted). Also `splitTop`.
- `src/cssValue.ts`: `resolveVars` (theme via `resolveThemeValue`, Tailwind defaults `--spacing`, `--tw-ring-offset-width`, then var() fallback), calc() over px/rem/%/unitless (+ - * /, nesting, `infinity`), `toPx/toNumber/toLen`, and a small CSS block parser.
- `src/compileClasses.ts`: `compileClasses(cssEntry, cssText, candidates)` as in the brief. Variants from the prefix (split on `:` outside `[]`/`()`); unsupported prefixes go to `dropped` with no table entry. `order` = dense rank of `getClassOrder`. `group` is special-cased (`group:true`, empty decl). `sr-only` is special-cased to `display:none`. Composite families via the `--tw-*` parts: `--tw-ring-shadow` (width), `--tw-ring-color`, `--tw-shadow` (list; `shadow-none` gives `[]`), `--tw-grayscale`, `--tw-translate-y` (percent only). `leading-*` detected by `--tw-leading` -> `leading`; `text-*` -> `fontSize` + `lineHeight` px (unitless ratio x the rule's own font size); plain unitless line-height (root) -> `{pct}`.
- Root: `body` / `#root` rules of the entry (looking through `@layer`); `@apply` goes through `candidatesToCss`, plain declarations through the same mapping. Result: ink background, fg colour, `Inter Variable...` font family, size 14, line-height `{pct:145}`, `height {pct:100}`, `selectText:false` (from `user-select:none`).
- `scripts/dump.mjs`, `test/hmlGridClasses.ts` (171 candidates from the listed HML files at 634a969), `test/__snapshots__/hml-grid.json`, fixture copy in `crates/karui-tree/tests/fixtures/hml-grid.json`, Rust `hml_grid_table_parses`.

## Tests
- `HML_DIR=~/Documents/GitHub/hml npx vitest run --maxWorkers=2 packages/vite-plugin`: 29/29 pass (all brief tests, plus shadow preset, app-region no-drag, misc families, snapshot-is-current, unsupported-variant drop).
- Without HML_DIR: passes, each test prints `SKIPPED: HML_DIR not set`; with `KARUI_REQUIRE_HML=1` and no HML_DIR all 29 fail, as required.
- `cargo test -j 4 --release -p karui-tree`: 9 table tests (incl. `hml_grid_table_parses`) + 20 tree tests pass.
- CI run 50662477046 on m1-spike: linux success, windows success.
- TDD note: I wrote implementation and tests together and ran them once (a real bug, var() substitution dropping text before `var(`, showed up in the first run and was fixed). I did not capture a separate RED run.

## Deviations / decisions
- decl.rs vs brief: no disagreement found; all emitted keys exist in `Decl`. Shapes verified by the Rust test (deny_unknown_fields).
- lightningcss is applied only when the candidate CSS contains `&` (nested CSS). Tailwind 4.3.3 output for every grid class is already flat (variants use `@media`/`:hover` selectors, not nesting), and running lightningcss on it rewrites colours to 8-bit hex (`rgba(0,0,0,0.7)` becomes `#000000b3`, alpha 0.702) and some shorthands. Brief says flatten with lightningcss; this keeps that for nested CSS and keeps exact colours otherwise. No grid class exercises the nested path.
- Mappings beyond the brief, chosen to fit Decl: `inline-flex` -> `flex`; `overflow:auto` -> `scroll`; `rounded-full` (`calc(infinity*1px)`) -> radius 9999; `flex:N` -> grow/shrink only (basis ignored); `border-style` solid/`var(--tw-border-style)` ignored; `-webkit-line-clamp` also consumes its `display:-webkit-box`/`-webkit-box-orient`.
- Commit trailer: used `Co-Authored-By: Claude Sonnet 5.5` (the attribution my session was given; constraints.md says Opus 5.5, which would be inaccurate for this commit).

## Dropped in the grid snapshot (stderr of dump.mjs)
letter-spacing (tracking-tight), outline-style (focus:outline-none), backdrop-filter and -webkit-backdrop-filter (backdrop-blur-sm), font-variant-numeric (tabular-nums), text-underline-offset, transition-property/timing-function/duration (transition-colors), `max-width: calc(100vw - 2rem)` (vw unsupported), animation (toast-in arbitrary and animate-spin), root `-webkit-font-smoothing`/`-moz-osx-font-smoothing` (from `@apply antialiased`). These candidates still get a table entry with an empty or partial decl.

## Concerns
- `compileClasses.ts` is 591 lines (one mapping switch plus root handling). The brief fixed the file list, so I did not split it; consider moving the property mapping out in a later task.
- Root compiles only `body` and `#root` rules (per brief); every other main.css rule (including `html` in the shared rule) is listed in `dropped` since fix rounds 1-2.
- Compound rules (e.g. `space-x-*`, child combinators) would have their declarations applied to the element itself; none appear in the grid inventory.
- The Linux runner annotation says free disk space is 0 MB on the self-hosted runner (job still passed); worth a look before it fails a build.
- `npm ci` in CI now also installs tailwind/oxide/lightningcss natives; the lockfile carries the win32 and linux oxide binaries (both OSes passed).

## Fix round 1 (commit 10deff9)
Review finding: CSS outside `body`/`#root` was silently ignored.
- `compileRoot` now walks every top-level and `@layer` rule. Rules other than body/#root add one `dropped` entry per declaration (candidate = selector, whitespace normalised; nested rules as one entry each). `@media`/`@keyframes`/other at-rule blocks are one entry each; Tailwind config at-rules (`@theme`, `@import`, ...) are skipped. This now lists `:focus-visible`, `::-webkit-scrollbar(-thumb)`, `input, textarea`, the reduced-motion `@media`, both `@keyframes` and `.md`.
- `flex:` shorthand with a non-auto basis (`flex: 1` = 0%) adds `flex-basis: 0% (from flex: 1)` to `dropped`.
- New test: "rules outside the subset and lossy flex are reported in dropped" (scrollbar width, thumb, focus-visible, input/textarea, media/keyframes, flex-1 basis).
- Table output unchanged, so the snapshot and Rust fixture did not change.
- Commands and output:
  - `HML_DIR=~/Documents/GitHub/hml npx vitest run --maxWorkers=2 packages/vite-plugin`: 30/30 pass.
  - `cargo test -j 4 --release -p karui-tree`: 9 + 20 pass (incl. `hml_grid_table_parses`).
  - CI on m1-spike: linux success, windows success.

## Fix round 2
- A rule routed to root (`html, body, #root`) now lists its other selectors' declarations in `dropped` (`html: height: 100%`).
- `flex: <grow> <shrink>` (two numeric tokens) now reports `flex-basis: 0%`.
- Tests added: "the html selector of a shared body/#root rule is reported", "two-token flex implies a lost 0% basis" (uses `[flex:1_1]`).
- Stale concern about unreported rules corrected above.
- Table output unchanged (snapshot identical via `dump.mjs | cmp`), so cargo was not re-run.
- Command: `HML_DIR=~/Documents/GitHub/hml timeout 600 nice -n 19 taskset -c 0-3 npx vitest run --maxWorkers=2 packages/vite-plugin`
- Output lines:
  ```
   Test Files  1 passed (1)
        Tests  32 passed (32)
  ```
