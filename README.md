# KarUI

**Electron's programming model, drawn natively.** *Karui* (軽い) means "light".

KarUI runs desktop apps written for Electron without a web browser inside. You keep the main process, the `electron` API, IPC, React and Tailwind. KarUI replaces Chromium: React renders native [GPUI](https://www.gpui.rs/) elements, drawn on the GPU.

![HML's game library running on KarUI](docs/results/img/karui-grid.png)

*[HML](https://github.com/darkharasho/hml), a mod manager and the first app on KarUI.*

## Status

Early, and built around one app. HML runs on KarUI on Windows and Linux, and can update itself from Electron to KarUI and back without losing settings, mods or logins. A beta of HML on KarUI is next.

The [releases](https://github.com/darkharasho/karui/releases) hold the built program that HML is packed with; there is nothing to install by itself. There is no macOS version.

## Against Electron

HML on both engines, on the same machine with the same data. Lower is better everywhere.

| | Windows: KarUI | Windows: Electron | Linux: KarUI | Linux: Electron |
| --- | --- | --- | --- | --- |
| Memory | **166 MB** | 353 MB | **144 MB** | 350 MB |
| Launch to first screen | 681 ms | 698 ms | 545 ms | 698 ms |
| Time per frame while scrolling | 16.7 ms | 16.7 ms | 16.0 ms | 16.1 ms |
| Typing a letter | 37 ms | **24 ms** | 33 ms | **26 ms** |
| Download | **25 MB** | 118 MB | **44 MB** | 133 MB |

Typing is still slower than on Electron. Launch was measured before packaging; a packaged HML opened about 70 ms later on Linux. The [speed and memory](docs/results/m3.md) and [packaging](docs/results/m4.md) results have the machines, the method and the rows that fell short.

## How it works

- **One process.** The main process and each window's page run on their own JavaScript threads, on SpiderMonkey. The window itself never waits for them.
- **React without a DOM.** A replacement for `react-dom` turns each React commit into one batch of changes to native elements.
- **Styles at build time.** A Vite plugin compiles Tailwind classes and a small part of CSS into native styles. In strict mode, anything it can't draw is a build error, not a surprise on screen.
- **Electron's API.** Windows, IPC, preload scripts, dialogs, deep links, `safeStorage` and more, tested against Electron 44.8.0. `electron-updater` runs unmodified.
- **A way back.** If KarUI can't start an app, a small separate program offers to install its Electron version.

## Is it for my app?

It isn't a drop-in replacement: an app's interface has to be adapted. For HML that took changes to 3.5% of its interface code when last measured, and the same code still runs on Electron.

It could fit an app that uses React and Tailwind and sticks to ordinary elements. It won't fit one that needs `<webview>`, `<canvas>`, WebRTC, the camera or arbitrary web pages. It also needs a working GPU, and Windows 10 version 1703 or later.

Read the [known gaps against Electron](docs/notes/known-gaps.md) before you try.

## Run it from source

You need Rust (the version is in `rust-toolchain.toml`), Node, and what SpiderMonkey and GPUI need to build; the notes at the top of [ci.yml](.github/workflows/ci.yml) and the package list in [build-host-linux.sh](scripts/build-host-linux.sh) name it. HML's KarUI version is on its `karui` branch.

```sh
git clone -b karui https://github.com/darkharasho/hml ../hml
(cd ../hml && npm ci)

npm ci
node scripts/stage-hml.mjs --hml ../hml
cargo build --release -p karui-host
target/release/karui --app-dir target/stage/karui
```

It uses HML's own data folder, so on Linux set `XDG_CONFIG_HOME` to an empty folder if you'd rather not try it on your real HML data. To make an installer or an AppImage, see [the packager](packages/packager/README.md).

## Where things are

| | |
| --- | --- |
| `crates/karui-host` | The program itself: windows, layout, drawing and input |
| `crates/karui-js` | Node-style JavaScript on SpiderMonkey |
| `crates/karui-electron` | Electron's main-process API |
| `crates/karui-renderer`, `crates/karui-tree` | A window's page, and its native elements |
| `crates/karui-rescue` | The way back to Electron |
| `packages/` | The `react-dom` replacement, the Vite plugin and the packager |
| `docs/` | [The design](docs/superpowers/specs/2026-12-20-karui-design.md), results and notes |

## Licence

[MIT](LICENSE). What KarUI is built from has its own licences, listed in the `THIRD-PARTY-LICENSES.txt` that every build carries.

Made by darkharasho with Claude.
