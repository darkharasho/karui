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

