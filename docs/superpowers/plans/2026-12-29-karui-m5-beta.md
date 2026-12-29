# KarUI M5 Beta Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Friends can install KarUI HML from HML's normal 1.13.0 release and get updates, while everybody else is updated safely to a new Electron build.

**Architecture:** KarUI gains scrollbars (style compiler, layout engine, host), a signer check in the rescue, a dialog for a refused launch, a licences file and a release workflow that publishes a CI run's own archives. HML gets small UI and README changes and a release job that waits for the owner. New update-chain cases cover the step that everybody takes. Publishing comes last, one approval at a time.

**Tech Stack:** Rust, vendored GPUI 0.3 with Taffy, SpiderMonkey host, windows-sys, Node 24, vitest, GitHub Actions, electron-builder 26.15, electron-updater 6.8.9.

**Spec:** [2026-12-29-karui-m5-beta-design.md](../specs/2026-12-29-karui-m5-beta-design.md)

## Global Constraints

- No push, merge to `main`, tag, release, GitHub setting or publishing without the owner's OK. Both repos are public. HML work stays on HML's `karui` branch (`~/Documents/GitHub/hml-karui`).
- The owner's real name appears nowhere: use `darkharasho`. Never print a certificate's signer or subject, `publisherName`, or HML's `electron-builder.yml`; print only the signature's status.
- `defaultEngine` stays `electron`. KarUI's first release is `0.4.0`; HML's is `1.13.0`. A published version is never replaced.
- `electron-updater` 6.8.9 is used unmodified. Electron compatibility stays at 44.8.0.
- Tests never touch the owner's real HML data, wallet, `mimeapps.list`, applications folder, `~/.local/bin`, `~/AppImages` or registry, HML's real releases, or DevTools port 9333.
- GUI tests: headless cage, private D-Bus, temporary folders. Kill only PIDs the test started; no `pkill`, `killall` or group kills. Never run `karui-bench --visible`.
- Install nothing on Titan. `KARUI_DISPOSABLE_WINDOWS=1` is for CI runners only.
- vitest runs with `--maxWorkers=2`; heavy builds run under `nice -n 19`. Never `cargo clean`; never bare `git stash`.
- Changes to `vendor/gpui` are marked `KarUI:` and listed in `docs/notes/vendor-gpui.md`.
- Commits end with `Co-Authored-By: Claude Opus 5.6 <noreply@anthropic.com>`.

## Review Focus

1. **A box with only `overflow-y: auto`** (nearly all of HML's): CSS makes its other axis `auto` too, so wide content gets a horizontal scrollbar, but rounding must not make one appear. (Task 2)
2. **The content or box changes during a thumb drag** (new log lines, a resized window, the box removed): the thumb follows, nothing jumps or panics, and the drag ends on release outside the window. (Task 3)
3. **`publisherName` in every form electron-updater accepts** (text, list, full distinguished name, quoted commas): friends' way back must not be refused by mistake. (Task 4)
4. **The release workflow is started with a wrong, old, re-run or expired run, or twice:** it says which, and publishes nothing. (Task 7)
5. **A second launch with no dialog program, or no display:** it still ends, with the line on stderr and the same exit code. (Task 5)

## File Structure

| Path | Responsibility |
|---|---|
| `packages/vite-plugin/src/scrollbar.ts` | `::-webkit-scrollbar` rules to the table's `scrollbar` |
| `crates/karui-tree/src/{decl,table}.rs` | `Overflow::Auto`, `ScrollbarStyle` |
| `vendor/gpui/src/{style,taffy}.rs`, `elements/div.rs` | Gutters that settle in layout; an overlay that doesn't scroll |
| `crates/karui-host/src/scrollbar.rs` | Geometry, drawing, drag, track |
| `crates/karui-rescue/src/signer.rs` | Is this the expected publisher |
| `scripts/licences.mjs`, `scripts/licences/` | The licences file, accepted list, texts for crates that ship none |
| `scripts/release-run.mjs`, `.github/workflows/release.yml` | KarUI's release |
| `scripts/update-chain/` | `stays-on-electron`, `by-hand` |
| HML `src/preload`, `SettingsDialog.tsx`, `README.md`, `docs/`, `.github/workflows/release.yml` | HML's side |
| `docs/results/m5-beta.md` | What was measured, compared and published |

Order: scrollbars (1-3), rescue and launch (4-5), KarUI's release (6-7), HML (8-9), chains (10), checks (11), publishing (12). Tasks 4 to 9 don't depend on 1 to 3.

---

### Task 1: Scrollbar rules in the style table

**Files:**
- Create: `packages/vite-plugin/src/scrollbar.ts`, `packages/vite-plugin/test/scrollbar.test.ts`
- Modify: `packages/vite-plugin/src/compileClasses.ts` (`StyleTableJson`, `compileRoot`, `overflow*` near 421), `src/approximations.ts:22`, `crates/karui-tree/src/{decl,table}.rs`, `crates/karui-tree/tests/table.rs`; every match on `Overflow::Scroll` in `crates/karui-host/src/{style_map,piece}.rs`

**Interfaces:**
- Produces, in the table's JSON: `scrollbar?: { width?: number; height?: number; thumb?: DeclJson; thumbInset?: number }`. `thumb` holds `background` (a live colour stays live, as elsewhere in the table) and `borderRadius`; `thumbInset` is the transparent border's width.
- Produces, in Rust: `Overflow::Auto` beside `Scroll`, `Overflow::scrolls(self) -> bool` (both), and

```rust
pub struct ScrollbarStyle { pub width: f32, pub height: f32, pub thumb: Decl, pub thumb_inset: f32 }
impl StyleTable { pub fn scrollbar(&self) -> &ScrollbarStyle }   // the default without rules
```

- The default: 10 px both ways, inset 3, radius 999, thumb `#80808080`.

- [ ] **Step 1: Write the failing tests** in `scrollbar.test.ts`, with HML's three rules as input:

```ts
expect(table.scrollbar).toEqual({ width: 10, height: 10, thumbInset: 3, thumb: { background: lineColour, borderRadius: 999 } })
```

  where `lineColour` is what `bg-line` compiles to in the same table. Also: `overflow: auto` gives `'auto'` and `scroll` gives `'scroll'`; `::-webkit-scrollbar-track`, `.x::-webkit-scrollbar` and `::-webkit-scrollbar-thumb:hover` are still in `dropped`; a solid thumb border without `content-box` is dropped with its declaration; no rules gives no `scrollbar`. Change the expectations in `compileClasses.test.ts:187` and `approximations.test.ts:18` to match. In `table.rs`: a table with and without `scrollbar`, and one with only `width`, read as above.
- [ ] **Step 2: Run** `npx vitest run --maxWorkers=2 packages/vite-plugin` and `cargo test -p karui-tree`. Expected: the new tests fail.
- [ ] **Step 3: Implement.** The host still treats `Auto` as `Scroll` after this task (`scrolls()`), so nothing looks different yet.
- [ ] **Step 4: Run** both again, and `cargo test -p karui-host --test style_map --test pieces`. Expected: all pass.
- [ ] **Step 5: Commit** `styles: read ::-webkit-scrollbar, and tell auto from scroll`.

### Task 2: Gutters that settle in layout

**Files:**
- Modify: `vendor/gpui/src/style.rs` (near 192), `vendor/gpui/src/styled.rs`, `vendor/gpui/src/taffy.rs` (`run_taffy`, 581), `crates/karui-host/src/{view,style_map}.rs`, `docs/notes/vendor-gpui.md`
- Test: `vendor/gpui/src/taffy.rs` tests, `crates/karui-host/tests/{layout,parity}.rs`

**Interfaces:**
- Consumes: `Overflow::Auto`, `StyleTable::scrollbar()`.
- Produces, in GPUI: `Style::scrollbars: Option<Scrollbars>` and

```rust
pub struct Scrollbars { pub x: ScrollbarMode, pub y: ScrollbarMode, pub width: Pixels, pub height: Pixels }
pub enum ScrollbarMode { Never, Auto, Always }
impl ScrollHandle { pub fn gutters(&self) -> Size<Pixels> }  // width: the vertical bar's; zero when there is none
```

**The rule**, as in Chromium: a node whose subtree changed starts with gutters only for `Always`. After each pass, an `Auto` axis that overflows by 1 px or more gets its gutter. Gutters are only added while settling, so it ends after at most two extra passes per nesting level. A node that is clean keeps last frame's answer and costs no pass.

- [ ] **Step 1: Write the failing tests.** In `taffy.rs`, on a 100×100 box with a 10 px bar:
  - content 100 high: no gutter; 101 high: gutter 10, content 90 wide;
  - wrapping text that fits in 100 but not in 90: no gutter (Chromium starts without one);
  - a wide and a tall child: both gutters; a child 95 wide and 200 high: both too, since the first gutter causes the second overflow;
  - `Always` with little content: gutter 10;
  - content that shrinks back: the gutter is gone in the same frame, and equal inputs give equal bounds in 10 frames;
  - a scrolling box in another settles both;
  - scrolling only (a new offset, clean nodes) runs exactly one Taffy pass (count them under `test-support`).

  In `karui-host/tests/layout.rs`: `overflow-y: auto` alone makes the other axis `Auto`; a child 0.6 px too wide makes no horizontal gutter; `overflow-y: auto` with `overflow-x: hidden` never gets one; `clientWidth` of an overflowing box is 10 less than its padding box.
- [ ] **Step 2: Run** `cargo test -p gpui --lib taffy` and `cargo test -p karui-host --test layout`. Expected: the new tests fail.
- [ ] **Step 3: Implement.** Taffy has one `scrollbar_width` for both axes: give an axis its space by setting that axis' overflow to `Scroll` in the Taffy style and the other's to `Hidden`. If width and height differ, use padding on the far side instead. Percentages and `stretch` children then resolve against the smaller box by themselves. `measure_subtree` settles by the same code.
- [ ] **Step 4: Un-ignore** the two `*_scrollbar_gutter` tests in `parity.rs`, fold their edges into the normal tests, and delete `SCROLLBAR_GUTTER` and `Assert`.
- [ ] **Step 5: Run** step 2's commands, then `KARUI_REQUIRE_STAGE=1 cargo test -p karui-host --test parity --test pieces --test hml_interact`. Expected: all pass, none ignored for the gutter.
- [ ] **Step 6: Bench early.** The scroll part of the parity bench, this commit against its parent, 3+3 interleaved. If scroll p95 is worse by more than the spread between equal runs, find the cost; if it can't be removed, take the spec's fallback (§8) and write that in the ledger.
- [ ] **Step 7: Commit** `layout: scrollbars take their space, as in Chromium`.

### Task 3: Draw and use the scrollbars

**Files:**
- Create: `crates/karui-host/src/scrollbar.rs`, `crates/karui-host/tests/scrollbar.rs`
- Modify: `vendor/gpui/src/elements/div.rs`, `crates/karui-host/src/{view,select,lib}.rs`, `src/text_input/multi_line.rs`, `docs/notes/{known-gaps,vendor-gpui}.md`

**Interfaces:**
- Consumes: `ScrollHandle::gutters()`, `ScrollbarStyle`.
- Produces, in GPUI: `StatefulInteractiveElement::scroll_overlay(self, overlay: AnyElement) -> Self`: laid out in the box's padding box, not moved by the scroll offset, painted after the children and inside the box's clip.
- Produces, in the host:

```rust
pub(crate) struct Thumb { pub start: f32, pub len: f32 }
/// None when the content fits.
pub(crate) fn thumb(track: f32, client: f32, content: f32, offset: f32) -> Option<Thumb>;
pub(crate) fn offset_at(track: f32, client: f32, content: f32, thumb_start: f32) -> f32;
/// What a scrollbar moves: a box's ScrollHandle, a textarea or a select's list.
pub(crate) trait Scrolls { fn extent(&self, axis: Axis) -> Extent; fn scroll_to(&self, axis: Axis, offset: f32); }
pub(crate) fn scrollbars(target: Rc<dyn Scrolls>, style: &ScrollbarStyle, state: Rc<Interaction>) -> AnyElement;
```

- [ ] **Step 1: Write the failing tests.** Unit tests in `scrollbar.rs`: `thumb(100, 100, 400, 0)` is `{0, 25}`; at offset 300 it starts at 75; `thumb(100, 100, 100_000, 0).len` is 20; `thumb(100, 100, 100, 0)` is `None`; `offset_at` undoes `thumb` within 0.5 px, and stays within 0 and the maximum. In `tests/scrollbar.rs`, through the window as `hit_test.rs` does:

```rust
#[test] fn the_thumb_drags_and_the_page_hears_scroll_events()
#[test] fn a_drag_goes_on_outside_the_box_and_ends_on_release_outside_the_window()
#[test] fn a_click_in_the_track_moves_one_page_towards_it()      // by the client height
#[test] fn a_held_track_repeats_and_stops_at_the_pointer()       // 250 ms, then every 50 ms
#[test] fn the_horizontal_one_does_the_same()
#[test] fn the_scrollbar_takes_no_focus_selects_no_text_and_passes_no_click()
#[test] fn a_box_inside_another_moves_alone()
#[test] fn content_that_grows_or_shrinks_during_a_drag_keeps_the_thumb_in_the_track()
#[test] fn a_box_removed_during_a_drag_ends_it()
#[test] fn a_textarea_and_a_select_list_have_one()
#[test] fn the_thumb_follows_a_theme_change()
```

- [ ] **Step 2: Run** `cargo test -p karui-host --test scrollbar`. Expected: compile failure, no module `scrollbar`.
- [ ] **Step 3: Implement.** Where both axes have a bar, the corner belongs to neither track. A press sets the interaction's axis and grab point; moves are read at window level while it is held. Held track clicks use the view's timer, so an idle window has no wake-ups (`tests/idle.rs` stays green). A textarea wraps its text at the width less the gutter, by Task 2's rule.
- [ ] **Step 4: Run** the same, then `cargo test -p karui-host` in full. Expected: all pass.
- [ ] **Step 5: Look.** Pictures of the Settings dialog and the log list in both engines (the parity run leaves them in `target/hml-interact/parity_*` and `target/parity-electron`). Compare the thumb's place, width and colour in a dark and a light theme.
- [ ] **Step 6: Update** `known-gaps.md`: the gap goes, what isn't covered (spec §4.1) stays as one line. **Commit** `host: scrollbars`.

### Task 4: The rescue checks who signed

**Files:**
- Create: `crates/karui-rescue/src/signer.rs`
- Modify: `crates/karui-rescue/src/{install,feed,lib}.rs`, `crates/karui-rescue/Cargo.toml` (windows-sys features), `scripts/update-chain/windows.mjs` (`back-by-offer`), `docs/notes/known-gaps.md`

**Interfaces:**

```rust
// feed.rs. None: no publisherName, or null.
pub fn publisher_names(app_update_yml: &str) -> Result<Option<Vec<String>>>;
// signer.rs, on every system
pub(crate) fn is_expected(subject: &str, expected: &[String]) -> bool;
// install.rs, mod signature
pub fn check(path: &Path, file: &File, expected: Option<&[String]>) -> Result<()>;
```

- [ ] **Step 1: Write the failing tests** (they run on Linux too). The rules are `verifySignature` and `parseDn` in electron-updater 6.8.9 and builder-util-runtime; take the parser's cases from its source.

```rust
let subject = r#"CN="Example, Inc.", O=Example, C=US"#;
assert!(is_expected(subject, &["Example, Inc.".into()]));                    // a plain name is the CN
assert!(is_expected(subject, &["C=US, O=Example".into()]));                  // a full name: each part given
assert!(is_expected(subject, &["Other".into(), "Example, Inc.".into()]));    // any of them
for other in ["Example", "example, inc.", "O=Other", "CN=Example"] { assert!(!is_expected(subject, &[other.into()])); }
assert!(!is_expected(subject, &[]));
```

  For `publisher_names`: text, a list, an empty list (`Some([])`, refuses all), absent and `null` (`None`), a number (an error). An error's text never has the value.
- [ ] **Step 2: Run** `cargo test -p karui-rescue`. Expected: compile failure.
- [ ] **Step 3: Implement.** Read the signer from the state of the `WinVerifyTrust` call that is there already (`WTHelperProvDataFromStateData`, before it is closed), so that it is the same file handle's. Its subject by `CertNameToStrW` with `CERT_X500_NAME_STR | CERT_NAME_STR_REVERSE_FLAG`, as .NET writes it. The error is `the installer is signed by somebody else`, and takes the same path as a wrong checksum.
- [ ] **Step 4: Run** the same. Expected: all pass; `cargo clippy --workspace --all-targets` clean.
- [ ] **Step 5: Extend `back-by-offer`.** Write `publisherName: HML update chain` into the installed `app-update.yml` before the install that must work. Before it, one round with `publisherName: Somebody else`: nothing is installed, KarUI is still there, the message has the release page's address. Assert that no output or log has either name.
- [ ] **Step 6: Commit** `rescue: refuse an installer that somebody else signed`. (The Windows proof runs in Task 11.)

### Task 5: A message when KarUI won't start

**Files:**
- Modify: `crates/karui-electron/src/ops/single_instance/chromium.rs`, `src/ops/single_instance.rs`, `src/lib.rs`, `crates/karui-host/src/main.rs`
- Test: `chromium.rs` tests, `crates/karui-host/tests/handoff.rs`

**Interfaces:**
- Produces: `pub fn karui_electron::tell_when_refused(app_name: String)` (Linux). `main` calls it only for a launch with a window: not for `--headless`, `--cli` or `--smoke`.

- [ ] **Step 1: Write the failing tests** in `handoff.rs`, with a stand-in `kdialog` that records its arguments and `KARUI_TEST_QUIT_MS`:
  - `a_refused_launch_says_so`: title `HML`, message `HML is still closing. Close it and start HML again.`, the stderr line as today, the same exit code;
  - `a_refused_command_only_writes_to_stderr`: `--cli` and `--headless` start no dialog;
  - `a_refused_launch_without_a_dialog_program_still_ends`: empty `PATH`, no display;
  - in `chromium.rs`, `a_process_that_ends_while_the_launch_decides_is_no_reason_to_refuse`.
- [ ] **Step 2: Run** `cargo test -p karui-host --test handoff` and `cargo test -p karui-electron --lib single_instance`. Expected: the new tests fail.
- [ ] **Step 3: Implement.** When `end` answers `false`, look at the holder again: if it is gone, or another process, go round the loop instead of refusing. `refuse` writes its line, then calls `karui_rescue::dialog::tell` if there is a name.
- [ ] **Step 4: Run** both again. Expected: all pass.
- [ ] **Step 5: Commit** `linux: say why a launch ends when the old one won't`.

### Task 6: Other people's licences

**Files:**
- Create: `scripts/licences.mjs`, `scripts/licences.test.mjs`, `scripts/licences/accepted.json`, `scripts/licences/texts/*.txt`
- Modify: `scripts/build-host-linux.sh`, `scripts/build-host-windows.ps1`, `scripts/build-release-archive.mjs` (`PLATFORMS.*.host`), `packages/packager/src/assemble.mjs` (`placeHost`), `packages/packager/test/{assemble,release-archive}.test.mjs`, `packages/packager/README.md`, `.github/workflows/ci.yml`

**Interfaces:**
- Produces: `node scripts/licences.mjs --platform linux|win --out <file>`, and `collect({ platform }) -> { text, problems }`. The file is `THIRD-PARTY-LICENSES.txt`: in the host folder, in the archive under `host/`, and at the top of a packed app.

What it covers: the crates in `cargo metadata --locked --filter-platform` that `karui` and `karui-rescue` use at run time; `vendor/gpui*`; SpiderMonkey, ICU and what they bundle (from `mozjs_sys`' sources); `crates/karui-js/js/LICENSES-node.md` and `js/vendor/LICENSES.md`; the npm packages that the renderer runtime contains. Accepted: MIT, Apache-2.0 (also with LLVM-exception), BSD-2-Clause, BSD-3-Clause, ISC, Zlib, 0BSD, CC0-1.0, Unlicense, BSL-1.0, Unicode-3.0, CDLA-Permissive-2.0, MPL-2.0. In an `OR` one accepted licence is enough; in an `AND` all must be. About 30 crates ship no licence file: the standard text from `texts/` with the crate's authors and address. MPL-2.0 also needs the address of the exact source version.

- [ ] **Step 1: Write the failing tests** (`node --test scripts/licences.test.mjs`): `MIT/Apache-2.0`, `(MIT OR Apache-2.0) AND Unicode-3.0` and `Apache-2.0 OR GPL-2.0-only` pass; `GPL-3.0`, `MIT AND GPL-3.0`, an empty one and an unknown one are problems that name the package; a crate without a file gets the standard text; equal texts appear once with all their packages; two runs give the same bytes; no path of this machine is in the text. On the real tree: no problems, and `gpui`, `SpiderMonkey`, `ICU` and `react-reconciler` (if the runtime has it) are named.
- [ ] **Step 2: Run** it. Expected: fails, no module.
- [ ] **Step 3: Implement**, with no new dependency. Both host builds call it; a problem ends the build. `placeHost` copies the file and throws if the host has none.
- [ ] **Step 4: Run** it, then `npx vitest run --maxWorkers=2 packages/packager`. Expected: all pass. Electron builds of HML have no such file (assert in `release.test.mjs`).
- [ ] **Step 5: Add** the test to CI's `linux` and `windows` jobs. **Commit** `licences: ship the texts of what KarUI contains`.

### Task 7: KarUI's release workflow

**Files:**
- Create: `scripts/release-run.mjs`, `scripts/release-run.test.mjs`, `.github/workflows/release.yml`
- Modify: `packages/packager/README.md` ("The release archive"), `.github/workflows/ci.yml` (run the test)

**Interfaces:**
- `checkRun({ run, version, artifacts, isOnMain, tags, releases }) -> string[]` (reasons to refuse), and `notes({ version, run, sums }) -> string`.
- The workflow: `workflow_dispatch` with `run` (number) and `version`; `permissions: contents: write, actions: read`; every action by commit.

- [ ] **Step 1: Write the failing tests:** a green push run of `ci.yml` on a commit on `main` with both archives gives `[]`. One reason each for: another workflow; not finished; failed; a pull request's run or a fork's; a commit not on `main`; a missing or expired artifact; an archive whose name has another version; an existing tag or release `v<version>`, drafts included; a version that isn't `x.y.z`. The notes have both sha256s, the run's number and the commit, and nothing else.
- [ ] **Step 2: Run** `node --test scripts/release-run.test.mjs`. Expected: fails.
- [ ] **Step 3: Implement.** The workflow downloads `karui-archive-linux` and `karui-archive-win` of that run, checks, makes a draft release with the two files on the run's commit, downloads them again and compares the sha256, then publishes. A failure before that leaves only a draft, and the message says to delete it. Input values reach the shell through `env`, never inside a script.
- [ ] **Step 4: Run** the test again. Expected: all pass. Run `checkRun` for real, read-only, against run 52463589456 with version 0.4.0, and note what it says.
- [ ] **Step 5: Commit** `release: publish the archives of a CI run`.

### Task 8: HML's settings, version and README

**Files (HML, `karui` branch):**
- Modify: `src/preload/index.ts` and its types, `src/renderer/src/components/SettingsDialog.tsx` (393, 545), `README.md` (after "Download"), `docs/RELEASING.md`, `docs/release-notes-style.md`
- Create: `src/renderer/src/engineView.ts`, `tests/renderer/engineView.test.ts`

**Interfaces:**
- `window.hmlEngine: 'karui' | 'electron'`, from `process.versions.karui` in the preload.
- `versionLabel(version: string | null, engine: Engine): string`; `showsBrowserSetting(engine: Engine): boolean`.

- [ ] **Step 1: Write the failing tests:** `versionLabel('1.13.0', 'karui')` is `HML v1.13.0 KarUI beta`, with `'electron'` it is `HML v1.13.0`, and with `null` it is `HML`; `showsBrowserSetting` is `false` only for `karui`.
- [ ] **Step 2: Run** `npx vitest run --maxWorkers=2 tests/renderer/engineView.test.ts`. Expected: fails.
- [ ] **Step 3: Implement.** The stored setting isn't touched, so it is as it was after going back to Electron.
- [ ] **Step 4: Write the README section** "Try the KarUI beta" with what spec §5 lists: what it is, `hml-karui-<version>-setup.exe` and `hml-karui-<version>.AppImage`, that settings and mods stay, going back with the `hml-electron` file, the Linux steps in both directions (close HML, download, delete the old file, start the new one), that two copies side by side aren't supported, and where to report. The notes style says that the body starts with a table of normal downloads, and the beta comes last under its own heading.
- [ ] **Step 5: Run** `npm run typecheck && npm run lint && npx vitest run --maxWorkers=2`. Expected: all pass. In KarUI's `hml_interact` rig, a picture of Settings with the label and without the toggle.
- [ ] **Step 6: Commit** `settings: say when this is the KarUI beta`.

### Task 9: HML's release waits for the owner

**Files (HML, `karui` branch):**
- Modify: `.github/workflows/release.yml`, `docs/RELEASING.md`
- Test: `tests/scripts/releaseWorkflow.test.ts`

- [ ] **Step 1: Write the failing test**, which reads the workflow as YAML: every `uses:` ends in `@` and 40 hex digits; `publish` needs `check` and has `environment: release`; `check` needs `build` and `build-mac`; only `publish` contains `--draft=false`; its first step after checkout is `scripts/draftRelease.mjs`.
- [ ] **Step 2: Run** `npx vitest run --maxWorkers=2 tests/scripts/releaseWorkflow.test.ts`. Expected: fails.
- [ ] **Step 3: Implement.** Split today's `publish`: a new `check` does the draft check, the update files and the notes before the wait, so the owner tries a draft that is known to be whole; `publish` checks again that it is a draft, and publishes. Look up each action's commit from its tag with `gh api`, keep the versions in use, and add the version as a comment.
- [ ] **Step 4: Run** it again. Expected: passes. `RELEASING.md` says how to approve, that a wait ends after 30 days, and how to take the wait out.
- [ ] **Step 5: Commit** `release: pin every action, and wait for the owner`. The environment itself is made in Task 12.

### Task 10: The update everybody gets, and by hand

**Files:**
- Modify: `scripts/update-chain/{builds,cases,windows-builds,windows}.mjs`, `lib.test.mjs`, `windows.test.mjs`, `packages/packager/README.md`

**Interfaces:**
- Produces: a build and feed `plain`: 1.90.0 with Electron on the default channel. `back` (1.90.1, Electron) is its later one.

- [ ] **Step 1: Write `stays-on-electron`** for both systems: the published 1.12.3 with a profile, secrets and links → `plain` by restart, then `back` by quitting; and a second time with the two ways swapped. After each step: engine `electron` and the version; `checkSecrets`; the data snapshot is unchanged; links, shortcuts and file names as in `data` and `entries`; the feed was asked only for `latest*.yml` and `hml-<version>` files; nothing named `*karui*`, `*-host` or `*-rescue*` is installed.
- [ ] **Step 2: Write `by-hand`** for Linux, following the README's steps word for word: 1.12.3 is closed, `hml-karui-1.90.0.AppImage` is put there, the old file deleted, the new one started; later the same with `hml-electron-1.90.0.AppImage`. After each: data and secrets, an nxm link opens the new file, the `hml` command answers from it, and no entry names the old file.
- [ ] **Step 3: Run** `node --test scripts/update-chain/lib.test.mjs scripts/update-chain/windows.test.mjs` and `nice -n 19 node scripts/update-chain/linux.mjs --only stays-on-electron,by-hand`. Expected: 2 passed. A failure here is a finding about the product first: fix the cause, not the case.
- [ ] **Step 4: Run** `nice -n 19 node scripts/update-chain/linux.mjs`. Expected: every case passes.
- [ ] **Step 5: Commit** `update-chain: the update everybody gets, and changing by hand`.

### Task 11: Check the whole

**Files:**
- Create: `docs/results/m5-beta.md`
- Modify: KarUI's `HML_SHA`, HML's `karui.json`, `docs/notes/known-gaps.md`

- [ ] **Step 1: Run everything locally:** `cargo test --workspace`, clippy, `npx vitest run --maxWorkers=2`, the node tests, and HML's tests. Expected: all pass.
- [ ] **Step 2: Ask the owner once** for pushes to a KarUI branch `m5-beta` and HML's `karui`, and for follow-up fixes and pins on both. Grep every push for the name first.
- [ ] **Step 3: Push, and pin** as in M4: KarUI's CI makes archives, HML pins the run, HML's signed test run goes through every case, `HML_SHA` follows. Expected: both green; every signature `Valid`; `stays-on-electron` and the extended `back-by-offer` among the Windows cases; 0 log lines with the name.
- [ ] **Step 4: Compare the Electron build** with the published 1.12.3, on both systems: the list of files with sizes, Electron's version, fuses (`@electron/fuses read`), `package.json`, `app-update.yml`'s keys without values, the installer's settings (names, folder, per user, shortcuts, protocol). Explain each difference in `m5-beta.md`; one that can't be explained stops the release.
- [ ] **Step 5: Bench** against M4's KarUI: M3's scroll bench, typing, memory, launch, 6+6 interleaved. Expected: no worse than the spread between equal runs.
- [ ] **Step 6: Look** at the pictures from Task 3 again in the packed app, and write the results. Whole-branch review; fix what it finds; run step 3 again if code changed.

### Task 12: Publish, one OK at a time

Each step marked **OK** starts with a question to the owner that says what becomes public.

- [ ] **Step 1 (OK): KarUI `main`.** Fast-forward it to the tested commit. The run HML pinned stays the one to release.
- [ ] **Step 2 (OK): KarUI `v0.4.0`.** Start `release.yml` with that run's number. Expected: the two files' sha256 are those of the signed test run's archives.
- [ ] **Step 3: Pin it in HML.** Both sha256 in `karui.json`; `fetch-karui.mjs` gets both from the release. `karui` takes in `main`. Write the 1.13.0 notes in HML's style and show them to the owner. HML's CI and the signed test run are green on that commit.
- [ ] **Step 4 (OK): the environment `release`** in HML's settings: the owner as required reviewer, self-review allowed, tags `v*` only. Check that a job can't start in it without approval.
- [ ] **Step 5 (OK): HML `karui` into `main`.**
- [ ] **Step 6 (OK): the tag `v1.13.0`.** Read the logs of every job for the name. Check the draft: every file in `docs/RELEASING.md`'s table, signatures `Valid`, `latest*.yml` naming only `hml-1.13.0` files, and `latest-mac.yml` with the same keys and kinds of files as 1.12.3's. A failure means a fix under the next version number, and the old draft is deleted (ask first).
- [ ] **Step 7: The owner's trial.** A checklist on a canvas, about 20 minutes per system, with spec §7 step 4's items and the two things that can't work on a draft.
- [ ] **Step 8 (OK): the owner approves the waiting job.** Then, before any friend is told: a real click on the rescue's "Install the Electron version" on each system, and an installed 1.12.3 that updates itself to 1.13.0.
- [ ] **Step 9: The text for friends,** in the owner's voice (`harasho-voice`), for the owner to send.
- [ ] **Step 10: Finish.** Results and memory updated, `cargo-trim`, the worktrees' `target/` folders deleted. 1.13.1 about a week later is its own small job.
