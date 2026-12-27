# KarUI M4 Implementation Plan: packaging, updates, data carry-over, way back

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** An installed Electron HML can update itself into a packaged KarUI HML, keep its data and secrets, keep updating, and go back to Electron.

**Architecture:** The host learns to run as a packaged app and gains a Chromium-compatible `safeStorage`, `net.request` and the pieces electron-updater touches. A new JS package, `@karui/packager`, assembles the app folder and wraps it with `electron-builder --prepackaged`. A small crate, `karui-rescue`, holds the launch marker and the "install the Electron version" path, and on Linux is also the static launcher in front of the host.

**Tech Stack:** Rust 1.100, SpiderMonkey host (`karui-js`), GPUI, zbus, windows-sys, Node 24, electron-builder 26.15, electron-updater 6.8, vitest.

**Spec:** [2026-12-27-karui-m4-packaging-design.md](../specs/2026-12-27-karui-m4-packaging-design.md)

## Global Constraints

- App id `com.darkharasho.hml`; `package.json` keeps `"name": "hml"` and never gains a `productName`; Linux data folder is `~/.config/hml`.
- Electron compatibility target is 44.8.0; `electron-updater` 6.8.x is used unmodified.
- Linux host: no glibc symbol newer than 2.35. Windows 10 or later, with no separately installed Visual C++ runtime.
- Never create an encryption key unless the store clearly says there is none; never overwrite an existing entry.
- No plaintext, key or token in logs, errors or test output.
- No push, merge to `main`, tag, release or publishing without the owner's OK. HML work stays on HML's `karui` branch, in its own worktree.
- The owner's real name appears nowhere. Use `darkharasho`. Never print a certificate's subject or publisher; print only its status.
- Tests never touch the owner's real HML data, wallet, `mimeapps.list`, applications folder or registry, HML's real releases, or DevTools port 9333.
- GUI tests: headless cage and a private D-Bus, as in `crates/karui-host/tests/no_gpu.rs`. Kill only PIDs the test started; no `pkill`, `killall` or group kills.
- vitest runs with `--maxWorkers=2`. Heavy builds run under `nice -n 19`.

## Review Focus

1. **The AppImage sits in a folder HML can't write to, or the disk is full:** the update or rescue fails with a message, and the installed file still runs. (Tasks 9 and 11)
2. **Paths with spaces, quotes or non-ASCII characters** in the AppImage path, Windows user name or data folder: launch, update, link repair and rescue all work. (Tasks 4, 8 and 9)
3. **The wallet is locked at launch and unlocked later in the same run:** secrets read as unavailable, then work, with no new key. (Task 2)
4. **The user is offline or behind a portal that answers HTML when the rescue offer appears:** it is refused as a bad download and shows the release address. (Task 9)
5. **HML is launched by an nxm link or `hml --cli` while an update is being applied:** nothing runs against the data folder twice. (Task 7)

## File Structure

| Path | Responsibility |
|---|---|
| `crates/karui-electron/src/os_crypt/{mod,linux,windows}.rs` | Chromium `v10`/`v11` formats; finding the key |
| `crates/karui-electron/src/ops/safe_storage.rs`, `js/electron/safe_storage.js` | The Electron API over it |
| `crates/karui-electron/js/electron/{net,auto_updater,updater_spawn}.js` | What electron-updater touches |
| `crates/karui-secret-fakes/` | Test-only fake KWallet and Secret Service on a private bus |
| `crates/karui-host/src/packaged.rs` | Finding `resources/app`, packaged arguments |
| `crates/karui-host/src/handoff.rs` | Waiting for the old app |
| `crates/karui-rescue/` | Launch marker, offer dialog, download and install; Linux launcher binary |
| `packages/packager/` | `karui-pack`: build, assemble, brand, sign, wrap |
| `scripts/update-chain/` | Local feeds and the end-to-end update tests |
| HML `src/main/{index.ts,linuxEntries.ts}`, `src/main/nexus/`, `.github/workflows/` | HML's side |

Order: secrets (1-3), running packaged (4-5), packaging (6), handoff and HML (7-8), rescue (9), channels (10), Linux chain (11), Windows (12-13), small fix (14), results (15). Only Task 13 needs a push.

---

### Task 1: Chromium's encrypted-value formats

**Files:**
- Create: `crates/karui-electron/src/os_crypt/mod.rs`
- Modify: `crates/karui-electron/src/lib.rs` (add `mod os_crypt;`), `crates/karui-electron/Cargo.toml` (`aes`, `cbc`, `aes-gcm`, `pbkdf2`, `sha1`, `getrandom`)

**Interfaces:**
- Produces:

```rust
pub(crate) enum Key { LinuxKeyring([u8; 16]), LinuxFixed([u8; 16]), Windows([u8; 32]) }
pub(crate) enum CryptError { UnknownFormat, WrongKey }          // Display never includes data
pub(crate) fn linux_key(password: &[u8]) -> [u8; 16];
pub(crate) fn encrypt(key: &Key, plain: &str) -> Vec<u8>;
pub(crate) fn decrypt(key: &Key, data: &[u8]) -> Result<String, CryptError>;
```

- [ ] **Step 1: Write the failing tests** in `os_crypt/mod.rs`:

```rust
#[test] fn linux_values_use_chromiums_layout() {
    let key = Key::LinuxKeyring(linux_key(b"peanuts"));
    let data = encrypt(&key, "secret");
    assert_eq!(&data[..3], b"v11");
    assert_eq!(data.len(), 3 + 16);
    assert_eq!(decrypt(&key, &data).unwrap(), "secret");
}
#[test] fn the_fixed_password_writes_v10() {
    assert_eq!(&encrypt(&Key::LinuxFixed(linux_key(b"peanuts")), "x")[..3], b"v10");
}
#[test] fn windows_values_are_v10_nonce_ciphertext_tag() {
    let key = Key::Windows([7; 32]);
    let data = encrypt(&key, "secret");
    assert_eq!((&data[..3], data.len()), (&b"v10"[..], 3 + 12 + 6 + 16));
    assert_ne!(data, encrypt(&key, "secret")); // a fresh nonce each time
    assert_eq!(decrypt(&key, &data).unwrap(), "secret");
}
#[test] fn a_wrong_key_short_or_unprefixed_value_is_an_error() {
    let data = encrypt(&Key::Windows([7; 32]), "secret");
    assert!(matches!(decrypt(&Key::Windows([8; 32]), &data), Err(CryptError::WrongKey)));
    for bad in [&b""[..], b"v1", b"v10", b"v11abc", b"plain text"] {
        assert!(decrypt(&Key::Windows([7; 32]), bad).is_err());
    }
}
```

- [ ] **Step 2: Run** `cargo test -p karui-electron --lib os_crypt`. Expected: compile failure, `linux_key` not found.
- [ ] **Step 3: Implement.** Linux: PBKDF2-HMAC-SHA1, salt `saltysalt`, 1 iteration, 16-byte key; AES-128-CBC, IV of 16 spaces, PKCS#7. Windows: AES-256-GCM, 12-byte random nonce. Task 2 step 1 checks these against real Electron.
- [ ] **Step 4: Run** the same command. Expected: 4 passed.
- [ ] **Step 5: Commit** `electron: Chromium's encrypted value formats`.

### Task 2: `safeStorage` on Linux

**Files:**
- Create: `crates/karui-secret-fakes/{Cargo.toml,src/lib.rs,src/main.rs}`, `crates/karui-electron/src/os_crypt/linux.rs`, `crates/karui-electron/src/ops/safe_storage.rs`, `crates/karui-electron/tests/safe_storage_linux.rs`, `docs/notes/safe-storage.md`
- Modify: `crates/karui-electron/js/electron/safe_storage.js`, `src/ops/mod.rs`, `src/lib.rs`, `tests/electron/stubs/safe-storage.{js,out}` (move to `tests/electron/safe_storage/basic-text.{js,out}`, forcing `basic_text` with `// env:`)

**Interfaces:**
- Consumes: Task 1.
- Produces:

```rust
// os_crypt: what either platform returns
pub(crate) enum KeyState { Ready(Key), Unavailable }
pub(crate) struct Found { pub backend: &'static str, pub state: KeyState }
pub(crate) fn find_key(app_name: &str, user_data: &Path, create: bool) -> Found;
```
  Ops `safeStorageStatus() -> { available, backend }`, `safeStorageEncrypt(string) -> bytes`, `safeStorageDecrypt(bytes) -> string`. The binary `karui-secret-fakes --kwallet|--secret-service [--locked] [--refuse] --state <json>` claims the service's bus name and prints `ready`; `<json>` holds entries and a list of calls.

- [ ] **Step 1: Record real Electron.** Write the fakes, then run HML's Electron 44.8.0 on a small script (`encryptString('probe')`, print the backend) against each, on a private bus with a temporary home and a `package.json` whose name is `hml`. Do it with `XDG_CURRENT_DESKTOP=KDE` + `KDE_SESSION_VERSION=6`, `GNOME`, and unset. Write to `docs/notes/safe-storage.md`: the backend chosen, bus names, folder, entry and attributes, whether the value is `v10` or `v11`, and what a first run creates. Keep the encrypted `probe` values and the fakes' generated passwords as fixtures in `crates/karui-electron/tests/fixtures/safe_storage/`.
  **If this contradicts Task 1's parameters or the spec's §5.4, stop and report before continuing.**
- [ ] **Step 2: Write the failing tests** in `tests/safe_storage_linux.rs`, each running `karui-electron-test` against a fake on a private bus:

```rust
#[test] fn reads_what_electron_wrote_in_kwallet()          // fixture decrypts to "probe"
#[test] fn reads_what_electron_wrote_in_the_secret_service()
#[test] fn electron_reads_what_karui_wrote()                // runs Electron; skipped without KARUI_ELECTRON
#[test] fn a_first_run_creates_the_entry_electron_would()   // the fake's state equals step 1's record
#[test] fn a_locked_store_is_unavailable_and_nothing_is_written() // status.available == false; no write call
#[test] fn a_refused_prompt_is_unavailable_and_nothing_is_written()
#[test] fn an_error_from_the_store_is_not_read_as_no_entry()      // no write call
#[test] fn unlocking_later_in_the_same_run_works()          // false, unlock, true, "probe" decrypts
#[test] fn an_existing_shared_entry_is_never_rewritten()
#[test] fn no_secret_service_means_basic_text()             // backend "basic_text"
```

- [ ] **Step 3: Run** `cargo test -p karui-electron --test safe_storage_linux`. Expected: all fail, "Encryption is not available".
- [ ] **Step 4: Implement** `linux.rs` with zbus, using the names in `docs/notes/safe-storage.md`. Look the key up on first use, not at startup. Cache only `Ready`; retry `Unavailable` on the next call. Pass `create: true` only from encrypt. `safe_storage.js` keeps its current error texts.
- [ ] **Step 5: Run** the tests again, then `cargo test -p karui-electron --test electron_suite`. Expected: all pass.
- [ ] **Step 6: Commit** `electron: safeStorage reads and writes Chromium's format on Linux`.

### Task 3: `safeStorage` on Windows

**Files:**
- Create: `crates/karui-electron/src/os_crypt/windows.rs`, `crates/karui-electron/tests/safe_storage_windows.rs`
- Modify: `crates/karui-electron/Cargo.toml` (`Win32_Security_Cryptography`), `.github/workflows/ci.yml` (run both safe-storage tests)

**Interfaces:**
- Consumes: `Found`, `KeyState`, `Key::Windows` and the ops from Tasks 1-2.
- Produces: `find_key` for Windows, reading `<userData>\Local State`.

- [ ] **Step 1: Write the failing tests:**

```rust
#[test] fn a_key_made_by_electron_decrypts_its_value()      // the test makes both with HML's Electron
#[test] fn electron_reads_what_karui_wrote()
#[test] fn a_missing_local_state_gets_a_key_electron_accepts()
#[test] fn other_fields_in_local_state_survive()            // {"a":{"b":1}} is still there after a key is added
#[test] fn an_unreadable_local_state_or_key_is_unavailable_and_left_alone() // bytes unchanged
```

- [ ] **Step 2: Implement:** `os_crypt.encrypted_key` is base64 of `DPAPI` + `CryptProtectData` output of a 32-byte key. Write through a temporary file and rename. Only a missing file or a missing field counts as "no key". An invalid file, or a failed `CryptUnprotectData`, is `Unavailable`.
- [ ] **Step 3: Check** `cargo check -p karui-electron --tests --target x86_64-pc-windows-msvc` if the target is usable here; otherwise run on Titan: `cargo test -p karui-electron --test safe_storage_windows`. Expected: 5 passed on Windows.
- [ ] **Step 4: Commit** `electron: safeStorage reads and writes Chromium's format on Windows`.

### Task 4: Running as a packaged app

**Files:**
- Create: `crates/karui-host/src/packaged.rs`, `crates/karui-host/tests/packaged.rs`, `tests/electron/app/packaged.{js,out}`
- Modify: `crates/karui-host/src/main.rs`, `launch.rs` (`split_args` callers), `crates/karui-electron/src/lib.rs`, `src/ops/app.rs`, `js/electron/{app,setup}.js`

**Interfaces:**
- Produces:

```rust
// karui-electron
pub struct AppSpec { /* existing fields */ pub packaged: bool }
// karui-host::packaged
pub struct Packaged { pub app_dir: PathBuf, pub exec_path: PathBuf }
pub fn find(exe: &Path, launcher: Option<&OsStr>) -> Option<Packaged>; // launcher = $KARUI_LAUNCHER
pub fn app_args(args: &[String]) -> Vec<String>;                       // drops Chromium-only switches
```

- [ ] **Step 1: Write the failing tests.** Unit tests in `packaged.rs`:

```rust
#[test] fn finds_the_app_beside_the_executable()      // <dir>/resources/app/package.json
#[test] fn no_app_folder_means_not_packaged()
#[test] fn the_launcher_path_becomes_exec_path()
#[test] fn chromium_switches_are_dropped_and_the_rest_kept() {
    assert_eq!(app_args(&s(&["--no-sandbox", "nxm://a/b?c=1"])), s(&["nxm://a/b?c=1"]));
    assert_eq!(app_args(&s(&["--cli", "games", "--json"])), s(&["--cli", "games", "--json"]));
}
```
  `tests/packaged.rs` copies the `karui` binary to `<tmp>/dir with 'quote é/app(.exe)`, adds a fixture app and runs it with `--headless`. It asserts `app.isPackaged === true`, `process.resourcesPath` is `<dir>/resources`, `process.argv` equals `[exe, 'nxm://x']`, `process.defaultApp` is `undefined`, `app.getPath('userData')` ends in the package's `name`, and `setAsDefaultProtocolClient('karui-test')` stores a command with no `--app-dir`, on a temporary home (Linux only).

- [ ] **Step 2: Run** `cargo test -p karui-host --test packaged --lib packaged`. Expected: compile failure.
- [ ] **Step 3: Implement.** An explicit `--app-dir` wins and keeps today's behaviour exactly. `app_args` drops only `--no-sandbox`, `--disable-gpu-sandbox`, `--ozone-platform*` and `--enable-features=*`; bench and test flags are ignored on packaged launches except `--headless` and its two companions. `setMainArgument` is skipped when packaged.
- [ ] **Step 4: Run** those tests, then `cargo test -p karui-electron --test electron_suite app instance` and `cargo test -p karui-host --test deep_link`. Expected: pass.
- [ ] **Step 5: Commit** `host: run a packaged app from resources/app`.

### Task 5: What electron-updater touches

**Files:**
- Create: `crates/karui-electron/js/electron/{net,auto_updater}.js`, `tests/electron/net/{request,redirect,range,abort,errors}.{js,out}`, `scripts/update-chain/updater-smoke.mjs`, `scripts/update-chain/fixture-app/{package.json,main.js}`
- Modify: `js/electron/{index,session,app}.js`, `crates/karui-electron/tests/electron_suite.rs` (area `net`), `docs/notes/known-gaps.md`

**Interfaces:**
- Consumes: Task 4's packaged launch.
- Produces: `electron.net.request(options) -> ClientRequest` (`setHeader`, `removeHeader`, `getHeader`, `write`, `end`, `abort`, `followRedirect`; events `response`, `redirect`, `error`, `abort`, `close`, `login`), with a response that is a readable stream having `statusCode`, `statusMessage` and `headers`; `electron.autoUpdater`, an `EventEmitter`; `app.relaunch(options?)`.

- [ ] **Step 1: Write the `net` cases** against a local `node:http` server, recording each `.out` from Electron 44.8.0 with `tools/electron-ref`: GET with headers, POST body, `redirect: 'manual'` with `followRedirect()`, `Range: bytes=2-5` returning 206, a multi-range request, `abort()` mid-body, a refused connection, and a body of 20 MB whose SHA-512 is printed.
- [ ] **Step 2: Run** `cargo test -p karui-electron --test electron_suite net`. Expected: fail, `net` is undefined.
- [ ] **Step 3: Implement** `net.js` over the existing fetch ops in `crates/karui-js/src/ops/fetch.rs`, streaming the body rather than buffering it. `relaunch` starts `$APPIMAGE` or `process.execPath` on exit. In `known-gaps.md`, list `net` options that are ignored.
- [ ] **Step 4: Write `updater-smoke.mjs`:** package the fixture app folder by hand around a debug `karui`, serve a `generic` feed on a random local port, and drive the real `electron-updater` from HML's `node_modules`. It asserts, in order: `update-available`, `download-progress`, `update-downloaded`; a file with the right SHA-512 in the cache; a feed with a wrong SHA-512 emits `error`; and a connection dropped halfway emits `error`, leaves the app running, and succeeds on a second check.
- [ ] **Step 5: Run** `node scripts/update-chain/updater-smoke.mjs`. Expected: `updater-smoke: ok`.
- [ ] **Step 6: Commit** `electron: net.request, autoUpdater and relaunch, enough for electron-updater`.

### Task 6: The packager, on Linux

**Files:**
- Create: `packages/packager/{package.json,src/cli.mjs,src/build-app.mjs,src/assemble.mjs,src/wrap.mjs,src/glibc.mjs}`, `packages/packager/test/{assemble,wrap,glibc}.test.mjs`, `scripts/build-host-linux.sh`, `packages/packager/README.md`
- Modify: `scripts/stage-hml.mjs` (use `build-app.mjs`; its output stays the same), `.github/workflows/ci.yml`

**Interfaces:**
- Produces:

```
karui-pack --app <checkout> [--ref <commit>] --host <dir> --out <dir> --platform linux|win
           --channel latest|karui|electron --engine karui|electron [--version <x.y.z>] [--feed <url>] [--sign]
```
```js
buildApp({ app, ref, out, engines: ['karui','electron'] })            // → { karui: dir, electron: dir }
assemble({ built, hostDir, appConfig, out, platform })                // → unpacked dir, laid out as spec §5.1
wrap({ unpacked, appConfig, out, platform, channel, engine, version, feed, sign }) // → [artifact paths]
maxGlibc(file)                                                       // → '2.35'
```
  A host dir holds `karui(.exe)` and, on Linux, `karui-launcher` and `lib/`. Until Task 9 adds the launcher, `assemble` puts the host itself at `hml`.

- [ ] **Step 1: Write the failing tests** (vitest, fixture app with a stub host):

```js
it('lays the app out as the spec says')            // hml, resources/app/{package.json,out,node_modules}, resources/ecosystem-snapshot.json
it('ships production dependencies only')           // zustand present, vitest and electron absent
it('keeps 7za executable')                         // mode & 0o111
it('refuses a package.json with a productName')    // throws /productName/
it('writes the channel into app-update.yml')       // channel: karui; none for latest
it('names the files per engine')                   // see the table below
it('--feed replaces the publish config')           // provider: generic, url
it('reads the newest glibc symbol a file needs')   // maxGlibc(fixture) === '2.17'
```

  | Channel | Linux file | Windows file | Update files |
  |---|---|---|---|
  | `latest` | `hml-<v>.AppImage` | `hml-<v>-setup.exe` | `latest-linux.yml`, `latest.yml` |
  | `karui` | `hml-karui-<v>.AppImage` | `hml-karui-<v>-setup.exe` | `karui-linux.yml`, `karui.yml` |
  | `electron` | `hml-electron-<v>.AppImage` | `hml-electron-<v>-setup.exe` | `electron-linux.yml`, `electron.yml` |

- [ ] **Step 2: Run** `npx vitest run --maxWorkers=2 packages/packager`. Expected: fail, modules missing.
- [ ] **Step 3: Implement.** Read the app's `electron-builder.yml`, override only `publish`, artifact names, `directories.output` and `extraMetadata.version`, write the result to a temporary config, and run the app's own `electron-builder --prepackaged <dir> --publish never`. `--engine electron` skips `assemble` and lets electron-builder pack normally. `wrap` fails if the host needs glibc above 2.35.
- [ ] **Step 4: Write `build-host-linux.sh`:** a release build in a podman `ubuntu:22.04` container with a cached target volume, collecting into `target/host-linux/` the binary and any `ldd` library outside a listed base set (glibc, libstdc++, X11, xcb, Wayland, xkbcommon, fontconfig, freetype, Vulkan). In CI the same script runs directly on `ubuntu-22.04`.
- [ ] **Step 5: Check it for real:** build the host, pack HML's pinned `karui` commit, and run the AppImage in headless cage with a temporary home. Expected: the game grid draws, `~/.config/hml` is created and `~/.config/HML` is not. Run it also in `ubuntu:22.04` with `--headless --exit-after-first-screen`. Expected: exit 0.
- [ ] **Step 6: Run** the vitest suite and `cargo test -p karui-host --test headless_hml`. Expected: pass.
- [ ] **Step 7: Commit** `packager: KarUI apps as AppImages through electron-builder`.

### Task 7: The old and new app never overlap

**Files:**
- Create: `crates/karui-host/src/handoff.rs`, `crates/karui-host/tests/handoff.rs`, `crates/karui-electron/js/electron/updater_spawn.js`, `tests/electron/instance/electron-running.{js,out}`
- Modify: `crates/karui-host/src/main.rs`, `crates/karui-electron/src/ops/single_instance.rs`, `js/electron/setup.js`

**Interfaces:**
- Produces:

```rust
pub enum Handoff { Clear, StillRunning { pid: u32 } }
pub fn electron_holder(user_data: &Path) -> Option<u32>; // live pid from the SingletonLock symlink "<host>-<pid>"
pub fn wait_for_old_app(user_data: &Path, limit: Duration) -> Handoff;
```

- [ ] **Step 1: Write the failing tests** in `tests/handoff.rs`:

```rust
#[test] fn a_live_electron_lock_is_waited_for()        // a child holds the pid; Clear only after it exits
#[test] fn a_stale_lock_does_not_wait()                // dead pid, or another host name: Clear in under 100 ms
#[test] fn the_limit_ends_in_still_running()
#[test] fn an_updated_launch_runs_no_app_code_before_the_old_app_exits() // fixture main.js writes a file; it's newer than the exit
#[test] fn a_new_app_started_by_karui_waits_for_karui_to_exit()          // spawn with APPIMAGE_SILENT_INSTALL=true
#[test] fn a_link_or_cli_run_during_an_update_runs_no_second_app()       // one main.js run in total, for nxm:// and for --cli
```
  And `electron-running.js`: with a live `SingletonLock`, `app.requestSingleInstanceLock()` returns `false`.

- [ ] **Step 2: Run** `cargo test -p karui-host --test handoff`. Expected: compile failure.
- [ ] **Step 3: Implement.**
  - **New side:** on a packaged Linux launch with `APPIMAGE_SILENT_INSTALL=true`, wait up to 30 s before starting the main process, then remove that variable so child processes don't inherit it. On `StillRunning`, show "HML is still closing. Close it and start HML again." and exit 4 without running the app.
  - **Old side:** `updater_spawn.js` wraps `child_process.spawn` for one case only: Linux, `env.APPIMAGE_SILENT_INSTALL === 'true'`, no `APPIMAGE_EXIT_AFTER_INSTALL`. It starts the file through `/bin/sh`, which polls `kill -0 <our pid>` for up to 30 s, then `exec`s it. The path is passed as an argument, never inside the script text.
  - **Ordinary second launch:** `instance_lock` treats a live Electron holder as "another instance has it".
- [ ] **Step 4: Run** the tests, plus `electron_suite instance`. Expected: pass.
- [ ] **Step 5: Commit** `host: an updated app waits for the old one to exit`.

### Task 8: HML on both engines

**Repo:** a new worktree of `~/Documents/GitHub/hml` on branch `karui`. Commit there; don't push.

**Files:**
- Create: `src/main/linuxEntries.ts`, `tests/main/linuxEntries.test.ts`
- Modify: `src/main/index.ts` (the `nxmHandler` area, the Nexus pages wiring and app start), the tests beside the Nexus pages code
- Leave `HML_SHA` in `ci.yml` as it is until Task 13 pushes HML's branch; local runs stage the new commit with `--ref`

**Interfaces:**
- Produces:

```ts
export interface LinuxEntryDeps { home: string; appImage: string; exists(p: string): Promise<boolean> }
/** Rewrites HML's own nxm entry and `hml` command when the file they start is gone. */
export function repairLinuxEntries(d: LinuxEntryDeps): Promise<{ nxm: boolean; shim: boolean }>
export function isKarui(versions: NodeJS.ProcessVersions): boolean   // versions.karui is set
```

- [ ] **Step 1: Write the failing tests:**

```ts
it('rewrites both entries when their AppImage is gone')          // equal linuxDesktopEntry(new) and shimContents(new)
it('leaves entries alone while their AppImage still exists')
it("leaves a file HML didn't write alone")                       // no "# HML command line" line, or another Name=
it('creates nothing when there are no entries')
it("reads back a path with spaces, quotes, $, % and é")
it('opens Nexus pages in the browser on KarUI')                  // openExternal called; no BrowserWindow
it('keeps the Nexus window on Electron')
```

- [ ] **Step 2: Run** `npx vitest run --maxWorkers=2 tests/main/linuxEntries.test.ts`. Expected: fail, module missing.
- [ ] **Step 3: Implement.** Call `repairLinuxEntries` once at start when `process.platform === 'linux' && app.isPackaged && process.env.APPIMAGE`, after the single-instance lock is held. A failure is a warning, never fatal.
- [ ] **Step 4: Run** `npm run typecheck && npm run lint && npm test` in HML. Expected: pass. Then stage that commit and run KarUI's `headless_hml`, `hml_interact` and `hml_handcheck` with `KARUI_REQUIRE_STAGE=1`. Expected: pass. This also proves §5.8's "both engines from one tree"; confirm `git grep 'after:' -- src/renderer` in HML prints nothing.
- [ ] **Step 5: Commit** in HML: `Repair moved AppImage entries; open Nexus pages in the browser on KarUI`.

### Task 9: Offering the Electron version

**Files:**
- Create: `crates/karui-rescue/{Cargo.toml,src/lib.rs,src/marker.rs,src/feed.rs,src/install.rs,src/dialog.rs,src/main.rs}`, `crates/karui-rescue/tests/{rescue,launcher}.rs`
- Modify: `crates/karui-host/src/{main,launch}.rs`, `packages/packager/src/assemble.mjs`, `scripts/build-host-linux.sh`

**Interfaces:**
- Produces:

```rust
pub struct Marker { /* <cache>/karui/<app name>/launch.json */ }
impl Marker {
    pub fn begin(app: &str) -> (Marker, u32); // failed launches before this one; records this one
    pub fn drew(&self);                       // back to 0
    pub fn left_cleanly(&self);               // restores the count begin() saw
}
pub enum Reason { NoGpu(String), KeepsFailing, CannotLoad(String) }
pub enum Choice { InstallElectron, TryAgain, Quit, NoDialog }
pub fn offer(reason: &Reason) -> Choice;
pub struct Release { pub version: String, pub url: String, pub sha512: String }
pub fn electron_release(app_update_yml: &str) -> anyhow::Result<Release>; // reads the `electron` channel
pub fn install(r: &Release, target: &Target) -> anyhow::Result<()>;       // Target::AppImage(path) | Target::Nsis
```
  The binary `karui-rescue`: as `hml` on Linux (static musl) it launches `hml-host`; as `--rescue <reason>` on both platforms it runs the offer. The host dir now holds `karui-rescue(.exe)`; `assemble` places Linux `hml` (launcher) and `hml-host` (host), Windows `hml.exe` (host) and `hml-rescue.exe`.

- [ ] **Step 1: Write the failing tests:**

```rust
// marker
#[test] fn two_launches_that_never_draw_offer_on_the_third()
#[test] fn a_drawn_frame_resets_the_count()
#[test] fn a_second_instance_or_cli_run_changes_nothing()      // begin + left_cleanly keeps the old count
#[test] fn an_unreadable_marker_counts_as_zero()
// rescue: local feed, a script as the "Electron" AppImage, KARUI_RESCUE_ANSWER instead of a dialog
#[test] fn accepting_replaces_the_appimage_and_starts_it()     // file name kept, mode 0755
#[test] fn a_wrong_checksum_leaves_the_installed_file_untouched()
#[test] fn an_html_answer_is_refused()
#[test] fn a_dropped_download_leaves_the_installed_file_untouched()
#[test] fn a_read_only_folder_fails_with_the_release_address()
#[test] fn a_path_with_spaces_and_quotes_works()
// launcher
#[test] fn a_host_that_cannot_load_gets_the_offer_on_the_first_launch() // stub printing "GLIBC_2.99 not found"
#[test] fn arguments_stdio_and_exit_code_pass_through()        // needed by `hml --cli`
```

- [ ] **Step 2: Run** `cargo test -p karui-rescue`. Expected: compile failure.
- [ ] **Step 3: Implement.**
  - **Launcher:** runs `hml-host --probe` (prints `ok`, exits 0 before touching JS or the GPU) only when this version has no recorded success, then `exec`s `hml-host` with `KARUI_LAUNCHER` set to its own path. The extra cost on later launches must stay under 5 ms.
  - **Dialog:** Windows uses `TaskDialogIndirect`. Linux tries `kdialog`, then `zenity`, then `xmessage`; with none, it prints the message, opens the release page with `xdg-open`, and returns `NoDialog`.
  - **Copy:** title "HML can't start"; text "HML's new version couldn't start on this computer: <reason>. You can install the Electron version instead. Your mods and settings are kept."; buttons "Install the Electron version", "Quit" and, for `KeepsFailing`, "Try again". The app name comes from the manifest.
  - **Install:** download beside the target, check SHA-512, sync, then rename over it. A full or read-only disk fails before the rename. Windows also requires `WinVerifyTrust` to report valid (never logging the signer), then runs the installer with `--updated --force-run` and exits.
  - **Host:** packaged launches only. `exit_no_gpu` runs the rescue binary after `retry_unpinned`. `drew()` is called from the same second-next-frame point as `clear_failed_marker_after_first_frame`. Unpackaged launches keep the message and exit code 3.
- [ ] **Step 4: Run** `cargo test -p karui-rescue` and `cargo test -p karui-host --test no_gpu --test smoke --test packaged`. Expected: pass.
- [ ] **Step 5: Check it for real** in cage: a packed AppImage with no Vulkan driver and `KARUI_RESCUE_ANSWER=quit`. Expected: the offer's text on stderr, exit 3.
- [ ] **Step 6: Commit** `rescue: offer the Electron version when KarUI can't start`.

### Task 10: Channels and the release workflow

**Files:**
- Create: `packages/packager/src/release.mjs`, `packages/packager/test/release.test.mjs`
- Create (HML `karui` branch): `karui.json`, `scripts/fetch-karui.mjs`, `tests/scripts/fetch-karui.test.ts`
- Modify (HML `karui` branch): `.github/workflows/release.yml`, `docs/RELEASING.md`

**Interfaces:**
- Consumes: `karui-pack` (Task 6).
- Produces:

```jsonc
// karui.json: the engine pin and the one setting of spec §5.6
{ "version": "0.4.0", "sha256": { "linux": "…", "win": "…" },
  "defaultEngine": "electron", "karuiChannelEngine": "karui" }
```
```js
planRelease({ defaultEngine, karuiChannelEngine, platform })
// → [{ channel: 'latest', engine }, { channel: 'karui', engine }, { channel: 'electron', engine: 'electron' }]
```

- [ ] **Step 1: Write the failing tests:** `planRelease` for beta (`electron`/`karui`), after the switch (`karui`/`karui`) and moving everybody back (`electron`/`electron`); an unknown engine throws; `fetch-karui` refuses a file whose SHA-256 differs from the pin and deletes it.
- [ ] **Step 2: Run** both suites. Expected: fail, modules missing.
- [ ] **Step 3: Implement.** The Linux and Windows jobs run `karui-pack` once per planned entry and upload every artifact and update file to the draft. The macOS job is unchanged. The publish job first checks that the draft has all three update files for each platform. `RELEASING.md` explains the two settings and the way-back steps. The workflow stays tag-triggered; nothing here tags.
- [ ] **Step 4: Run** both suites again and `actionlint` on the workflow. Expected: pass, no findings.
- [ ] **Step 5: Commit** in both repos: `Release both engines on their own channels`.

### Task 11: The Linux update chain, end to end

**Files:**
- Create: `scripts/update-chain/{linux.mjs,lib.mjs,hook.cjs,seed-profile.mjs}`, `docs/results/m4.md`
- Modify: `.github/workflows/ci.yml` (job `update-chain-linux`)

**Interfaces:**
- Consumes: Tasks 2 and 4-10.
- Produces: `node scripts/update-chain/linux.mjs [--only <case>]`, which prints one `ok`/`FAIL` line per case and exits non-zero on any failure. `lib.mjs` exports `serveFeed(dir)`, `isolatedSession()`, `startApp(file, env)`, `snapshot(home)` and `waitFor(fn, ms)`, which Task 12 reuses.

- [ ] **Step 1: Prepare the builds:** HML's published 1.12.3 AppImage (download once, check its SHA-512 against `latest-linux.yml`), and KarUI and Electron builds of the `karui` branch at 1.90.0 and 1.90.1 on each channel. The published one is unpacked and repacked with only `app-update.yml` pointing at the local feed and `hook.cjs` loaded before HML's main script. `hook.cjs` lets the test call `quitAndInstall()`, `app.quit()` and `safeStorage` through a Unix socket; it is never part of a normal package.
- [ ] **Step 2: Write the cases,** each on a fresh isolated session seeded by `seed-profile.mjs` (settings, two games, three mods, and one test secret of each kind):

  | Case | Passes when |
  |---|---|
  | `restart-versioned` | Electron 1.12.3 → KarUI 1.90.0 → KarUI 1.90.1 by "Restart to update"; exactly one HML runs after each step |
  | `quit-custom-name` | the same by quitting; the file is still `hml.appimage` |
  | `overlap` | with the old app's exit delayed 5 s, the new one runs no app code before it exits, and `cli.sock` exists afterwards |
  | `entries` | the nxm entry and `hml` command start the new file; `hml --cli games` answers |
  | `data` | settings, profiles and mods are byte-identical; all secrets decrypt, on the KWallet and Secret Service fakes |
  | `locked-wallet` | nothing is written while locked; secrets read after unlocking |
  | `back-by-offer` | no Vulkan driver, two undrawn launches and a host that can't load each end in a running Electron HML, which then updates to 1.90.1 on `electron` |
  | `back-secret` | a secret written on KarUI decrypts on Electron |
  | `back-for-all` | default feed 1.90.1 is Electron: a default KarUI 1.90.0 moves back; one on `karui` stays |
  | `bad-download` | a corrupted update, a full disk (small tmpfs) and a read-only folder each leave a working install |
  | `nxm` | Register, then an `nxm://` link reaches HML when closed and when running |

- [ ] **Step 3: Run** `nice -n 19 node scripts/update-chain/linux.mjs`. Expected: 11 `ok` lines. Fix failures in the task that owns the code, adding a test there first.
- [ ] **Step 4: Record** the output and versions in `docs/results/m4.md`.
- [ ] **Step 5: Commit** `test: the Linux update chain, Electron to KarUI and back`.

### Task 12: The Windows package

**Files:**
- Create: `packages/packager/src/{brand-win.mjs,sign-win.mjs}`, `packages/packager/test/brand-win.test.mjs`, `scripts/update-chain/windows.mjs`
- Modify: `packages/packager/src/wrap.mjs`, `.cargo/config.toml` (`+crt-static` for `x86_64-pc-windows-msvc`), `crates/karui-host/build.rs` (create, only if the static CRT needs a manifest)

**Interfaces:**
- Consumes: Tasks 3, 6, 9, 10 and `lib.mjs`.
- Produces: `brandExe({ exe, icon, version, productName })`; `signFiles(files, azureSignOptions)`, which throws unless every file's status is `Valid`.

- [ ] **Step 1: Write the failing tests:** after `brandExe` on a stub, its icon group and `ProductName`/`FileVersion` read back as `HML` and the given version; `signFiles` throws with only the file name and status when a file is unsigned; `CompanyName` is `darkharasho`.
- [ ] **Step 2: Implement.** Use the `rcedit` copy electron-builder already downloads, before signing. Sign `hml.exe` and `hml-rescue.exe` through the same Azure module electron-builder uses. If static CRT breaks the SpiderMonkey build, ship the CRT DLLs beside `hml.exe` instead and note it in the packager README.
- [ ] **Step 3: Write `windows.mjs`** with Task 11's cases that apply (`restart`, `quit`, `data`, `back-by-offer`, `back-for-all`, `bad-download`) plus `install-shape`: same install folder and uninstall key as 1.12.3, one uninstall entry, working shortcuts, and no `*.pak`, `ffmpeg.dll` or `app.asar` left. It edits the installed `app-update.yml` to use the local feed and refuses to run unless `KARUI_DISPOSABLE_WINDOWS=1`, because it installs apps and writes the registry.
- [ ] **Step 4: Run** the vitest suite here, and on Titan the unsigned pack plus a launch from the unpacked folder with separate `APPDATA` and `LOCALAPPDATA`. Expected: pass, and the game grid draws. Don't install anything on Titan.
- [ ] **Step 5: Commit** `packager: Windows installers, branded and signed`.

### Task 13: Signed Windows builds and the Windows chain in CI

**Stop first and ask the owner** for an OK to push this branch to `darkharasho/karui` and the `karui` branch to `darkharasho/hml`. Before pushing, grep both ranges for the owner's real name.

**Files:**
- Create (HML `karui` branch): `.github/workflows/karui-test-build.yml`
- Modify: `.github/workflows/ci.yml` (upload host artifacts from `ubuntu-22.04` and `windows-latest`; re-pin `HML_SHA` to the pushed `karui` commit)

- [ ] **Step 1: Write the workflow:** `on: push: branches: [karui]`, `permissions: contents: read`. It takes the host from the pinned KarUI CI run (checked by SHA-256), builds signed packages with `karui-pack --sign`, prints `<file>: <status>` only, fails unless `hml.exe`, `hml-rescue.exe` and every installer are `Valid`, then runs `windows.mjs` with `KARUI_DISPOSABLE_WINDOWS=1`. It uploads no release and has no `contents: write`.
- [ ] **Step 2: Push after the OK** and watch both runs. Expected: green, with every `windows.mjs` case `ok`.
- [ ] **Step 3: Check the logs** for the signer's name before linking them anywhere. If it appears, delete the run and fix the step that printed it.
- [ ] **Step 4: Record** the results in `docs/results/m4.md` and commit `ci: signed test builds and the Windows update chain`.

### Task 14: A reloaded page keeps its first requests

**Files:**
- Modify: `crates/karui-host/src/view.rs` (the reset near line 688, `node_focus`, `batch_applied`)
- Test: `crates/karui-host/tests/view.rs`

- [ ] **Step 1: Write the failing test** `a_reloaded_pages_first_commit_keeps_its_focus_scroll_and_dialog`: reload a page whose first commit calls `focus()`, sets `scrollTop = 40` and opens a `<dialog>`; after the first frame, the input has focus, the offset is 40 and the dialog is open. Also assert the old page's scroll offset is gone from a reused node id.
- [ ] **Step 2: Run** `cargo test -p karui-host --test view a_reloaded_pages`. Expected: FAIL, nothing focused.
- [ ] **Step 3: Implement** `fn enter_page(&mut self, install: Option<u64>)` holding the existing reset, called from `node_focus` and `batch_applied` before they apply anything, and from render as a fallback.
- [ ] **Step 4: Run** `cargo test -p karui-host --test view --test events --test hml_interact`. Expected: pass.
- [ ] **Step 5: Commit** `view: a reloaded page keeps what its first commit asked for`.

### Task 15: Measurements and results

**Files:**
- Modify: `docs/results/m4.md`, `docs/notes/known-gaps.md`, the parent spec's §5.9 (localStorage and safeStorage changes), `README.md`

- [ ] **Step 1: Bench** the packaged Linux app from its unpacked folder with `karui-bench`, the same settings and machine as `docs/results/m3.md`, 6 runs, beside a fresh run of M3's build (`5aa5aa8`). Expected: scroll, typing, launch and memory medians inside the two builds' run-to-run spread. If not, find the cause before going on; the launcher and probe are the first suspects.
- [ ] **Step 2: Write up** the spec's nine proof items, each with its evidence or an honest "not met", and a "Carried to M5" list.
- [ ] **Step 3: Run everything:** `cargo test --release --workspace`, `npx vitest run --maxWorkers=2`, `node scripts/update-chain/linux.mjs`, and HML's `npm test`. Expected: all pass.
- [ ] **Step 4: Trim** build output: `nice -n 19 python3 -I ~/.claude/scripts/cargo-trim.py <this repo>`.
- [ ] **Step 5: Commit** `docs: M4 results`.
