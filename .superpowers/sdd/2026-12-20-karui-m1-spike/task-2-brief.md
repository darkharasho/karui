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

