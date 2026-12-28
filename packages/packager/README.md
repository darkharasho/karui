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
- Nothing is ever published. `--platform win` and `--sign` are not built yet.

| Channel | Linux files |
|---|---|
| `latest` | `hml-<v>.AppImage`, `latest-linux.yml` |
| `karui` | `hml-karui-<v>.AppImage`, `karui-linux.yml` |
| `electron` | `hml-electron-<v>.AppImage`, `electron-linux.yml` |

An app needs an `electron-builder.yml`, an electron-vite build and, for KarUI, a renderer config in
this repo's `apps/<name>/vite.config.ts`. Its `package.json` must not have a `productName`, which
would move the user's data folder.

The tests that run electron-builder need `HML_DIR`, an HML checkout with its dependencies installed:

```
HML_DIR=~/src/hml npx vitest run --maxWorkers=2 packages/packager
```
