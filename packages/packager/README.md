# @karui/packager

Packs an app as an installer that runs on KarUI, or on Electron, with the app's own electron-builder.
The app id, desktop entry, icons and update files are the ones its releases already have, so an
installed Electron build can update to it in place.

```
karui-pack --app <checkout> [--ref <commit>] --host <dir> --out <dir> --platform linux|win
           --channel latest|karui|electron --engine karui|electron [--version <x.y.z>] [--feed <url>] [--sign]
```

For example, HML on KarUI:

```
scripts/build-host-linux.sh
node packages/packager/src/cli.mjs --app ~/src/hml --ref karui --host target/host-linux --out target/pack \
  --platform linux --channel karui --engine karui
```

- The checkout is only read; its `node_modules` must be installed. `--ref` packs a commit instead of
  the working tree.
- `--host` is what `scripts/build-host-linux.sh` makes: `karui`, `karui-rescue`, and `lib/`, with the
  libraries some desktops lack and their licences. `--engine electron` needs none.
- `karui-rescue` offers the Electron version, from the `electron` channel, when KarUI can't start the
  app. On Linux it is the program the user starts (`hml`), and it starts the host (`hml-host`).
- `--channel` names the files and the update feed the installed app follows. Either engine can go on
  any channel.
- `--version` replaces the version in the app's `package.json`.
- `--feed` makes the app update from a plain web server instead of its configured feed, for tests.
- Nothing is ever published. An `--out` inside the checkout is refused. `--platform win` and `--sign` are not built yet.

| Channel | Linux files |
|---|---|
| `latest` | `hml-<v>.AppImage`, `latest-linux.yml` |
| `karui` | `hml-karui-<v>.AppImage`, `karui-linux.yml` |
| `electron` | `hml-electron-<v>.AppImage`, `electron-linux.yml` |

## A whole release

```
karui-release --app <checkout> --config <karui.json> --host <dir> --out <dir> --platform linux|win [--sign]
```

`karui-release` runs `karui-pack` once per channel, each into `<out>/<channel>`, and fails if two builds
have a file of the same name. The app's `karui.json` says which engine two of the channels get
(`planRelease` in `src/release.mjs`); `electron` always gets Electron.

| Stage | `defaultEngine` (`latest`) | `karuiChannelEngine` (`karui`) |
|---|---|---|
| Beta | `electron` | `karui` |
| After the switch | `karui` | `karui` |
| Everybody back | `electron` | `electron` |

Every file in `<out>` is meant for the release, `.blockmap` files included.

## The release archive

An app's release workflow gets the host and the packager as one file per platform, which its `karui.json`
pins by sha256. Nothing in it may run before that is checked.

```
node scripts/build-release-archive.mjs --host target/host-linux --platform linux --version 0.4.0 --out <dir>
```

It makes `karui-<version>-linux.tar.gz` (or `-win`) and prints its sha256. It is for the KarUI GitHub release
`v<version>`; the script publishes nothing.

| In the archive | |
|---|---|
| `host/` | what `--host` had: `karui`, `karui-rescue` and `lib/`, or `karui.exe` and `karui-rescue.exe` |
| `packages/packager/` | `src/cli.mjs` is `karui-pack`, `src/release-cli.mjs` is `karui-release`; HML's signature check imports `planRelease` from `src/release.mjs` |
| `packages/`, `apps/` | what a KarUI renderer build needs of this repo |
| `node_modules/`, `apps/hml/node_modules/` | their packages for that platform, from `package-lock.json` |

- It runs on Linux for both platforms, and takes the sources from the commit checked out.
- The same commit, host files and tools (npm, GNU tar, gzip) give the same bytes. Two host builds may differ,
  so pin the file that is uploaded and don't rebuild it.
- It holds no links, which Windows may not be allowed to unpack. `karui-pack` makes npm's links to `packages/`
  on its first run.
- It needs Node 22.18 or newer, which runs TypeScript files, and no `npm install`.

## The app

An app needs an `electron-builder.yml`, an electron-vite build and, for KarUI, a renderer config in
this repo's `apps/<name>/vite.config.ts`. Its `package.json` must not have a `productName`, which
would move the user's data folder.

The tests that run electron-builder need `HML_DIR`, an HML checkout with its dependencies installed:

```
HML_DIR=~/src/hml npx vitest run --maxWorkers=2 packages/packager
```
