### Task 6: Tailwind classes → style records

**Files:**
- Create: `packages/vite-plugin/package.json` (deps `tailwindcss@4.3.3`, `@tailwindcss/node@4.3.3`, `@tailwindcss/oxide@4.3.3`, `lightningcss@1.33.0`), `src/compileClasses.ts`, `src/cssValue.ts`, `src/color.ts`, `scripts/dump.mjs` (prints the table for the grid list; imports the `.ts` sources through Node 24's type stripping, so `src/` uses no TS-only syntax such as `enum`)
- Test: `packages/vite-plugin/test/compileClasses.test.ts`, `test/hmlGridClasses.ts` (the grid class list below), `test/__snapshots__/hml-grid.json`, `crates/karui-tree/tests/fixtures/hml-grid.json` (copy of the snapshot)
- Modify: `crates/karui-tree/tests/table.rs` (adds `hml_grid_table_parses`)

**Interfaces:**
- Produces:
  - `export async function compileClasses(cssEntry: string, cssText: string, candidates: string[]): Promise<{ table: { classes: Record<string, {variant: string; order: number; decl: object; group?: true}>; root: object }; dropped: { candidate: string; declaration: string }[] }>`
  - The `decl` objects follow Task 5's `Decl` JSON exactly (including its enum spellings).
  - `root` is the `Decl` of the CSS entry's `body` and `#root` rules (HML's `@layer base`: `@apply bg-ink text-fg font-sans`, `font-size: 14px`, `line-height: 1.45`, `height: 100%`). `@apply` goes through `candidatesToCss`; plain declarations go through the same value path. Spec §5.5 supports `main.css`, and spec §6 compares the same screen. `karui-tree` uses `deny_unknown_fields`, so any mismatch fails there.
- Approach:
  - Load the design system with `__unstable__loadDesignSystem(cssText, { base: dirname(cssEntry) })` from `@tailwindcss/node`, giving HML's `@theme`.
  - `designSystem.candidatesToCss(candidates)` returns the CSS for each candidate (nested CSS). Flatten it with lightningcss `transform`, with `targets` low enough to lower nesting.
  - Take `order` from `designSystem.getClassOrder(candidates)`, ranked into a u32.
  - Take the variant from the candidate's prefix: split on `:` outside `[]`. The prefix maps to the variants listed in Task 5. Any other prefix goes to `dropped`.
  - Values in `cssValue.ts`:
    - `var(--x, fallback)` resolves through the theme map (`designSystem.resolveThemeValue`) plus Tailwind's own defaults (`--spacing: 0.25rem`).
    - `calc()` handles `+ - * /` over px/rem/%/unitless, with 1rem = 16px.
  - Colours in `color.ts`: hex (3/4/6/8 digits), `rgb()`/`rgba()`, `oklch()` → sRGB, `color-mix(in oklab, C p%, transparent)` → C with alpha × p, `transparent`, and `currentcolor` (→ field omitted).
  - Composite families (Tailwind v4 builds these from `--tw-*` variables):
    - `ring-N` → `ringWidth`; `ring-<color>` → `ringColor`
    - `shadow` → the `shadow` preset list; `shadow-[...]` → a parsed list
    - `leading-*` → `leading`; `text-<size>` → `fontSize` + `lineHeight`
    - `-translate-y-1/2` → `translateYPct: -50`
    - `grid-cols-[repeat(auto-fill,minmax(Npx,1fr))]` → `gridCols: {"autoFill": {"minPx": N}}`; `grid-cols-N` → `{"repeat": N}`
    - `place-items-center` → `alignItems` + `justifyContent` center
    - `sr-only` → `display: none`
    - `truncate` → `truncate`; `line-clamp-N` → `lineClamp`
    - `[-webkit-app-region:drag]` → `appRegion`
    - `bg-[linear-gradient(<deg>deg,<c1>,<c2>)]` → `background.linear`
    - `grayscale-[x]` → `grayscale`
    - `select-text` → `selectText`
  - Any other declaration goes to `dropped`, including `letter-spacing`, `backdrop-filter`, `transition-*`, `animation`, `font-variant-numeric`, `text-underline-offset` and `outline-*`.

- [ ] **Step 1: Write the failing tests** (`compileClasses.test.ts`, run against HML's real `main.css`, read from `~/Documents/GitHub/hml/src/renderer/src/assets/main.css` with `base` at that file's directory; without `HML_DIR` they print `SKIPPED: HML_DIR not set`, and fail instead under `KARUI_REQUIRE_HML=1`):
  - `flex` → `{"display":"flex"}`
  - `px-6` → `paddingLeft {"px":24}`, `paddingRight {"px":24}`
  - `size-3.5` → `width` and `height` `{"px":14}`
  - `h-[38px]` → `height {"px":38}`
  - `text-sm` → `fontSize 14`, `lineHeight {"px":20}`
  - `leading-snug` → `leading {"px": 14*1.375}` with a 14px font size, or `{"pct":137.5}`. Pick the relative form; the test pins `{"pct":137.5}`.
  - `bg-ink` → `background.color` ≈ `[0.0588,0.0980,0.1137,1]` (#0f191d, tolerance 0.002)
  - `bg-ink/85` → alpha 0.85
  - `text-white` → `[1,1,1,1]`
  - `ring-1` → `ringWidth 1`; `ring-line` → `ringColor` #29404a
  - `group-hover:ring-ember/70` → variant `group-hover`, `ringColor` alpha 0.7
  - `hover:bg-raised` → variant `hover`
  - `disabled:hover:bg-transparent` → variant `disabled-hover`, alpha 0
  - `grid-cols-[repeat(auto-fill,minmax(148px,1fr))]` → `gridCols {"autoFill":{"minPx":148}}`
  - `-translate-y-1/2` → `translateYPct -50`
  - `aspect-[3/4]` → `aspectRatio 0.75`
  - `line-clamp-2` → `lineClamp 2`
  - `bg-[linear-gradient(160deg,#1f3a43,#132329)]` → `background.linear.angle 160`
  - `shadow-[0_16px_40px_-12px_rgba(0,0,0,0.7)]` → one shadow `{x:0,y:16,blur:40,spread:-12,color alpha 0.7}`
  - `[-webkit-app-region:drag]` → `appRegion "drag"`
  - `tracking-tight` → no decl fields, and `dropped` contains `letter-spacing`
  - `order_follows_tailwind`: the order of `px-3` is less than that of `pl-0`
  - `root_from_main_css`: `table.root` has `background.color` ink, `color` fg (#e3ece9), `fontSize 14`, and a `fontFamily` starting with `Inter Variable`
  - `every_grid_class_compiles`: every entry in `test/hmlGridClasses.ts` gets a table entry. That list is the complete class inventory of `App.tsx`, `GamePicker.tsx`, `GameCover.tsx`, `TitleBar.tsx` (grid state), `UpdatePill.tsx`, `Toast.tsx`, `ContextMenu.tsx` and `ui.tsx`'s `Button` (`ghost`, `quiet`, `primary`), `Icon`, `Spinner` and `MenuRows`, copied from those files at HML `634a969`.
- [ ] **Step 2: Run them and see them fail.** Run: `HML_DIR=~/Documents/GitHub/hml timeout 600 nice -n 19 taskset -c 0-3 npx vitest run --maxWorkers=2 packages/vite-plugin`. Expected: FAIL.
- [ ] **Step 3: Implement** `compileClasses.ts`, `cssValue.ts` and `color.ts` as above.
- [ ] **Step 4: Run the tests and see them pass.** Same command as Step 2. Expected: all pass. Then write `node packages/vite-plugin/scripts/dump.mjs` output for the grid list to `packages/vite-plugin/test/__snapshots__/hml-grid.json`. Copy that file to `crates/karui-tree/tests/fixtures/hml-grid.json`, and add the Rust test `hml_grid_table_parses` (`StyleTable::from_json` succeeds and resolves `"grid size-full place-items-center"`, and `root()` has a font size) to `crates/karui-tree/tests/table.rs`. Run `timeout 1800 nice -n 19 taskset -c 0-3 cargo test -j 4 --release -p karui-tree`. Expected: PASS. This proves the two sides agree on `Decl`.
- [ ] **Step 5: Commit.** Message: `feat(vite-plugin): compile Tailwind classes to KarUI style records`.

