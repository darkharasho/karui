# KarUI M1: Spike + Memory Gate Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Draw HML's game-grid screen from HML's real React components as native GPUI elements, with HML's real main process on the KarUI runtime answering over real IPC, and measure the whole app against Electron on Linux and Windows to reach the spec's go/no-go verdict.

**Architecture:** One process. GPUI owns the OS main thread. HML's main process runs on `karui-js` + `karui-electron` (copied from Rustron) on a `main-js` thread. Each window's renderer runs on its own thread in its own `karui-js` runtime, with React and `@karui/react-dom`. That renderer turns each React commit into one JSON batch of ops. The GPUI host applies a batch to a node tree and repaints once. GPUI events go back to the renderer as JSON and run through a React-style synthetic event layer. A Vite plugin compiles HML's Tailwind classes into a style table (`karui-styles.json`), and the host turns that table into GPUI styles.

**Tech Stack:** Rust 1.100, GPUI 0.3.0 + gpui_platform 0.3.0 (the versions sai-rs uses), mozjs 0.26.14 (SpiderMonkey 153, through the copied `karui-js`), React 19.3.1, react-reconciler 0.34.0, scheduler 0.28.0, Vite 8.3.4, Tailwind 4.3.3 (`@tailwindcss/node` `__unstable__loadDesignSystem`, `@tailwindcss/oxide` `Scanner`), `@vitejs/plugin-react` 6.1.2, lightningcss 1.33.0, vitest, Electron 44.8.0 (as the baseline only).

**Spec:** `docs/superpowers/specs/2026-12-20-karui-design.md`. This plan covers §6 "First gate" and §7 item 1. It builds on §5.1–5.6 only as far as the grid screen needs.

## Decisions this plan makes (spec §11 and the brief)

- **HML stays untouched for the spike.** The spike builds HML at a pinned commit (`634a969`, `main`, v1.12.3) and needs no change to HML's renderer source. The KarUI renderer build config lives in this repo (`apps/hml/vite.config.ts`, with `root` pointing at HML). The same HML commit therefore builds for both Electron and KarUI, which satisfies spec §6a without a fork. If a renderer source change turns out to be unavoidable, it goes on a local branch `karui` in `~/Documents/GitHub/hml`, written so it still works under `react-dom` (§6a). Pushing that branch is an owner step. The spike never uses a copied, adapted HML.
- **One renderer runtime per window, each on its own thread.** It is a second `karui_js::Runtime` with its own JSContext, sharing the process's one SpiderMonkey engine. This copies Rustron's proven fake-renderer pattern (`rustron-electron/src/fake/renderer.rs`). mozjs allows one JSContext per thread, and `karui-js`'s `Engine` creates exactly one global, so a "realm per window inside one context" would need new engine code. The spike measures the cost of a renderer runtime separately (Task 14: KarUI with and without a renderer runtime) so that M2 can decide. In the spike, preload and page share one global, as in Rustron D5. Real realm isolation (§5.7) is M3's job.
- **Op protocol.** The format is JSON arrays (defined in Task 4). Container id `0` is the window root (`#root`). Container id `1` is the body layer: portals to `document.body` and `position: fixed` nodes, painted above the root. Instance ids start at 2. In JS a container is a plain object `{ __karuiContainer: 0 | 1 }` (Task 4).
- **Class lookup happens in the host.** The renderer sends `className` strings as they are. `karui-tree` splits each string, looks it up in `karui-styles.json`, and caches the result per string.
- **Images are decoded by the host, not by GPUI's asset loader.** The host fetches the bytes (https, or the app's own scheme through `protocol.handle`) and decodes them with `image`. It then downscales them to the element's laid-out size × scale factor and hands GPUI an `ImageSource::Render(Arc<RenderImage>)`. GPUI keeps a CPU copy of every decoded frame, so full-size covers (600×900) would sink the memory gate. `loading="lazy"` images load only when on screen.
- **"Recorded data behind it"** means HML's real main and real services, run against a seeded `appData`. The fixture `bench/fixtures/hml-profile/` holds a synthetic `settings.json` and the catalog cache HML itself fetched from Thunderstore on Electron, recorded once in Task 9. The bench copies it fresh for every run and refreshes `fetchedAt`, so neither engine fetches the catalog. Cover images still come from the network for both engines, as in Rustron M1.
- **The gate rows are:** launch → first screen and memory (Linux PSS / Windows private bytes), as spec §6 says. Completed runs (6 per engine) is a validity precondition: short of it, the report says INCOMPLETE and the bench is rerun, not NO-GO. JS errors and the IPC round trip are measured and reported but don't gate. Scroll and typing rows are deferred to M2, because the spec's go/no-go only needs memory and launch.
- **"First screen"** means the first painted frame after the tree holds 10 or more `img` nodes reachable from the root. Rustron M1's probe used the same threshold (`querySelectorAll('img').length >= 10`, then a rAF).
- **Toolchain:** Rust 1.100, as in sai-rs. If mozjs 0.26.14 fails to build on 1.100, fall back to 1.99.1 (Rustron's) and record why.

## Owner steps (not for implementers; do not do these)

1. Create the public GitHub repo `darkharasho/karui` and approve the first push. Nothing in this plan pushes until the owner says so.
2. Register a self-hosted Linux runner for `darkharasho/karui` with the labels `self-hosted, Linux, X64, karui`. Rustron's runner is registered to the rustron repo only.
3. Before any release work (not in M1), set the Azure signing secrets with `~/.claude/templates/windows-signing/set-azure-signing-secrets.sh karui`.

## Global Constraints

- Heavy commands (cargo build/test, `npm ci`, Vite builds, the bench) run under `nice -n 19 taskset -c 0-3`. Cargo always gets `-j 4`. Long commands are wrapped in `timeout` (builds `timeout 3600`, tests `timeout 1800`, the bench `timeout 2400`).
- No interactive commands (no `git rebase -i`, no prompts, no `npm init` without `-y`).
- Local Rust builds that touch mozjs (`karui-js`, `karui-electron`, `karui-renderer`, `karui-host`) need `source ~/.cache/rustron-libs/env.sh` first (it sets `LIBRARY_PATH` and `CXX`).
- Every cargo command for `karui-renderer` and `karui-host` (tests included) uses `--release`, so SpiderMonkey is built once and `target/release/karui` is never stale. Hand checks start with `cargo build -j 4 --release -p karui-host`.
- vitest always runs with `--maxWorkers=2`.
- The owner's real name never appears in code, docs, commits, fixtures, logs or release text; the public name is `darkharasho`. Fixtures must not contain home-directory paths either. Before every commit, run `git diff --cached | grep -inE "/home/|/Users/|C:\\\\Users"` and grep for the owner's real name; both must print nothing.
- Commit after each task. Messages end with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`. Never push; pushing is an owner step.
- Read-only outside this repo: `~/Documents/GitHub/rustron-m3` (frozen at `0efed0a`), `~/Documents/GitHub/hml`, `~/Documents/GitHub/sai-rs`. Copy from them; never edit them. The one exception is the optional HML branch described above, and only if a task says so.
- Pin these exact versions: `gpui = "=0.3.0"`, `gpui_platform = { version = "=0.3.0", features = ["font-kit", "wayland", "x11"] }`, `mozjs = "=0.26.14"`, `react-reconciler@0.34.0`, `react@19.3.1`, `scheduler@0.28.0`, `tailwindcss@4.3.3`, `@tailwindcss/node@4.3.3`, `@tailwindcss/oxide@4.3.3`, `lightningcss@1.33.0`, `vite@8.3.4`, `@vitejs/plugin-react@6.1.2` (HML's installed versions).
- Spike gate (spec §6, verbatim): "**Go** if memory ≤ 50% of Electron's on both and launch is no slower; otherwise stop and report." Only these two rows gate. Launch tolerance is 5%, as in Rustron's bench, and the results always print the raw launch ratio. Completed runs is a validity precondition (INCOMPLETE → rerun); JS errors are reported, not gating.
- Skipped tests must say so: a test that can't run prints `SKIPPED: <reason>` and returns, and fails instead when `KARUI_REQUIRE_STAGE=1` (stage-dependent tests) or `KARUI_REQUIRE_HML=1` (`HML_DIR`-dependent tests) is set.
- A GPU is required (spec §3). When no usable GPU is found, the process prints a message naming the problem and exits with code 3. It never shows a blank window or crashes silently.
- The UI thread never blocks on JS (Rustron M3 D1).
- The spike supports only what the grid screen needs (inventory in Task 6/10/11). Anything else follows these rules:
  - unknown tag: rendered as `div`, with one `karui: unknown tag <x>` warning per tag
  - unknown class: ignored, with one warning per class
  - CSS declaration outside the subset: dropped, and listed in `karui-styles.report.txt`. This is a spike-only deviation from spec §5.5 (build-time error); M2 restores the error.

## Review Focus

1. **Covers fail to load (offline, 404, an unsupported format).** `img` must emit `error` once per `src`, so that HML's `useFallbackSrc` moves to the next URL and finally to the initials tile. It must never stay blank or retry forever. Test: Task 13 `unreachable_src_emits_one_error`.
2. **Window resize.** The auto-fill grid must recompute its column count, and lazy images that scroll or resize into view must load. Test: Task 11 `autofill_columns_follow_width` and Task 13 `lazy_image_loads_when_visible`.
3. **A renderer exception** (a throwing handler, or Ctrl+F reaching `document.querySelector`, which isn't provided) must log an error, count toward JS errors, and leave the window responsive. Test: Task 8 `throwing_handler_keeps_runtime_alive`.
4. **Unknown classes, tags or props in HML's code** must not crash or stop rendering. Test: Task 5 `unknown_class_is_ignored_once` and Task 11 `unknown_tag_renders_as_div`.
5. **Closing the window** (title-bar ×, or the OS close button) must quit the whole app: main JS thread, renderer thread and process, with exit code 0 and no orphaned thread. Test: Task 10 `window_close_quits_app` (headless) and a by-hand check in Task 12.

---

## File structure

```
karui/
  Cargo.toml                      workspace (members crates/*), Rustron's Cargo.lock as the seed
  rust-toolchain.toml             1.100
  package.json                    npm workspaces: packages/*, apps/*
  LICENSE                         MIT (from Rustron)
  crates/karui-js/                copy of rustron-js (renamed)
  crates/karui-electron/          copy of rustron-electron (renamed)
  crates/karui-bench/             copy of rustron-bench, adapted (Task 14)
  crates/karui-tree/              NEW: op decoding, node tree, props, style table + Decl (no GPUI)
  crates/karui-renderer/          NEW: renderer runtime thread (karui-js + DOM shims), no GPUI
  crates/karui-host/              NEW: lib `karui_host` + binary `karui`: GPUI host + headless mode
    src/lib.rs                    declares the modules below (integration tests use them)
    src/main.rs                   thin CLI over the lib
    src/launch.rs                 main-js thread, command pump, GPU check
    src/commands.rs               UiCommand handling shared by GPUI and headless modes
    src/headless.rs               headless UI (no GPUI) for tests/CI
    src/view.rs                   WindowView: Tree → GPUI elements
    src/style_map.rs              Decl/ResolvedStyle → gpui StyleRefinement
    src/events.rs                 GPUI events → renderer event JSON
    src/text_input.rs             trimmed copy of sai-rs crates/ui/src/text_input.rs
    src/images.rs                 fetch/decode/downscale/cache
    src/svg.rs                    inline <svg> subtree → markup
    src/bench.rs                  first-screen report
  packages/react-dom/             @karui/react-dom (TypeScript): host config, ops, events, elements
  packages/vite-plugin/           @karui/vite-plugin: alias, CSS capture, Tailwind → style table
  apps/hml/vite.config.ts         KarUI renderer build of HML (root = HML checkout)
  scripts/stage-hml.mjs           builds HML both ways into target/stage/{electron,karui}
  bench/                          probe.js, ipc/ (copied), fixtures/hml-profile/, record/
  tests/electron/, tests/node-parallel/, tools/electron-ref/   copied from Rustron
  .github/workflows/ci.yml
  docs/results/                   2026-12-m1-linux.md, 2026-12-m1-windows.md, m1-decision.md
```

---

### Task 1: Workspace with the copied runtime crates

**Files:**
- Create: `Cargo.toml`, `rust-toolchain.toml`, `.gitignore`, `LICENSE`, `Cargo.lock` (seeded from Rustron)
- Create (copied): `crates/karui-js/**`, `crates/karui-electron/**`, `crates/karui-bench/**`, `tests/electron/**`, `tests/node-parallel/**`, `tools/electron-ref/**`, `bench/probe.js`, `bench/electron-base/**`, `bench/ipc/**`

**Interfaces:**
- Produces:
  - crates `karui-js` (lib `karui_js`, bins `karui-node`, `karui-ext-test`), `karui-electron` (lib `karui_electron`, bin `karui-electron-test`) and `karui-bench` (bin `karui-bench`)
  - the public APIs, the same as Rustron's: `karui_js::{Runtime, RuntimeOptions, MainEntry, Extension, ErrorPolicy, OpRegistry, OpState, OpValue, OpError, LocalBoxFuture}` and `karui_electron::{extension, run_main_process, run_script, channel, UiPort, UiHandle, UiCommand, UiEvent, AppSpec, renderer_user_script, RendererConfig, transport_text, deliver_script, ELECTRON_VERSION, JS_SOURCES}`
  - `JS_SOURCES` is already `pub static` (generated by `build.rs`); `karui-renderer` uses it for `shared/codec.js` and `renderer/*.js`.

- [ ] **Step 1: Copy from the frozen commit into this worktree** (the checkout on branch `m1-spike`, not the main `~/Documents/GitHub/karui` checkout). From the worktree root, run `git -C ~/Documents/GitHub/rustron-m3 archive 0efed0a crates/rustron-js crates/rustron-electron crates/rustron-bench tests bench tools LICENSE Cargo.lock | tar -x -C "$(git rev-parse --show-toplevel)"`. Then plain `mv` each `crates/rustron-*` to `crates/karui-*` (the files are untracked, so `git mv` would fail). `tools/hml-tests/` comes along; keep it.
- [ ] **Step 2: Rename at crate level only.** Change package names, lib names, bin names, `rustron_js::`/`rustron_electron::` paths, `include_str!` paths and the env var `RUSTRON_REQUIRE_NODE` → `KARUI_REQUIRE_NODE`. Leave JS-internal identifiers alone (`__rustronDeliver`, the `\u{1}rustron:` transport marker, `RustronSingleton`, the `// rustron-only:` test headers), and list them in `docs/notes/rename-later.md`, together with "merge the fake renderer (`karui-electron/src/fake/renderer.rs`) onto `karui-renderer`" (Task 8 starts as a copy of it). Write the root `Cargo.toml` with `members = ["crates/*"]`, `resolver = "2"`, and `[workspace.package] license = "MIT"` and `edition = "2021"` (every copied crate has `edition.workspace = true`; new crates set `edition = "2024"` themselves). Write `rust-toolchain.toml` with `channel = "1.100"`, `profile = "minimal"` and `components = ["rustfmt", "clippy"]`. Write `.gitignore`: `target/`, `node_modules/`, `/results/`, `tests/node-parallel/.tmp.*`.
- [ ] **Step 3: Build and test.**
  Run: `source ~/.cache/rustron-libs/env.sh && timeout 3600 nice -n 19 taskset -c 0-3 cargo test -j 4 --release -p karui-js -p karui-electron`
  Expected: every test that passes in Rustron at `0efed0a` passes. Cargo prunes the Servo packages from `Cargo.lock` by itself. If mozjs fails to build on 1.100, set the toolchain to `1.99.1`, record the error in `docs/notes/toolchain.md`, and rerun.
- [ ] **Step 4: Run the node-parallel suite.**
  Run: `source ~/.cache/rustron-libs/env.sh && timeout 1800 nice -n 19 taskset -c 0-3 cargo build -j 4 --release -p karui-js && node tests/node-parallel/run.mjs --runtime target/release/karui-node`
  Expected: the same pass count Rustron's CI reports.
- [ ] **Step 5: Commit.** Message: `chore: copy Rustron's runtime crates as karui-js, karui-electron, karui-bench`.

### Task 2: `karui` binary: GPUI and SpiderMonkey in one process, plus the GPU check

**Files:**
- Create: `crates/karui-host/Cargo.toml` (lib `karui_host` plus `[[bin]] name = "karui", path = "src/main.rs"`), `src/lib.rs` (declares `launch` now; later tasks add their modules here), `src/main.rs` (thin CLI over the lib), `src/launch.rs`
- Test: `crates/karui-host/tests/smoke.rs` (integration tests reach the lib, never the bin)

**Interfaces:**
- Consumes: `karui_js::Runtime` (Task 1)
- Produces:
  - `pub fn gpu_error_message(detail: &str) -> String` (in `launch.rs`). Exact copy: `"KarUI needs a working GPU (Vulkan on Linux, Direct3D 11 on Windows) and couldn't start one: {detail}"`.
  - `pub const EXIT_NO_GPU: i32 = 3;`
  - CLI `karui --smoke`: evaluates `1 + 1` in a `karui_js::Runtime` on a thread named `main-js`, opens a 400×300 GPUI window, waits for the first frame (`Window::on_next_frame`), prints `smoke: js=2 frame=ok` and exits 0.
- Deps:
  - `gpui`, `gpui_platform` (pinned as in Global Constraints), `async-channel = "2"`, `anyhow`, `serde_json`, `image = { version = "0.25", default-features = false, features = ["png", "jpeg", "webp", "gif"] }`, `ureq = "2"`
  - path deps: `karui-js`, `karui-electron`, `karui-tree`, `karui-renderer`. Add the last two when they exist (Tasks 5 and 8).
  - Edition 2024.

- [ ] **Step 1: Write the failing test.** `smoke.rs::gpu_message_names_the_problem` asserts that `gpu_error_message("No GPU adapters found")` contains both `"needs a working GPU"` and `"No GPU adapters found"`.
- [ ] **Step 2: Run it and see it fail.** Run: `source ~/.cache/rustron-libs/env.sh && timeout 3600 nice -n 19 taskset -c 0-3 cargo test -j 4 --release -p karui-host --test smoke`. Expected: a compile error, because `gpu_error_message` isn't defined.
- [ ] **Step 3: Implement `launch.rs` and `main.rs`.**
  - Bootstrap GPUI the way sai-rs does (`crates/app/src/main.rs:177-210`): `gpui_platform::application().with_quit_mode(QuitMode::LastWindowClosed).run(...)`.
  - Linux GPU failure: await the `Task` that `open_window` returns. On `Err(e)`, print `gpu_error_message(&format!("{e:#}"))` to stderr and exit `EXIT_NO_GPU`.
  - Windows GPU failure: D3D11 failure panics inside `run` (`gpui_platform_windows` `platform.rs:405-423`, `"failed to initialize graphics"`). Install a `std::panic::set_hook` before `run` that recognises a payload containing `"failed to initialize graphics"`. It prints the same message, also shows it in a `MessageBoxW` because Windows apps have no console, and calls `std::process::exit(EXIT_NO_GPU)`.
- [ ] **Step 4: Run the test and see it pass.** Same command as Step 2 (with `source env.sh`). Expected: PASS.
- [ ] **Step 5: Check by hand (Linux).** Run `source ~/.cache/rustron-libs/env.sh && timeout 3600 nice -n 19 taskset -c 0-3 cargo run -j 4 --release -p karui-host -- --smoke`. Expected stdout: `smoke: js=2 frame=ok`, exit 0. This proves mozjs and GPUI link and run together.
- [ ] **Step 6: Commit.** Message: `feat(host): karui binary links GPUI with karui-js; GPU check`.

### Task 3: CI on Linux (self-hosted) and Windows (windows-latest)

**Files:**
- Create: `.github/workflows/ci.yml`

**Interfaces:**
- Consumes: Tasks 1–2
- Produces:
  - Workflow `CI`, `on: push` only (the repo is public, and the Linux runner is self-hosted), `permissions: contents: read`.
  - Job `build`, matrix `linux` on `[self-hosted, Linux, X64, karui]` and `windows` on `windows-latest`, `fail-fast: false`, `timeout-minutes: 180`.
  - Later tasks append steps to this job: Tasks 4, 5, 8 and 10–13 each add their test command as a CI step (both OSes) in their commit step. Task 15 adds `workflow_dispatch`.

- [ ] **Step 1: Copy Rustron's Windows prerequisites verbatim** from `~/Documents/GitHub/rustron-m3/.github/workflows/ci.yml`:
  - `KyleMayes/install-llvm-action@v2` with version `"20.1"`, and `LIBCLANG_PATH`
  - MozTools 4.0 from `https://github.com/servo/servo-build-deps/releases/download/msvc-deps/moztools-4.0.zip`, with `MOZTOOLS_PATH`
  - `CC=CXX=clang-cl.exe`
  - `CFLAGS`/`CXXFLAGS`/`BINDGEN_EXTRA_CLANG_ARGS=-D_ALLOW_COMPILER_AND_STL_VERSION_MISMATCH`
  - `Swatinem/rust-cache@v2`
  - `actions/setup-node@v4` with Node `24.22.3`
  - Drop the Servo-only steps (long paths, `CARGO_NET_GIT_FETCH_WITH_CLI`, ANGLE DLLs, the host e2e repeats).
  - Linux: `clean: false` on checkout (it keeps `target/`), `CARGO_BUILD_JOBS=4`, and commands under `nice -n 19`.
  - Top-of-file comment: say the Linux runner must be registered by the owner with label `karui`.
- [ ] **Step 2: Add the test steps.**
  - `cargo test -p karui-js --release` with `KARUI_REQUIRE_NODE=1`
  - `cargo test -p karui-electron --release` with `KARUI_REQUIRE_NODE=1` (its `codec_suite.rs` reads it too)
  - `cargo build --release -p karui-host -p karui-bench`
  - Windows only: `target/release/karui.exe --smoke` (this proves WARP / the Basic Render Driver gives GPUI a D3D11 device on a GPU-less VM)
- [ ] **Step 3: Lint the workflow locally.** Run `npx --yes action-validator .github/workflows/ci.yml` if available, else `python3 -c "import yaml,sys;yaml.safe_load(open('.github/workflows/ci.yml'))"`. Expected: no errors.
- [ ] **Step 4: Commit.** Message: `ci: Linux (self-hosted, karui label) and Windows builds and tests`.
- [ ] **Step 5: Wait for the owner.** Once Owner steps 1–2 are done and the owner approves a push, confirm both jobs go green, including the Windows `--smoke` step. If Windows `--smoke` fails because there is no adapter, stop and report: the Windows gate would then need a GPU runner, which is an owner decision.

### Task 4: `@karui/react-dom`: host config and batched ops

**Files:**
- Create: `package.json` (root, `"private": true`, `"workspaces": ["packages/*", "apps/*"]`), `package-lock.json` (root, committed; CI runs `npm ci`), `packages/react-dom/package.json` (with an `exports` map for `.` and `./client`), `tsconfig.json`, `src/index.ts`, `src/client.ts`, `src/hostConfig.ts`, `src/ops.ts`, `src/elements.ts`, `src/bridge.ts`
- Test: `packages/react-dom/test/hostConfig.test.tsx`

**Interfaces:**
- Produces (op encoding, the contract with `karui-tree`). A batch is the JSON text of an array of ops:
  - `["c", id, tag, props]` creates an element
  - `["t", id, text]` creates a text node
  - `["p", id, set, unset]` sets props: `set` is an object of changed props, `unset` an array of removed keys
  - `["x", id, text]` sets text
  - `["a", parent, child]` appends
  - `["i", parent, child, before]` inserts before
  - `["r", parent, child]` removes, freeing the subtree
  - `["clear", container]` clears a container
- Container ids: `0` is the root and `1` is the body layer. Instance ids start at 2.
- Container objects: in JS a container is a plain object `{ __karuiContainer: 0 | 1 }`. Task 8's `dom.js` returns these for `getElementById('root')` and `document.body`; react-dom reads the field to get the id (it can't share classes with `dom.js`, which runs before the bundle). Tests build the same shape.
- Props encoding:
  - `children` is never sent.
  - Function props named `on[A-Z]*` are sent as `true` (meaning "has a handler"); other function props are dropped.
  - `style` is sent as an object, and `className` as a string.
  - `ref` and `key` are never sent.
- Bridge: `globalThis.__karui: { commit(batch: string): void; setDispatcher(fn: (eventJson: string) => void): void }`. The renderer runtime provides it (Task 8), and tests provide a fake.
- Element objects: `class KarElement { id: number; tagName: string; props: Record<string, unknown>; parent: KarElement | Container | null; value?: string; focus(): void; blur(): void; select(): void; offsetWidth: number; offsetHeight: number; offsetParent: object | null; isContentEditable: false; contains(node): boolean }`.
  - Subclasses `KarInputElement`, `KarTextAreaElement`, `KarSelectElement`.
  - `src/elements.ts` installs `globalThis.HTMLElement`, `HTMLInputElement`, `HTMLTextAreaElement` and `HTMLSelectElement` as these classes when they're absent. HML's `focusSearch` uses `instanceof`.
  - In the spike, `focus()`/`blur()`/`select()` send `["p", id, {"__focus": true}, []]` (or `__blur`/`__select`). During a commit they join that commit's batch. Outside a commit they queue a microtask that commits a batch holding only the pending pseudo-ops (HML's Ctrl+F calls `focus()`+`select()` with no state change, so no commit follows). `offsetWidth`/`offsetHeight` return 0 and `offsetParent` returns `{}`. Documented as spike stubs.
- Exports:
  - `@karui/react-dom`: `createPortal(children, container, key?)` and `flushSync(fn)`
  - `@karui/react-dom/client`: `createRoot(container: unknown): { render(el): void; unmount(): void }`, which ignores `container` and always uses container 0
  - `document.body` (provided by the Task 8 shim) maps to container 1.

- [ ] **Step 1: Write the failing tests** (vitest, Node environment, fake `__karui` capturing batches):
  - `first_render_is_one_batch`: rendering `<div className="flex"><span>hi</span></div>` commits exactly one batch, equal to `[["c",4,"div",{"className":"flex"}],["c",3,"span",{}],["t",2,"hi"],["a",3,2],["a",4,3],["a",0,4]]`. React creates instances bottom-up, so the text node gets id 2. Ops are emitted pre-order at attach time (see Step 3).
  - `update_sends_only_changed_props`: re-rendering with `className="grid"` and an `onClick` added sends `[["p",4,{"className":"grid","onClick":true},[]]]`.
  - `discarded_render_sends_nothing`: an instance created by a render that never commits (a `startTransition` update superseded by a sync update) never appears in any batch.
  - `removed_prop_is_unset`: dropping `title` sends `["p",id,{},["title"]]`.
  - `text_update`: `{"a"}` → `{"b"}` sends `["x",id,"b"]`.
  - `keyed_reorder_uses_insert`: swapping two keyed `li` sends an `"i"` op.
  - `portal_to_body_targets_container_1`: `createPortal(<div/>, document.body)` (with a stub `document.body = { __karuiContainer: 1 }` in the test) appends to parent `1`.
  - `unmount_removes_from_root`: `root.unmount()` sends `["r",0,4]`.
  - `focus_outside_commit_is_sent`: calling `focus()` on a mounted input outside any render produces, after a microtask, exactly one batch `[["p",id,{"__focus":true},[]]]`.
- [ ] **Step 2: Run them and see them fail.** Run: `nice -n 19 taskset -c 0-3 npm i -w packages/react-dom react@19.3.1 react-reconciler@0.34.0 scheduler@0.28.0 && nice -n 19 taskset -c 0-3 npm i -D -w packages/react-dom vitest typescript @types/react && timeout 600 nice -n 19 taskset -c 0-3 npx vitest run --maxWorkers=2 packages/react-dom`. Expected: FAIL (the modules don't exist yet).
- [ ] **Step 3: Implement the host config** against react-reconciler 0.34.0's actual field list (`cjs/react-reconciler.development.js` lines 18544–18723; its README is out of date).
  - Mode flags: `supportsMutation: true`; `supportsPersistence`, `supportsHydration`, `supportsResources`, `supportsSingletons` and `supportsTestSelectors` all `false`. `isPrimaryRenderer: true`.
  - Commit signatures:
    - `commitUpdate(instance, type, oldProps, newProps, internalHandle)` computes the prop diff itself (there is no `prepareUpdate` in React 19).
    - `finalizeInitialChildren(instance, type, props, hostContext)` returns `false`.
    - `shouldSetTextContent` always returns `false`.
  - Priority: `setCurrentUpdatePriority`/`getCurrentUpdatePriority`/`resolveUpdatePriority` keep a module variable that defaults to `DefaultEventPriority` (32).
  - Required no-ops (not `undefined`), because transition commits call them: `trackSchedulerEvent`, `resolveEventType` (→ `null`), `resolveEventTimeStamp` (→ `-1.1`), `shouldAttemptEagerTransition` (→ `false`), `maySuspendCommit`, `maySuspendCommitOnUpdate`, `maySuspendCommitInSyncRender` (→ `false`), `preloadInstance` (→ `true`), `startSuspendingCommit` (→ `null`), `suspendInstance`, `suspendOnActiveViewTransition`, `waitForCommitToBeReady` (→ `null`), `getSuspendedCommitReason` (→ `null`), `NotPendingTransition: null`, `HostTransitionContext: React.createContext(null)`, `resetFormInstance`, `detachDeletedInstance`, `preparePortalMount`, `bindToConsole` (→ `console[methodName].bind(console, ...args)`).
  - Scheduling: `scheduleTimeout = setTimeout`, `cancelTimeout = clearTimeout`, `noTimeout = -1`, `supportsMicrotasks: true`, `scheduleMicrotask = queueMicrotask` (with a `Promise.resolve().then` fallback).
  - Render-phase hooks (`createInstance`, `createTextInstance`, `appendInitialChild`) only build JS objects, with `sent = false`. Ops are emitted only by commit-phase mutations (`appendChild*`, `insert*`, `remove*`, `commitUpdate`, `commitTextUpdate`, `clearContainer`). When an unsent instance is attached, first emit its subtree in pre-order: create the node, then for each child emit the child's subtree and append it to the node. Mark them sent, then emit the attach op. This keeps renders that never commit out of the host.
  - `prepareForCommit` starts a batch array. `resetAfterCommit` calls `__karui.commit(JSON.stringify(batch))` only when the batch is non-empty.
  - Root: `createContainer(container0, 1 /*ConcurrentRoot*/, null, false, null, '', onUncaught, onCaught, onRecoverable, null)`, with the three error callbacks calling `console.error`. Render with `updateContainer`; unmount with `updateContainerSync(null, …)` + `flushSyncWork()`.
- [ ] **Step 4: Run the tests and see them pass.** Same command as Step 2. Expected: 9 passed.
- [ ] **Step 5: Commit** (including the root `package-lock.json`). Add the CI step `npm ci && npx vitest run --maxWorkers=2 packages/react-dom` to `ci.yml`. Message: `feat(react-dom): react-reconciler host config sending one op batch per commit`.

### Task 5: `karui-tree`: ops, node tree, props, style table

**Files:**
- Create: `crates/karui-tree/Cargo.toml` (deps `serde`, `serde_json`, `thiserror`; edition 2024), `src/lib.rs`, `src/ops.rs`, `src/tree.rs`, `src/props.rs`, `src/decl.rs`, `src/table.rs`
- Test: `crates/karui-tree/tests/tree.rs`, `crates/karui-tree/tests/table.rs`

**Interfaces:**
- Consumes: the op encoding from Task 4.
- Produces:
  - `pub enum Op { Create { id: u64, tag: String, props: serde_json::Map<String, Value> }, Text { id: u64, text: String }, SetProps { id: u64, set: Map, unset: Vec<String> }, SetText { id: u64, text: String }, Append { parent: u64, child: u64 }, Insert { parent: u64, child: u64, before: u64 }, Remove { parent: u64, child: u64 }, Clear { container: u64 } }`
  - `pub fn decode_batch(json: &str) -> Result<Vec<Op>, TreeError>`
  - `pub const ROOT: u64 = 0; pub const BODY: u64 = 1;`
  - `pub struct Tree`, with:
    - `new() -> Tree`
    - `apply(&mut self, ops: Vec<Op>) -> Result<Applied, TreeError>`: atomic (spec §5.3). It validates the whole batch first (referenced ids exist or are created earlier in the batch, created ids are fresh) and mutates only if every op is valid; on `Err` the tree is unchanged.
    - `node(&self, id: u64) -> Option<&Node>`
    - `children(&self, id: u64) -> &[u64]`
    - `parent(&self, id: u64) -> Option<u64>`
    - `count_reachable(&self, tag: Tag) -> usize`
  - `pub struct Applied { pub focus: Option<u64>, pub blur: Option<u64>, pub select: Option<u64>, pub removed: Vec<u64> }` (pulled from the `__focus`/`__blur`/`__select` pseudo-props; these are never stored)
  - `pub struct Node { pub kind: NodeKind, pub parent: Option<u64>, pub children: Vec<u64> }`
  - `pub enum NodeKind { Element { tag: Tag, props: Props }, Text(String) }`
  - `pub enum Tag { Div, Span, P, H1, H2, H3, Header, Main, Section, Ul, Li, Label, Button, Input, Img, Svg, Path, Rect, Circle, Dialog, Unknown(String) }`. `Tag::parse(&str)` maps every block or inline tag in that list. Spike rendering treats every non-svg, non-input, non-img element as a `div`, styled by its classes only. The spike has no user-agent stylesheet.
  - `pub struct Props`:
    - fields: `class_name: Option<Arc<str>>`, `style: Option<Decl>`, `src: Option<String>`, `value: Option<String>`, `placeholder: Option<String>`, `input_type: Option<String>`, `disabled: bool`, `auto_focus: bool`, `title: Option<String>`, `lazy: bool`, `events: EventMask`, `svg: BTreeMap<String, String>`
    - `svg` holds `viewBox d fill fillRule stroke strokeWidth strokeLinejoin strokeLinecap strokeOpacity rx width height cx cy r x y`.
    - `pub fn merge(&mut self, set: &Map, unset: &[String])`
  - `pub struct EventMask(u32)` with consts `CLICK, CONTEXT_MENU, MOUSE_DOWN, MOUSE_UP, MOUSE_ENTER, MOUSE_LEAVE, CHANGE, KEY_DOWN, ERROR, LOAD, FOCUS, BLUR`.
  - `pub struct Decl`: every field `Option`, `#[serde(rename_all = "camelCase", deny_unknown_fields)]`. This is the contract with Task 6.
    - Every enum below has `#[serde(rename_all = "camelCase")]`, and struct variants also `rename_all_fields = "camelCase"`. JSON forms: Display `"flex"|"grid"|"block"|"none"`; Position `"relative"|"absolute"|"fixed"`; Align `"start"|"center"|"end"|"stretch"|"between"`; Overflow `"visible"|"hidden"|"scroll"`; Cursor `"default"|"pointer"|"notAllowed"|"text"`; AppRegion `"drag"|"noDrag"`; text align `"left"|"center"|"right"`; flex direction `"row"|"column"`; `background` `{"color":[r,g,b,a]}` or `{"linear":{"angle":n,"from":[..],"to":[..]}}`; `gridCols` `{"repeat":n}` or `{"autoFill":{"minPx":n}}`.
    - Layout and box: `display: Display{Flex,Grid,Block,None}`, `position: Position{Relative,Absolute,Fixed}`, `top/right/bottom/left: Len`, `flex_direction: {Row,Column}`, `flex_wrap: bool`, `flex_grow: f32`, `flex_shrink: f32`, `align_items` and `align_self` and `justify_content: Align{Start,Center,End,Stretch,Between}`, `column_gap/row_gap: Len`, `grid_cols: GridCols{Repeat(u16) | AutoFill{min_px: f32}}`, `width/height/min_width/min_height/max_width/max_height: Len`, `aspect_ratio: f32`, `margin_top/right/bottom/left`, `padding_top/right/bottom/left: Len`, `overflow_x/overflow_y: Overflow{Visible,Hidden,Scroll}`, `border_top/right/bottom/left_width: f32`, `border_color: Rgba`, `radius: f32`
    - Paint and effects: `background: Background{Color(Rgba) | Linear{angle: f32, from: Rgba, to: Rgba}}`, `shadow: Vec<Shadow{x,y,blur,spread: f32, color: Rgba}>`, `ring_width: f32`, `ring_color: Rgba`, `opacity: f32`
    - Text: `color: Rgba`, `font_family: Vec<String>`, `font_size: f32`, `font_weight: u16`, `line_height: Len`, `leading: Len`, `text_align: {Left,Center,Right}`, `nowrap: bool`, `truncate: bool`, `line_clamp: u32`, `underline: bool`
    - Interaction and misc: `cursor: {Default,Pointer,NotAllowed,Text}`, `pointer_events_none: bool`, `visibility_hidden: bool`, `grayscale: f32`, `object_fit_cover: bool`, `z_index: i32`, `translate_y_pct: f32`, `app_region: {Drag,NoDrag}`, `select_text: bool`
  - `pub enum Len { Px(f32), Pct(f32), Auto }` with JSON forms `{"px":n}`, `{"pct":n}` and `"auto"`.
  - `pub struct Rgba(pub [f32; 4])`, sRGB with components 0–1, serialised as `[r,g,b,a]`.
  - `pub struct StyleTable`:
    - `from_json(&str) -> Result<StyleTable, TreeError>`
    - `resolve(&mut self, class_name: &str) -> Arc<ResolvedStyle>` (cached per whole string)
    - `pub fn take_unknown(&mut self) -> Vec<String>` (each unknown class is returned once)
    - `pub fn root(&self) -> &Decl` (the table's `root` decl, empty if absent)
  - Table JSON: `{"classes": {"<candidate>": {"variant": "<v>", "order": <u32>, "decl": Decl}}, "root": Decl}`. `root` holds the `body`/`#root` base rules of the app's CSS (Task 6), applied to containers 0 and 1 and inherited as the text style.
    - `variant` is one of `base, hover, group-hover, focus, focus-visible, active, disabled, disabled-hover, placeholder`.
    - The class `group` is a base entry with an empty decl plus `"group": true`.
  - `pub struct ResolvedStyle { pub base: Decl, pub hover: Option<Decl>, pub group_hover: Option<Decl>, pub focus: Option<Decl>, pub focus_visible: Option<Decl>, pub active: Option<Decl>, pub disabled: Option<Decl>, pub disabled_hover: Option<Decl>, pub placeholder: Option<Decl>, pub is_group: bool }`
  - Within each variant, decls merge field by field in ascending `order` (Tailwind's CSS order), not in className order.

- [ ] **Step 1: Write the failing tests.**
  - `tree.rs`:
    - `applies_create_append` (feed the exact batch from Task 4's `first_render_is_one_batch`, then assert root → div 4 → span 3 → text 2 "hi")
    - `remove_frees_subtree` (`node(2)` and `node(3)` are `None` after `["r",0,4]`)
    - `insert_before_orders_children`
    - `set_props_merges_and_unsets`
    - `focus_pseudo_prop_is_reported_not_stored`
    - `count_reachable_ignores_detached`
    - `unknown_tag_parses_as_unknown` (`Tag::parse("marquee") == Tag::Unknown("marquee")`; the rendering half is Task 11's `unknown_tag_renders_as_div`)
    - `bad_parent_is_error_not_panic` (a batch that creates a node and then appends to id 999 returns `Err`, and the tree is unchanged: the created node doesn't exist)
  - `table.rs`:
    - `order_beats_class_order`: classes `px-3` (order 10, padding left/right 12) and `pl-0` (order 20, padding left 0), given as `"pl-0 px-3"`, resolve to padding left 0 and right 12.
    - `variants_split`: `"bg-raised hover:bg-line"` gives `base.background` raised and `hover.background` line.
    - `group_flag`: `"group flex"` gives `is_group`.
    - `unknown_class_is_ignored_once`: `"flex nope"` resolves `display=Flex`; `take_unknown()` returns `["nope"]` once and empty on the next call.
    - `resolve_is_cached` (`Arc::ptr_eq` across two calls).
- [ ] **Step 2: Run them and see them fail.** Run: `timeout 1800 nice -n 19 taskset -c 0-3 cargo test -j 4 -p karui-tree`. Expected: compile errors.
- [ ] **Step 3: Implement** `ops.rs`, `tree.rs`, `props.rs`, `decl.rs` and `table.rs` to the interfaces above.
- [ ] **Step 4: Run the tests and see them pass.** Same command as Step 2. Expected: 13 passed.
- [ ] **Step 5: Commit.** Add the CI step `cargo test --release -p karui-tree`. Message: `feat(tree): op decoding, node tree, props and style table`.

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

### Task 7: Vite plugin and staging HML's two builds

**Files:**
- Create: `packages/vite-plugin/src/index.ts`, `apps/hml/package.json` (deps `@karui/vite-plugin`, `@karui/react-dom`, `vite@8.3.4`, `@vitejs/plugin-react@6.1.2`), `apps/hml/vite.config.ts`, `scripts/stage-hml.mjs`
- Test: `packages/vite-plugin/test/plugin.test.ts`

**Interfaces:**
- Consumes: `compileClasses` (Task 6); `@karui/react-dom` (Task 4)
- Produces:
  - `export default function karui(opts: { cssEntry: string }): Plugin[]`. It:
    1. aliases `react-dom` and `react-dom/client` to `@karui/react-dom` and `@karui/react-dom/client`
    2. sets `resolve.dedupe: ['react', 'scheduler', 'zustand']`, so the reconciler and the app share HML's single React copy
    3. answers every `.css` import with an empty JS module and records its text
    4. scans candidates with `new Scanner({ sources: [{ base: <renderer root>, pattern: '**/*.{ts,tsx}', negated: false }] }).scan()`
    5. emits `karui-styles.json` and `karui-styles.report.txt` (the `dropped` list, one `candidate\tdeclaration` per line) in `generateBundle`
    6. sets `build.rolldownOptions.output.format = 'iife'`, `build.modulePreload = false`, `build.cssCodeSplit = false` and `define['process.env.NODE_ENV'] = '"production"'`
  - `apps/hml/vite.config.ts` reads `HML_DIR` (default `../../../hml`) and sets `root: $HML_DIR/src/renderer`, `resolve.alias['@renderer']`, `plugins: [react(), ...karui({ cssEntry: 'src/assets/main.css' })]` and `build.outDir` from `KARUI_OUT`.
  - `node scripts/stage-hml.mjs --hml <dir>` produces:
    - `target/stage/electron/`: HML's `package.json`, `out/` from `electron-vite build` in HML (run in the HML checkout; `out/` is already gitignored there, so this writes only build output), and a `node_modules` link to `<hml>/node_modules` (a junction on Windows)
    - `target/stage/karui/`: the same, but `out/renderer/` is the KarUI build
    - Each stage gets `stage.json` with `{ hmlCommit, builtAt }`.

- [ ] **Step 1: Write the failing test.** `plugin.test.ts::builds_hml_renderer`, skipped without `HML_DIR` (printing `SKIPPED: HML_DIR not set`; failing under `KARUI_REQUIRE_HML=1`), runs Vite's `build()` with `apps/hml/vite.config.ts` into a temp dir. It asserts:
  - `index.html` references one script
  - the bundle doesn't contain the string `react-dom.production`
  - the bundle contains `__karui`
  - `karui-styles.json` exists, has an entry for every class in `hmlGridClasses.ts`, and has a non-empty `root`
  - the bundle has no top-level `import` or `export` (it's an iife)
- [ ] **Step 2: Run it and see it fail.** Run: `HML_DIR=~/Documents/GitHub/hml timeout 900 nice -n 19 taskset -c 0-3 npx vitest run --maxWorkers=2 packages/vite-plugin/test/plugin.test.ts`. Expected: FAIL.
- [ ] **Step 3: Implement** the plugin, the app config and `stage-hml.mjs`.
- [ ] **Step 4: Run the test and see it pass.** Same command as Step 2. Expected: PASS. Then run `timeout 1800 nice -n 19 taskset -c 0-3 node scripts/stage-hml.mjs --hml ~/Documents/GitHub/hml`. Expected: both stage dirs exist, and `git -C ~/Documents/GitHub/hml status --porcelain` is empty.
- [ ] **Step 5: Commit.** Message: `feat(vite-plugin): KarUI renderer build of HML and two-way staging`.

### Task 8: `karui-renderer`: the renderer runtime thread and DOM shims

**Files:**
- Create: `crates/karui-renderer/Cargo.toml` (deps `karui-js`, `karui-electron`, `tokio` (sync), `serde_json`, `anyhow`; `build.rs` embedding `js/`, the same pattern as karui-electron's), `src/lib.rs`, `js/renderer_setup.js`, `js/dom.js`
- Test: `crates/karui-renderer/tests/runtime.rs`

**Interfaces:**
- Consumes: `karui_electron::{renderer_user_script, RendererConfig, transport_text, UiEvent}`, `karui_js::*`
- Produces:
  - `pub struct RendererBoot { pub web_contents_id: u32, pub nonce: String, pub user_script: String, pub page_scripts: Vec<String>, pub title: Option<String>, pub viewport: (f32, f32), pub platform: &'static str }`
  - `pub enum RendererInput { Ipc(String), Protocol { local_id: u32, status: u16, headers: Vec<(String, String)>, body: Vec<u8> }, Event(String) }`
  - `pub enum RendererOutput { Batch(String), Console { level: String, message: String }, Loaded, Title(String), ProtocolRequest { local_id: u32, url: String, method: String }, Error(String) }`
    - `local_id` is the page's own counter. The renderer never sends `UiEvent::ProtocolRequest` itself and never picks a `request_id`: HostCore owns the only request-id counter (Task 10). Drop the fake's static `NEXT_REQUEST`/`PENDING`.
  - `pub struct RendererHandle { pub inputs: tokio::sync::mpsc::UnboundedSender<RendererInput>, pub thread: std::thread::JoinHandle<()> }`
  - `pub fn spawn(boot: RendererBoot, main_events: tokio::sync::mpsc::UnboundedSender<UiEvent>, sink: Box<dyn Fn(RendererOutput) + Send>) -> RendererHandle`
  - `pub fn page_scripts_from_html(html: &str, base_dir: &Path) -> anyhow::Result<(Vec<String>, Option<String>)>`: script **sources** in document order (a `src` script is read from `base_dir`; an inline script's body is taken as is), plus `<title>`. `RendererBoot.page_scripts` holds sources, as the fake's `Boot` does (`renderer_setup.js` runs each with `compileFunction`). `bench/ipc/index.html` (Task 14) is a single inline script.
- Behaviour:
  - Start from a copy of `rustron-electron/src/fake/renderer.rs` and `js/fake/renderer_setup.js`.
  - Console lines that `transport_text` recognises become `UiEvent::Ipc` straight to `main_events`, as in the fake renderer. Other lines go to `sink(Console)`. An `error`-level line, or an uncaught exception, also sends `sink(Error(text))`.
  - New ops: `karuiCommit(text)` → `sink(Batch(text))`. The `rendererNext` loop gives `Event(json)` to `globalThis.__karuiDispatch(json)`, the single entry point for host events.
  - The renderer starts as a copy of the fake; both stay in the tree for the spike (the merge is listed in `docs/notes/rename-later.md`).
  - `js/dom.js` (runs before the user script) defines:
    - `window`: `addEventListener`, `removeEventListener`, `dispatchEvent`, `innerWidth`, `innerHeight`
    - `document`:
      - `body` → `{ __karuiContainer: 1 }`, `getElementById('root')` → `{ __karuiContainer: 0 }` (Task 4's container shape), `null` for any other id
      - `documentElement.style.setProperty` / `removeProperty` / `getPropertyValue` (a Map; live theme tokens are M2), `documentElement.dataset`
      - `activeElement`, `visibilityState: 'visible'`, `addEventListener`, `removeEventListener`, `dispatchEvent`
    - `localStorage` (an in-memory Map in the spike; a file store is M2), `navigator.platform`, `requestAnimationFrame` (`setTimeout` 16 ms), `cancelAnimationFrame`, `getSelection()` → `null` (HML's `ContextMenu.tsx` calls it; spec §5.6 lists it as not provided, so this is a spike stub)
    - `__karui = { commit, setDispatcher }`, and `__karuiDispatch(json)`
  - `querySelector`, `querySelectorAll` and `MutationObserver` are deliberately absent (spec §5.6).
  - `__karuiDispatch` handles `resize` itself: it updates `innerWidth`/`innerHeight` and dispatches to window listeners. Every other event goes to the dispatcher react-dom registered with `setDispatcher` (Task 12 bubbles it to `document`, then `window`). With no dispatcher set, events with `target: null` go to `document`, then `window` listeners.

- [ ] **Step 1: Write the failing tests** (`runtime.rs`, each with a 10 s timeout):
  - `page_commit_reaches_sink`: the page script `__karui.commit('[["c",2,"div",{}]]')` makes the sink receive `Batch` with that text.
  - `event_reaches_dispatcher`: the page sets a dispatcher that commits back what it got; sending `Event("{\"type\":\"click\",\"target\":2}")` produces a `Batch` echoing it.
  - `invoke_goes_to_main_as_ipc`: with a preload that exposes `ipcRenderer.invoke`, the page's invoke puts a `UiEvent::Ipc` on `main_events`.
  - `no_node_globals`: `typeof process`, `typeof require` and `typeof Buffer` are all `"undefined"` in the page.
  - `throwing_handler_keeps_runtime_alive`: a dispatcher that throws on the first event and commits on the second gives `Error(..)`, then `Batch`.
  - `scripts_from_hml_index`: `page_scripts_from_html` on `target/stage/karui/out/renderer/index.html` returns 1 script whose text is the bundle's contents (not its path), and title `HML` (if the stage is missing: `SKIPPED: no stage`, failing under `KARUI_REQUIRE_STAGE=1`).
  - `inline_script_is_kept`: `<script>a()</script><script src="b.js"></script>` with `b.js` holding `b()` returns `["a()", "b()"]`.
  - `resize_updates_window_size`: `Event("{\"type\":\"resize\",\"width\":800,\"height\":600}")` sets `innerWidth` 800 and runs a window `resize` listener once.
- [ ] **Step 2: Run them and see them fail.** Run: `source ~/.cache/rustron-libs/env.sh && timeout 1800 nice -n 19 taskset -c 0-3 cargo test -j 4 --release -p karui-renderer`. Expected: compile errors.
- [ ] **Step 3: Implement** `lib.rs`, `renderer_setup.js` and `dom.js`.
- [ ] **Step 4: Run the tests and see them pass.** Same command as Step 2. Expected: 8 passed (and no `SKIPPED` line once Task 7 has staged HML).
- [ ] **Step 5: Commit.** Add the CI step `cargo test --release -p karui-renderer`. Message: `feat(renderer): renderer runtime thread with DOM shims and the op bridge`.

### Task 9: Recorded HML profile fixture

**Files:**
- Create: `bench/record/record-profile.mjs`, `bench/fixtures/hml-profile/settings.json`, `bench/fixtures/hml-profile/cache/ecosystem.json`, `bench/fixtures/hml-profile/README.md`, `bench/prepare-profile.mjs`
- Test: `bench/test/prepare-profile.test.mjs`

**Interfaces:**
- Consumes: `target/stage/electron` (Task 7)
- Produces: `prepareProfile(fixtureDir: string, appDataDir: string, now: Date): Promise<void>`, exported from `bench/prepare-profile.mjs`. It:
  - copies `hml-profile/` to `<appDataDir>/hml/`
  - creates an empty `<appDataDir>/steam-empty/`
  - sets `settings.steamRootOverride` to that absolute path
  - rewrites `cache/ecosystem.json` `fetchedAt` to `now.toISOString()`
- CLI, used by Tasks 10 and 14: `node bench/prepare-profile.mjs <fixtureDir> <appDataDir> [--now <iso>]` (a main guard in the same file; `--now` defaults to the current time).
- Both engines get `XDG_CONFIG_HOME=<appDataDir>` (Linux) or `APPDATA=<appDataDir>` (Windows), and so read `userData = <appDataDir>/hml` (Electron's rule, matched by `karui-electron`'s `ops/app.rs`). Electron on Windows probably ignores `%APPDATA%` (Chromium asks the shell for the roaming folder), so on Windows Electron also gets `--user-data-dir=<appDataDir>\hml` (Tasks 14/15).

- [ ] **Step 1: Write the failing test.** `prepare-profile.test.mjs::refreshes_and_points_steam_inside` asserts:
  - after `prepareProfile`, `fetchedAt` equals `now`
  - `steamRootOverride` starts with `appDataDir`
  - `settings.favoriteGames` equals `["lethal-company","repo","valheim"]`

  `prepare-profile.test.mjs::cli_prepares_profile` runs the CLI as a subprocess with `--now` and checks the same `fetchedAt` and `steamRootOverride`.
- [ ] **Step 2: Run it and see it fail.** Run: `timeout 300 node --test bench/test/prepare-profile.test.mjs`. Expected: FAIL.
- [ ] **Step 3: Implement `record-profile.mjs` and `prepare-profile.mjs`.**
  - The recorder writes a synthetic `settings.json`: HML's defaults (`shared/types.ts:102-121`) with `favoriteGames: ["lethal-company","repo","valheim"]`, `lastGame: "repo"`, `gameColors: true`, `updateNotifications: false`, everything else empty.
  - It runs `<hml>/node_modules/electron/dist/electron target/stage/electron` with `XDG_CONFIG_HOME=<tmp>`, waits until `<tmp>/hml/cache/ecosystem.json` exists (at most 60 s), kills the process group, and copies `settings.json` and `cache/ecosystem.json` into the fixture.
  - `README.md` says what was recorded, when, from which HML commit, and how to re-record.
- [ ] **Step 4: Record, check, and run the test.** Run the recorder once by hand: `timeout 300 node bench/record/record-profile.mjs --hml ~/Documents/GitHub/hml`. Then run `grep -rnE "/home/|/Users/|C:\\\\Users" bench/fixtures/` (expected: no output). Then run the Step 2 command. Expected: PASS.
- [ ] **Step 5: Commit.** Message: `bench: recorded HML profile (catalog from Thunderstore, synthetic settings)`.

### Task 10: Headless host: HML's real main and renderer, end to end

**Files:**
- Create: `crates/karui-host/src/commands.rs`, `src/headless.rs`
- Modify: `crates/karui-host/src/lib.rs` (add the modules), `crates/karui-host/src/main.rs` (add `--app-dir <dir>`, `--headless`, `--exit-after-first-screen`, `--close-after-first-screen`), `crates/karui-electron/js/electron/*.js` (only gaps found here)
- Test: `crates/karui-host/tests/headless_hml.rs`, plus `tests/electron/<area>/<case>.js` for each API gap fixed

**Interfaces:**
- Consumes: `karui_electron::{run_main_process, channel, AppSpec, UiCommand, UiEvent}`, `karui_renderer::{spawn, RendererBoot, RendererInput, RendererOutput, page_scripts_from_html}`, `karui_tree::{Tree, decode_batch, Tag}`, `prepareProfile` (Task 9, run by the test through `node`)
- Produces:
  - `pub struct HostCore` (in `commands.rs`, shared by headless and GPUI modes), with:
    - `pub fn handle(&mut self, cmd: UiCommand, ui: &mut dyn WindowBackend) -> Vec<UiEvent>`
    - `pub fn on_renderer_output(&mut self, wc: u32, out: RendererOutput, ui: &mut dyn WindowBackend)`
    - `pub fn tree(&self, wc: u32) -> Option<&Tree>`
    - `pub fn send_event(&self, wc: u32, json: String)`
  - `pub trait WindowBackend { fn create(&mut self, id: u32, wc: u32, options: &serde_json::Value); fn op(&mut self, id: u32, op: WindowOp); fn batch_applied(&mut self, wc: u32); fn quit(&mut self, code: i32); }`
  - `LoadUrl` with a `file://` URL reads the HTML, calls `page_scripts_from_html`, builds the user script with `renderer_user_script(RendererConfig { frameless: true, .. })`, and spawns the renderer. IPC queued before the renderer exists is delivered first, as in FakeUi. `IpcSend` → `RendererInput::Ipc`. `Quit` → `ui.quit`.
  - Protocol requests: HostCore owns the only request-id counter and a map `request_id → Renderer { wc, local_id } | Image`. `RendererOutput::ProtocolRequest { local_id, .. }` gets a fresh `request_id` and goes to main as `UiEvent::ProtocolRequest`. `pub fn next_protocol_request(&mut self, url: String) -> u32` does the same for images (Task 13). `ProtocolResponse` is routed through the map: to `RendererInput::Protocol { local_id, .. }`, or to the image loader. (`UiEvent::ProtocolRequest` carries no `web_contents_id`, so the id is the only route back.)
  - Headless prints, on first screen: `first-screen imgs=<n> errors=<n> channels=<comma list of ipc channels seen>`.

- [ ] **Step 1: Write the failing tests.** `headless_hml.rs`, 120 s timeout. If `target/stage/karui` is missing they print `SKIPPED: no stage`, and fail under `KARUI_REQUIRE_STAGE=1`:
  - `hml_grid_renders_headless`:
    - prepare the profile into a temp appData with `node bench/prepare-profile.mjs bench/fixtures/hml-profile <tmp>`
    - run `karui --headless --exit-after-first-screen --app-dir target/stage/karui` with `XDG_CONFIG_HOME` set
    - assert exit 0, `imgs>=10`, `errors=0`, and channels containing `hml:getSettings`, `hml:getUpdateSummary`, `hml:searchGames`, `hml:window:isMaximized`, `hml:update:getState`
  - `window_close_quits_app`: in headless mode, `--close-after-first-screen` sends `CloseRequested`/`Closed` for the window. HML's `window-all-closed` → `app.quit()` → `Quit`, and the process exits 0 within 5 s.
  - `protocol_answer_reaches_asking_renderer` (unit test of `HostCore` with a fake backend): two outstanding requests, one from a renderer and one from `next_protocol_request`, get distinct ids, and each `ProtocolResponse` reaches only its own requester.
- [ ] **Step 2: Run them and see them fail.** Run: `source ~/.cache/rustron-libs/env.sh && timeout 3600 nice -n 19 taskset -c 0-3 cargo test -j 4 --release -p karui-host --test headless_hml`. Expected: FAIL.
- [ ] **Step 3: Implement `HostCore` and `headless.rs`**, then run HML's main until it boots. HML's main has never run on Rustron (M3 Task 15 wasn't done), so expect gaps in `karui-electron`. Likely candidates:
  - `app.on('browser-window-created')`
  - `@electron-toolkit/utils` `optimizer.watchWindowShortcuts` (needs `webContents.on('before-input-event')`)
  - `Notification`, `safeStorage` and `nativeImage` calls at startup
  - `app.setAppUserModelId`

  Fix each gap in `crates/karui-electron/js/electron/` with Electron 44.8.0's behaviour, plus one `tests/electron/<area>/<case>.js` and its `.out` (mark it `// rustron-only:` if you can't record it against real Electron here). **Timebox:** if gaps exceed 8 separate APIs, or any needs native work beyond a stub, stop and report the list.
- [ ] **Step 4: Run the tests and see them pass.** Same command as Step 2, plus `cargo test -j 4 --release -p karui-electron` (no regressions). Expected: PASS.
- [ ] **Step 5: Commit.** Add the CI step `cargo test --release -p karui-host --test headless_hml`. Message: `feat(host): headless host runs HML's main and renderer end to end`.

### Task 11: GPUI view: tree → elements, styles, overlays, auto-fill grid

**Files:**
- Create: `crates/karui-host/src/view.rs`, `src/style_map.rs`, `docs/results/img/` (the two screenshots)
- Modify: `crates/karui-host/src/lib.rs` (add the modules), `crates/karui-host/src/launch.rs` (GPUI mode uses `HostCore` with a GPUI `WindowBackend`), `Cargo.toml` (dev-dep `gpui` with feature `test-support`)
- Test: `crates/karui-host/tests/style_map.rs`, `crates/karui-host/tests/view.rs`

**Interfaces:**
- Consumes: `HostCore`, `WindowBackend` (Task 10); `Tree`, `StyleTable`, `ResolvedStyle`, `Decl` (Task 5); `karui-styles.json` read from the renderer dir next to `index.html`.
- Produces:
  - `pub fn base_refinement(decl: &Decl, ctx: &StyleCtx) -> gpui::StyleRefinement`
  - `pub struct StyleCtx { pub rem_px: f32, pub font_fallback: Vec<String>, pub autofill_cols: u16 }`
  - `pub fn autofill_columns(width_px: f32, min_px: f32, gap_px: f32) -> u16`, which computes `max(1, floor((width + gap) / (min + gap)))`
  - `pub struct WindowView { core: Rc<RefCell<HostCore>>, wc: u32, last_bounds: Rc<RefCell<HashMap<u64, Bounds<Pixels>>>> }`, `impl Render`, with `pub fn bounds_of(&self, id: u64) -> Option<Bounds<Pixels>>` (tests in Tasks 11–13 use it; they can't read the private field)
- Rules:
  - Every element gets `.id(ElementId::Integer(node_id))`, because GPUI needs ids for click, active and scroll.
  - Text nodes render as `SharedString` children, inheriting text style.
  - `StyleTable::root()` (HML's `body`/`#root` rules: background, text colour, font, 14px, full height) styles containers 0 and 1 and is the inherited base text style.
  - Unknown tags lay out as a block `div`, with one `karui: unknown tag <x>` warning per tag for the process.
  - Decl → GPUI mapping: `Style` fields via `Styled::style()`. Set overflow last, because `overflow_*_scroll` writes `base_style`. `Display::Grid` + `grid_cols` → `GridTemplate { repeat, min_size }`.
  - `AutoFill`: use the node's last-frame width from `last_bounds` (recorded with the parent's `on_children_prepainted`). On the first frame, use the viewport width minus the ancestors' horizontal padding. When the computed count changes, call `cx.notify()`.
  - `position: Fixed`: skip the node where it sits and render it in the body-layer overlay (an absolute `inset-0` div drawn after the root, then after container 1's children, sorted by `z_index`) with its insets measured against the window.
  - Ring → an extra `BoxShadow { spread: ring_width, blur: 0, offset: 0, color: ring_color }` appended to `shadow`.
  - `translate_y_pct` with a definite height `h` → `margin_top += h * pct / 100` (pct −50 moves up by half the height, as CSS `translateY(-50%)`).
  - `font_family`: the first family the text system has (`window.text_system().all_font_names()`, cached), else `.SystemUIFont`.
  - `leading` overrides `line_height`.
  - `grayscale > 0.5` → `Img::grayscale(true)`.
  - These are dropped with a spike note: `backdrop-blur`, `letter-spacing`, transitions and animations.
  - Window: from `CreateWindow` options: `width`, `height`, `minWidth`, `minHeight`, `backgroundColor`. `titleBarStyle: 'hidden'` or `frame: false` → `WindowDecorations::Client`, with `titlebar: appears_transparent`.

- [ ] **Step 1: Write the failing tests.**
  - `style_map.rs`:
    - `padding_and_flex` (a Decl with `display flex`, `paddingLeft px 24` → `StyleRefinement.display == Some(Display::Flex)` and `padding.left == Some(px(24.).into())`)
    - `ring_becomes_spread_shadow`
    - `translate_half_height` (`height px 16`, `translateYPct -50` → `margin.top` −8 px)
    - `autofill_columns_follow_width`: `autofill_columns(1152.0, 148.0, 16.0) == 7`, `autofill_columns(100.0, 148.0, 16.0) == 1`, `autofill_columns(812.0, 148.0, 16.0) == 5` (5×148 + 4×16 = 804 ≤ 812, as the browser's auto-fill)
  - `view.rs` (`gpui::TestAppContext`, no GPU):
    - `renders_tree_without_panic`: build a `WindowView` over a Tree from Task 4's first batch, with a style table from `crates/karui-tree/tests/fixtures/hml-grid.json`, then `cx.add_window_view` and `run_until_parked`. Assert `bounds_of(4)` is `Some` with non-zero width and height.
    - `fixed_node_renders_in_overlay`: a fixed node with `right-4 bottom-4` and a fixed size, inside a parent offset by non-zero padding, has `bounds_of` equal to window size − 16 px − its size on both axes (so it ignores the parent's offset).
    - `unknown_tag_renders_as_div`: a `marquee` node with a child lays out as a block (non-zero `bounds_of`), and the `unknown tag marquee` warning is logged exactly once across two renders.
- [ ] **Step 2: Run them and see them fail.** Run: `source ~/.cache/rustron-libs/env.sh && timeout 3600 nice -n 19 taskset -c 0-3 cargo test -j 4 --release -p karui-host --test style_map --test view`. Expected: FAIL.
- [ ] **Step 3: Implement** `style_map.rs`, `view.rs` and the GPUI `WindowBackend` in `launch.rs`.
  - The command pump: the `UiPort` waker sends `()` on an `async_channel`. A `cx.spawn` loop awaits it and drains `UiHandle.commands.try_recv()` inside one `cx.update`.
  - Renderer outputs reach GPUI the same way, through an `async_channel::Sender<(u32, RendererOutput)>` captured by the sink.
  - Apply all pending batches, then call `notify` once.
- [ ] **Step 4: Run the tests and see them pass.** Same command as Step 2. Then build (`source ~/.cache/rustron-libs/env.sh && timeout 3600 nice -n 19 taskset -c 0-3 cargo build -j 4 --release -p karui-host`) and run, by hand: `timeout 600 nice -n 19 taskset -c 0-3 target/release/karui --app-dir target/stage/karui` with a prepared profile in `XDG_CONFIG_HOME`. Expected: the grid draws. Take a screenshot of it and of the Electron stage (`electron target/stage/electron`, same profile) at 1200×780, and save both under `docs/results/img/` with no personal data visible.
- [ ] **Step 5: Commit.** Add the CI step `cargo test --release -p karui-host --test style_map --test view`. Message: `feat(host): GPUI view of the tree with styles, overlays and auto-fill grid`.

### Task 12: Interaction: states, events, window controls, text input

**Files:**
- Create: `crates/karui-host/src/events.rs`, `src/text_input.rs` (copied from `~/Documents/GitHub/sai-rs/crates/ui/src/text_input.rs`, trimmed to single-line, with sai-rs theme dependencies replaced by style-table colours)
- Modify: `crates/karui-host/src/lib.rs` (add the modules), `crates/karui-host/src/view.rs`, `crates/karui-host/src/style_map.rs`, `packages/react-dom/src/events.ts` (new), `packages/react-dom/src/hostConfig.ts` (id → instance map; `createRoot` calls `__karui.setDispatcher(dispatchHostEvent)`)
- Test: `packages/react-dom/test/events.test.tsx`, `crates/karui-host/tests/events.rs`

**Interfaces:**
- Consumes: the `__karui.setDispatcher` bridge (Task 4/8); `HostCore::send_event` (Task 10)
- Produces:
  - Event JSON (host → renderer), with `target` set to the node id, or `null` for window-level events:
    - `{"type":"click"|"contextmenu"|"mousedown"|"mouseup","target":id,"clientX":f,"clientY":f,"button":0|1|2,"ctrlKey":b,"shiftKey":b,"altKey":b,"metaKey":b}`
    - `{"type":"input","target":id,"value":s}`
    - `{"type":"keydown","target":id|null,"key":s,"code":s,…mods}`
    - `{"type":"focus"|"blur"|"error"|"load","target":id}`
    - `{"type":"resize","width":f,"height":f}` (handled by `dom.js` itself, Task 8; it never reaches `dispatchHostEvent`)
  - `export function dispatchHostEvent(json: string): void` (in `events.ts`). It:
    - builds a synthetic event (`type`, `target`, `currentTarget`, `nativeEvent`, `stopPropagation()`, `preventDefault()`, `defaultPrevented`, `isPropagationStopped()`, the coordinates, `key`/`code`, the modifiers)
    - bubbles from the target through `parent` links, calling `onXxx` props (`click→onClick`, `contextmenu→onContextMenu`, `input→onChange` and `onInput`, `keydown→onKeyDown`, `error→onError`, `load→onLoad`, `focus→onFocus`, `blur→onBlur`, `mousedown→onMouseDown`, `mouseup→onMouseUp`). `error` and `load` fire on the target only (React doesn't bubble them); `focus`/`blur` bubble as React's `onFocus`/`onBlur` do.
    - then, unless propagation was stopped, calls `document` listeners and then `window` listeners (spec §5.6; HML's ContextMenu listens on `document` for `contextmenu`, `mousedown` and `keydown`)
    - updates `document.activeElement` on `focus`/`blur`
    - runs under `DiscreteEventPriority` (2) for click/key/input/focus/blur/mousedown/mouseup, via `setCurrentUpdatePriority` plus the reconciler's `discreteUpdates`
    - for `input`, sets `target.value = value` before dispatch, so a controlled input re-renders with the same value
  - Host behaviour:
    - `hover`, `group` / `group_hover`, `active`, `disabled` (when `props.disabled`), `focus` and `focus_visible` apply the ResolvedStyle variant decls through GPUI's state APIs (`hover`, `group`, `group_hover`, `active`, `focus` with `track_focus`, `focus_visible`). HML's search box uses `focus:border-ember/70`.
    - `disabled_hover` replaces `hover` when the node is disabled.
    - `on_click` is attached only if `EventMask::CLICK` is set. `contextmenu` (right mouse down) and `mousedown`/`mouseup` are sent for every node, because `document` listeners may want them. Every keydown goes to the focused node, or to `null`.
    - `appRegion: Drag` → `window_control_area(WindowControlArea::Drag)`, plus `on_mouse_down(Left)` → `window.start_window_move()` on Linux. `NoDrag` children opt out.
    - Window ops from `UiCommand::WindowOp` (`Minimize`, `Maximize`, `Unmaximize`, `Close`) go to GPUI's `Window` APIs. Every change sends `UiEvent::WindowState`, so `hmlWindow.isMaximized` and the `hml:window-maximized` push work.
    - `input` (types `text` and `search`): one `TextInput` entity per node id, kept in sync with the `value` prop (an update is applied only when it differs from the entity's text). It shows `placeholder` with the `placeholder:` variant colour, sends `input` on every edit, and focuses on mount when `auto_focus` is set.

- [ ] **Step 1: Write the failing tests.**
  - `events.test.tsx`:
    - `click_bubbles_with_currentTarget` (the parent and child `onClick` both fire, and `currentTarget` differs)
    - `stopPropagation_stops_parent`
    - `preventDefault_sets_defaultPrevented`
    - `window_listener_runs_after_react`
    - `document_listener_runs_before_window` (a `contextmenu` on a node reaches the `document` listener, then the `window` one; `stopPropagation` in `onContextMenu` stops both)
    - `error_does_not_bubble` (a parent's `onError` doesn't run for a child img's `error`)
    - `controlled_input_sends_new_value` (`input` with value `"le"` on an input whose value was `""` → `onChange` sees `e.target.value === "le"`, and the next commit carries `["p",id,{"value":"le"},[]]`)
    - `controlled_input_same_value_sends_nothing` (an `input` event whose value equals the current prop commits no `"p"` op for that id)
    - `unknown_target_is_ignored` (an event for a freed id doesn't throw)
  - `events.rs` (`TestAppContext`):
    - `click_on_node_sends_click_json` (`simulate_click` at the centre of `bounds_of(id)` produces a `{"type":"click","target":<id>…}` event)
    - `hover_style_applies` (after `simulate_mouse_move` over a node with `hover:bg-raised`, the view built the hover refinement with background raised for that node)
- [ ] **Step 2: Run them and see them fail.** Run: `timeout 600 nice -n 19 taskset -c 0-3 npx vitest run --maxWorkers=2 packages/react-dom` and `source ~/.cache/rustron-libs/env.sh && timeout 3600 nice -n 19 taskset -c 0-3 cargo test -j 4 --release -p karui-host --test events`. Expected: FAIL.
- [ ] **Step 3: Implement** `events.ts`, `events.rs`, `text_input.rs` and the view changes.
- [ ] **Step 4: Run the tests and see them pass.** Same commands as Step 2. Then rebuild `target/release/karui` (Global Constraints) and check by hand on the real HML grid:
  - card hover rings
  - right-click opens HML's context menu
  - "Set folder…" appears on hover
  - typing `lethal` filters the grid after the 150 ms debounce
  - minimize, maximize and close work
  - dragging the title bar moves the window
  - the × button quits the process, and `pgrep karui` is empty afterwards
- [ ] **Step 5: Commit.** Add the CI step `cargo test --release -p karui-host --test events` (the vitest step from Task 4 covers `events.test.tsx`). Message: `feat: events, interaction states, window controls and text input`.

### Task 13: Images and inline SVG

**Files:**
- Create: `crates/karui-host/src/images.rs`, `src/svg.rs`
- Modify: `crates/karui-host/src/lib.rs` (add the modules), `crates/karui-host/src/view.rs`, `src/commands.rs` (hand `Image` protocol answers from Task 10's request map to the loader)
- Test: `crates/karui-host/tests/images.rs`, `crates/karui-host/tests/svg.rs`

**Interfaces:**
- Consumes: `HostCore::next_protocol_request` and the request map (Task 10), which send `UiEvent::ProtocolRequest` and route `UiCommand::ProtocolResponse` (served by HML's `protocol.handle('hml-art', …)`); `WindowView::bounds_of` (Task 11)
- Produces:
  - `pub struct ImageLoader`:
    - `new(schemes: Vec<String>, done: async_channel::Sender<ImageDone>) -> Self`, with 2 worker threads
    - `request(&self, key: ImageKey, protocol_id: Option<u32>)`: for a registered scheme the caller first gets `protocol_id` from `HostCore::next_protocol_request(url)`. The loader never sends `UiEvent::ProtocolRequest` or picks an id itself.
    - `answer_protocol(&self, request_id: u32, status: u16, body: Vec<u8>)` (HostCore calls it for ids mapped to `Image`)
  - `pub struct ImageKey { pub url: String, pub width_px: u32, pub height_px: u32 }`: the target size is the laid-out size × scale factor, rounded up to a multiple of 32 to limit re-decodes.
  - `pub enum ImageDone { Ready(ImageKey, Arc<gpui::RenderImage>), Failed(ImageKey, String) }`
  - `pub fn decode_to_render_image(bytes: &[u8], target: (u32, u32), cover: bool) -> anyhow::Result<gpui::RenderImage>`: decodes PNG/JPEG/WebP/GIF (first frame), resizes with `image::imageops::FilterType::Triangle`, converts RGBA→BGRA, and returns `RenderImage::new(vec![image::Frame::new(buf)])` (`SmallVec` converts from a `Vec`). `cover: true` scales to fill and centre-crops to exactly the target (`DynamicImage::resize_to_fill`); `cover: false` scales to fit within it.
  - `pub fn svg_markup(tree: &Tree, svg_id: u64) -> (String, bool)`: rebuilds the markup from the `svg`/`path`/`rect`/`circle` props. The bool is `monochrome`: true when every `fill`/`stroke` is `currentColor` or `none`.
- Rules:
  - https is fetched with `ureq` on a worker (a 25 MB cap, as in sai-rs `crates/app/src/http.rs`). A registered scheme (`hml-art`, from `UiCommand::RegisterSchemes`) is fetched through `HostCore::next_protocol_request`, which sends `UiEvent::ProtocolRequest { request_id, url, method: "GET", headers: [] }` to main; the answer comes back through `answer_protocol`. `data:` URLs are decoded inline.
  - Cache: `HashMap<ImageKey, Arc<RenderImage>>` per window. When a node is removed, or its key changes, `window.drop_image(arc)` runs for entries no longer used by any node.
  - `lazy` images are requested only when their last-frame bounds intersect the viewport, extended by 300 px. Until then a placeholder `div` with the same style is drawn.
  - Failure sends `error` once per (node id, src). Success sends `load` once.
  - SVG: when `monochrome`, use `svg().data(markup.as_bytes())` with `text_color` from the resolved `color`. Otherwise use `img(ImageSource::Image(Arc::new(Image::from_bytes(ImageFormat::Svg, bytes))))`. Cache the markup per node, and rebuild it only on prop changes in the svg subtree.

- [ ] **Step 1: Write the failing tests.**
  - `images.rs`:
    - `downscales_to_target` (a 600×900 JPEG fixture made with the `image` crate in the test, target 160×214 cover → exactly a 160×214 frame; contain → height 214 and width ≤ 160)
    - `bgra_order` (a red 1×1 PNG → the frame's first pixel bytes are `[0,0,255,255]`)
    - `unreachable_src_emits_one_error` (`https://127.0.0.1:9/x.png` → exactly one `Failed`, and a `TestAppContext` `WindowView` sends exactly one `error` event for that node over 3 frames)
    - `protocol_scheme_goes_to_main` (a `HostCore` request for `hml-art://steam/1` puts a `ProtocolRequest` on `main_events`; answering it with a `ProtocolResponse` carrying PNG bytes produces `Ready`)
    - `lazy_image_loads_when_visible` (an off-screen lazy node isn't requested; after its `bounds_of` moves into the viewport it is)
  - `svg.rs`:
    - `rebuilds_icon_markup` (a tree for `<svg viewBox="0 0 16 16" fill="none"><path d="M1 1L15 15" stroke="currentColor"/></svg>` → markup containing `viewBox="0 0 16 16"` and `d="M1 1L15 15"`, with monochrome true)
    - `logo_is_not_monochrome` (a fill of `#ff9a3c` → false)
- [ ] **Step 2: Run them and see them fail.** Run: `source ~/.cache/rustron-libs/env.sh && timeout 3600 nice -n 19 taskset -c 0-3 cargo test -j 4 --release -p karui-host --test images --test svg`. Expected: FAIL.
- [ ] **Step 3: Implement** `images.rs`, `svg.rs` and the view wiring.
- [ ] **Step 4: Run the tests and see them pass.** Same command as Step 2. Then rebuild `target/release/karui` and check by hand:
  - the HML grid shows covers
  - a cover with a broken first URL falls back to its next URL or to initials
  - the icons in the title bar and the search box draw
  - RSS after scrolling the whole grid top to bottom and back stays within 20% of RSS at first screen (`grep VmRSS /proc/$(pgrep -n karui)/status` before and after)
- [ ] **Step 5: Commit.** Add the CI step `cargo test --release -p karui-host --test images --test svg`. Message: `feat(host): host-side image pipeline with downscaling and lazy loading; inline SVG`.

### Task 14: Bench: whole app against Electron, spike gate

**Files:**
- Modify: `crates/karui-bench/src/main.rs`, `src/lib.rs`, `src/prepare.rs`, `src/gate.rs`, `bench/probe.js`; `crates/karui-host/src/bench.rs` (new), `crates/karui-host/src/main.rs`
- Test: `crates/karui-bench/tests/gate.rs`, `crates/karui-bench/tests/prepare.rs`

**Interfaces:**
- Consumes: `prepareProfile` (Task 9, called with `node bench/prepare-profile.mjs <fixture> <appData>`), the stage dirs (Task 7), `proc_tree.rs` (copied; Linux PSS and Windows private bytes over the process tree / job)
- Produces:
  - CLI: `karui-bench --karui <bin> --karui-app <dir> --electron <bin> --electron-app <dir> --profile <dir> [--runs 6] [--tolerance 0.05] [--gate spike] [--out <dir>]`
  - CLI: `karui-bench --measure-only -- <cmd> [args…]` launches the command, waits 3 s, prints `memory_mb=<n>` (PSS or private bytes, through `proc_tree`) and kills the process tree.
  - `karui --bench-report <url> --bench-t0 <unix ms>`. `bench.rs` waits for the first applied batch after which `tree.count_reachable(Tag::Img) >= 10`, then for `window.on_next_frame`, and POSTs `{"engine":"karui","gridSinceLaunch":<ms since t0>,"errors":<renderer Error count>}` to the report URL.
  - The Electron probe (`bench/probe.js`) gets `firstScreenOnly`: it posts `{engine:"electron", gridSinceLaunch, errors}` at the first rAF with ≥ 10 `img` elements, and does no scroll, typing or JS-speed runs. Its config (`t0`, `report`) is written into the probe file by `prepare.rs`, because HML's main uses `loadFile`, so there is no query string. `prepare.rs` injects it into `<run>/out/renderer/index.html` and relaxes the CSP (the existing `relax_csp`, adding `http://127.0.0.1:*` to `connect-src`).
  - Each run gets a fresh copy of the stage dir and a fresh appData from `prepareProfile`. Electron gets `--ozone-platform=x11` on Linux, as in M1, and `--user-data-dir=<appData>\hml` on Windows (Electron probably ignores `%APPDATA%` there). After each run the bench checks that `cache/ecosystem.json`'s `fetchedAt` still equals the value `prepareProfile` wrote; otherwise the run counts as not completed (the engine didn't use the fixture).
  - `karui --no-renderer --app-dir <dir>` runs the main process and opens the window but never spawns a renderer runtime (for the renderer-cost measurement).
  - Memory is read 3 s after the report.
  - `ProbeReport`'s scroll, typing and JS-speed fields become `Option`. In `--gate spike` they are shown as `n/a`.
  - `pub enum GateKind { Parity, Spike }`
  - `pub fn evaluate(kind: GateKind, karui: &Summary, electron: &Summary, tol: f64) -> Vec<Row>`. Spike rows:
    - completed runs, both 6: a validity precondition, not a gate row. If it fails, the verdict is `INCOMPLETE (rerun)`.
    - launch (gates): `karui_median <= electron_median * (1 + tol)`; the row also prints the raw ratio `karui/electron`
    - memory (gates): `karui_median <= 0.5 * electron_median`
    - JS errors: reported, result `—` (doesn't gate)
    - Verdict (spec §6): `GO` only if runs are complete and both launch and memory pass; otherwise `NO-GO`.

- [ ] **Step 1: Write the failing tests.**
  - `gate.rs`:
    - `spike_memory_needs_half`: karui 180, electron 350 → memory FAIL; 170 vs 350 → PASS.
    - `spike_launch_tolerance`: 520 vs 500 at a tolerance of 0.05 → PASS; 530 vs 500 → FAIL.
    - `spike_verdict_go_only_if_all_pass`: launch and memory passing with 3 vs 0 JS errors → `GO`; memory failing → `NO-GO`; 5 completed runs → `INCOMPLETE (rerun)`
    - `spike_shows_na_for_scroll` (the markdown has `| scroll frame median (ms) | n/a | n/a | — |`)
  - `prepare.rs`:
    - `probe_config_injected` (the copied `index.html` references `__karui_probe.js`, which contains the `t0` and report URL given)
    - `csp_relaxed` (the CSP contains `http://127.0.0.1:*`)
- [ ] **Step 2: Run them and see them fail.** Run: `timeout 1800 nice -n 19 taskset -c 0-3 cargo test -j 4 -p karui-bench`. Expected: FAIL.
- [ ] **Step 3: Implement.** Also add the IPC row tool: `bench/ipc/` (copied in Task 1) runs on KarUI as a plain page script (its inline `<script>`, kept by Task 8's `page_scripts_from_html`) with `karui --app-dir bench/ipc`, and on Electron as before. Both print median and p95 for 1000 `invoke`s.
- [ ] **Step 4: Run the tests and see them pass.** Same command as Step 2. Expected: PASS.
- [ ] **Step 5: Run the Linux bench locally.**
  Run: `source ~/.cache/rustron-libs/env.sh && timeout 3600 nice -n 19 taskset -c 0-3 cargo build -j 4 --release -p karui-host -p karui-bench && timeout 2400 nice -n 19 taskset -c 0-3 target/release/karui-bench --karui target/release/karui --karui-app target/stage/karui --electron ~/Documents/GitHub/hml/node_modules/electron/dist/electron --electron-app target/stage/electron --profile bench/fixtures/hml-profile --runs 6 --gate spike --out results/2026-12-m1-linux`
  Expected: `results/2026-12-m1-linux/report.md` with 6 completed runs per engine. Also run the IPC tool on both engines, and record the "empty renderer" baseline with `karui-bench --measure-only -- target/release/karui --app-dir bench/ipc` and the no-renderer run with `karui-bench --measure-only -- target/release/karui --no-renderer --app-dir bench/ipc`. The renderer-runtime cost is the difference. Save all three into `results/2026-12-m1-linux/`.
- [ ] **Step 6: Commit** (code only; results are committed in Task 16). Message: `feat(bench): whole-app KarUI vs Electron bench with the spike gate`.

### Task 15: Windows bench in CI

**Files:**
- Modify: `.github/workflows/ci.yml`

**Interfaces:**
- Consumes: Tasks 7, 9 and 14
- Produces: job `bench-windows` (`windows-latest`, `needs: build`, `timeout-minutes: 120`, triggered by `workflow_dispatch` and by pushes to `main`) that uploads the artifact `karui-m1-windows-results` (`results/2026-12-m1-windows/`).
  - The workflow's `on:` becomes `push` + `workflow_dispatch` (dispatch needs write access, so Task 3's reason for "push only" still holds). The job has `if: github.event_name == 'workflow_dispatch' || github.ref == 'refs/heads/main'`.

- [ ] **Step 1: Write the job.** It:
  - checks out this repo, and `darkharasho/hml` at the full SHA `634a969c2c3463917f59b4aefc592306becb981e` into `hml/` (public repo; `actions/checkout` needs a full SHA)
  - sets up Node `24.22.3` and runs `npm ci` in `hml/` and in the repo root (Task 4 commits the root lockfile)
  - runs `node scripts/stage-hml.mjs --hml hml`
  - runs the same LLVM/MozTools env as `build`, then `cargo build --release -p karui-host -p karui-bench`
  - runs the stage- and HML-dependent tests with `KARUI_REQUIRE_STAGE=1`, `KARUI_REQUIRE_HML=1` and `HML_DIR=hml`: `cargo test --release -p karui-renderer`, `cargo test --release -p karui-host --test headless_hml`, and `npx vitest run --maxWorkers=2 packages/vite-plugin`, so none of them can pass by skipping
  - runs `target/release/karui.exe --smoke`
  - runs `target/release/karui-bench.exe --karui target/release/karui.exe --karui-app target/stage/karui --electron hml/node_modules/electron/dist/electron.exe --electron-app target/stage/electron --profile bench/fixtures/hml-profile --runs 6 --gate spike --condition both --visible --out results/2026-12-m1-windows`
    - `--condition both` runs cold and warm, and **the gate is evaluated on WARM** (controller ruling: warm is the installed app's second launch, with the whole caches and userData persisted). Cold is reported beside it.
    - Every path argument is made absolute at parse time, and the bench refuses to launch unless each isolation variable it sets is absolute and outside the real profile dirs. `LOCALAPPDATA` (the driver shader caches) and `APPDATA` are isolated per run; Electron also gets `--user-data-dir`.
    - The headless cage and the private D-Bus are Linux-only. On `windows-latest` the bench runs visibly on the CI VM's own desktop (no owner desktop is involved), so `--visible` (also the non-Linux default) applies.
    - The Linux-only levers (Task 20 Vulkan pin, Task 23 pipeline cache, Task 22 glibc allocator) do not apply on Windows; the Windows numbers are KarUI without them. Say so in the results header.
  - runs the IPC tool on both engines, and the empty-renderer and no-renderer baselines (the same IPC and baseline rows as the Linux run, per ruling C25), including `karui-bench.exe --measure-only -- target/release/karui.exe --app-dir bench/ipc` and the same with `--no-renderer`, saving the output into `results/2026-12-m1-windows/` (Task 16 needs them)
  - uploads the artifact
  - adds a step summary that prints `report.md` only. It never prints any signer or user name.
- [ ] **Step 2: Lint it.** Same check as Task 3 Step 3.
- [ ] **Step 3: Commit.** Message: `ci: Windows whole-app bench job (windows-latest)`.
- [ ] **Step 4: Wait for the owner.** After the owner approves a push, trigger it with `gh workflow run CI -R darkharasho/karui --ref main`, download it with `gh run download <id> -n karui-m1-windows-results -D results/2026-12-m1-windows`, and confirm 6 completed runs per engine. windows-latest has no GPU: GPUI runs on the Basic Render Driver (WARP) and Electron on SwiftShader/WARP. Record this in the results header and label every Windows result "measured on WARP (no GPU)" (ruling C32). Spec §3 says v1 requires a GPU, so this is a proxy (see Task 16).

### Task 16: Results and the go/no-go verdict

**Files:**
- Create: `docs/results/2026-12-m1-linux.md`, `docs/results/2026-12-m1-windows.md`, `docs/results/m1-decision.md`

**Interfaces:**
- Consumes: the Linux results after the optimisation pass, `results/2026-12-m1-linux-opt/` and `docs/results/2026-12-m1-linux-opt.md` (the pre-optimisation `results/2026-12-m1-linux/` from Task 14 is the "before"), and `results/2026-12-m1-windows/report.md` (Task 15)

- [ ] **Step 1: Write the two results docs.** The Linux doc builds on `docs/results/2026-12-m1-linux-opt.md` and `results/2026-12-m1-linux-opt/`; the Windows doc on the Task 15 CI results. Each is the pasted `report.md` (header: OS, CPU, RAM, memory kind, install sizes, HML commit `634a969`, Electron 44.8.0, the GPU or WARP note), plus:
  - the IPC round-trip numbers (Linux from Task 14, Windows from the Task 15 artifact)
  - the empty-renderer memory baseline (`karui --app-dir bench/ipc`), the no-renderer run (`--no-renderer`), and their difference as the renderer-runtime cost
  - the list of style approximations from `karui-styles.report.txt`
  - the side-by-side screenshots from Task 11 (Linux)
- [ ] **Step 2: Write `m1-decision.md`.**
  - Verdict (spec §6): **GO** only if, on both Linux and Windows, all 6 runs per engine completed, memory ≤ 50% of Electron's, and launch is no slower (within the 5% tolerance). Print the raw launch ratio per OS and say the tolerance was applied. Incomplete runs mean rerun, not a verdict. Otherwise **NO-GO: stop and report**, with the failing rows. JS error counts are reported and explained but don't decide the verdict.
  - Label the Windows verdict "measured on WARP/SwiftShader (no GPU)". Spec §3 says v1 requires a GPU, so list **for the owner**: decide whether a real-GPU Windows run is needed before M2.
  - Flag **for the owner**: the spec contradicts itself on `getSelection` (§5.4 says `window.getSelection()` returns the focused block's selection; §5.6 lists `getSelection` as not provided). The spike stubs it as `null`.
  - Then list what M2 inherits:
    - the realm-per-window decision, with the measured renderer-runtime cost
    - preload isolation
    - the dropped CSS (backdrop blur, letter-spacing, transitions), and restoring spec §5.5's build-time error for CSS outside the subset (the spike drops it and reports it)
    - the DOM stubs (`offsetWidth`, `getElementById('root')`, `getSelection()` → `null`, the in-memory `localStorage`)
    - the scroll and typing bench rows
    - the identifiers listed in `docs/notes/rename-later.md`
    - every `karui-electron` gap fixed in Task 10
    - the MutationObserver finding: HML's modals (the Settings dialog among them) cannot open without `MutationObserver`, which the spec leaves out (§5.6), so M2 needs an adaptation there
  - Record the **K1 spec deviation**: the IPC wire is SpiderMonkey's structured clone, not the M3 codec (spec §5.7). Behaviour is the same on the 51-value corpus. Two notes: an `Error` read from the native clone has no own `stack` property (the inherited accessor gives the same string; Electron's is an own property), and a Proxy is now refused like Electron (the earlier JS codec cloned it as a plain object).
  - Flag **for the owner** (C30): the DOM stubs `getSelection` and `getElementById` do not match spec §5.6 as written; list the difference.
  - Flag **for the owner** (C32): a real-GPU Windows run is needed before M2, since the CI result is from WARP.
  - List the **open items** from `docs/results/2026-12-m1-linux-opt.md`: interactive memory (scroll and typing) is unmeasured; Task 22's trim runs only after render-quiet, so a page that never goes quiet keeps the pre-trim footprint; cold launch is +12% (ratio 1.117) and does not gate.
  - Recommend a **quiet-machine gate re-run** (the Linux runs were taken under varying load), so the margins on the warm rows are confirmed before M2 is planned on them.
- [ ] **Step 3: Check privacy.** Run `grep -rnE "/home/|/Users/|C:\\\\Users" docs/results` and a grep for the owner's real name. Expected: no output.
- [ ] **Step 4: Commit.** Message: `docs: M1 spike results and go/no-go verdict`.

---

## Self-review notes

- **Spec coverage:**
  - §6 first gate → Tasks 10–16
  - §5.1 carry-over → Task 1
  - §5.2 threads → Tasks 2, 8, 10 and 11
  - §5.3 renderer, batching, events → Tasks 4 and 12
  - §5.4 elements (grid subset) → Tasks 5, 11, 12 and 13
  - §5.5 Tailwind → Tasks 6, 7 and 11
  - §5.6 DOM APIs (grid subset) → Task 8
  - §3 GPU message → Task 2
  - §6a HML stays buildable on Electron → the decision above and Task 7 Step 4
  - Deliberately left to later milestones: Markdown, dialogs (`dialog`), `select`, `textarea`, drag-and-drop, `title` tooltips, theme tokens restyling live, preload realm isolation, packaging and signing.
- **Interface names used across tasks:**
  - `Tree::apply`, `count_reachable`, `StyleTable::resolve`, `take_unknown`
  - `HostCore::handle`, `on_renderer_output`, `send_event`
  - `RendererInput`, `RendererOutput`
  - `ImageKey`, `ImageDone`
  - `GateKind::Spike`
  - `prepareProfile`
  - container ids `0`/`1`
  - each one is defined once, in the task that first uses it
