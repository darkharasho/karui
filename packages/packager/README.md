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
npm ci
scripts/build-host-linux.sh
node packages/packager/src/cli.mjs --app ~/src/hml --ref karui --host target/host-linux --out target/pack \
  --platform linux --channel karui --engine karui
```

- The checkout is only read; its `node_modules` must be installed. `--ref` packs a commit instead of
  the working tree.
- `--host` is what `scripts/build-host-linux.sh` makes: `karui`, `karui-rescue`, and `lib/`, with the
  libraries some desktops lack and their licences. On Windows `scripts/build-host-windows.ps1` makes it:
  `karui.exe`, `karui-rescue.exe` and the C++ runtime. `--engine electron` needs none.
- Either host has a `THIRD-PARTY-LICENSES.txt`, from `scripts/licences.mjs`: the licences of the libraries in
  KarUI's programs and in the page's runtime. It goes to the top of the packed app, and a host without it is
  refused. An Electron build has Electron's own files instead.
- `karui-rescue` offers the Electron version, from the `electron` channel, when KarUI can't start the
  app. On Linux it is the program the user starts (`hml`), and it starts the host (`hml-host`). On
  Windows the user starts the host (`hml.exe`), which starts `hml-rescue.exe` when it has to.
- `--channel` names the files and the update feed the installed app follows. Either engine can go on
  any channel.
- `--version` replaces the version in the app's `package.json`.
- `--feed` makes the app update from a plain web server instead of its configured feed, for tests.
- Nothing is ever published. An `--out` inside the checkout is refused.
- `--platform win` needs Windows, and `--sign` needs `--platform win`; see [Windows](#windows).

| Channel | Linux files | Windows files |
|---|---|---|
| `latest` | `hml-<v>.AppImage`, `latest-linux.yml` | `hml-<v>-setup.exe`, its `.blockmap`, `latest.yml` |
| `karui` | `hml-karui-<v>.AppImage`, `karui-linux.yml` | `hml-karui-<v>-setup.exe`, its `.blockmap`, `karui.yml` |
| `electron` | `hml-electron-<v>.AppImage`, `electron-linux.yml` | `hml-electron-<v>-setup.exe`, its `.blockmap`, `electron.yml` |

## Windows

- **The C++ runtime** (`msvcp140.dll`, `vcruntime140.dll`, `vcruntime140_1.dll`) is beside `hml.exe`,
  not linked into it: the prebuilt SpiderMonkey is compiled for the shared one, and the linker refuses
  the two together. `hml-rescue.exe` has its own linked in, so it runs when those files are the
  problem. `karui-pack` fails if either is not so, or if one of the DLLs needs another that isn't there.
- **Windows 10 version 1703 or later:** the host uses `icuuc.dll`, Windows' own ICU, which older versions
  don't have.
- **A running app:** `src/installer.nsh` replaces electron-builder's check in every installer and
  uninstaller, for both engines. It looks for any program that runs from the install folder, gives it
  30 seconds to close, ends it, and installs nothing if one is still there. Outside an update the user is
  asked first. An app's own `nsis.include`, or `build/installer.nsh`, is kept, but can't
  define `customCheckAppRunning`.
- **Signing:** `--sign` uses the account in electron-builder.yml's `win.azureSignOptions` and the
  credentials in `AZURE_TENANT_ID`, `AZURE_CLIENT_ID` and `AZURE_CLIENT_SECRET`. Every `.exe` is signed
  and then has to be `Valid` for Windows. `src/sign-win.mjs` does it, for electron-builder too, which
  can't pin the version of Microsoft's TrustedSigning module it installs. A new version goes in `MODULE_VERSION`.
- **The name on the certificate** goes into `app-update.yml`, where the updater needs it. It is
  `WIN_PUBLISHER_NAME`, or else `publisherName` in electron-builder.yml, and is taken out of
  everything that is printed. An unsigned build has none, so test builds can update to each other.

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

Which engine an install has follows from the file it was installed from, and it stays on that file's channel:

- **Everybody** is on `latest`. During the beta that is Electron: such an update has none of KarUI's files, and
  the app asks for none of the other channels'.
- **By hand**, an app is changed by installing its `karui` or `electron` file over the other. On Linux the user
  replaces the AppImage, as HML's README says under "Try the KarUI beta".

`scripts/update-chain` tests this with real builds:

- `stays-on-electron` is what everybody gets, on Linux and Windows.
- `by-hand` is on Linux only, and fails if that README has other steps than it takes. Changing by hand on Windows
  isn't tested.
- The Linux cases run in KarUI's CI. The Windows ones need a machine that is thrown away, and two of them signed
  packages, so they run in HML's signed test build: `.github/workflows/karui-test-build.yml` in HML's repository.

## The release archive

An app's release workflow gets the host and the packager as one file per platform, which its `karui.json`
pins by sha256. Nothing in it may run before that is checked.

```
node scripts/build-release-archive.mjs --host target/host-linux --platform linux --version 0.4.0 --out <dir>
```

It makes `karui-<version>-linux.tar.gz` (or `-win`) and prints its sha256. It is for the KarUI GitHub release
`v<version>`; the script publishes nothing.

CI makes both archives on every push, as the artifacts `karui-archive-linux` and `karui-archive-win` of its
run. To release them, start the `Release` workflow (`.github/workflows/release.yml`) from `main`, with the
run's number (the one in its address, as `ciRun` in HML's `karui.json`) and the version. It publishes exactly
those two files as `v<version>`, with their sha256 in the notes, and tags the run's commit. It refuses a run
that isn't a green push run of `ci.yml`, a commit that isn't on `main`, an archive of another version, and a
version that has a tag or a release already. A published version is never replaced.

- Start it with the run whose archive the app pins and tested: another run of the same commit can give other
  bytes. A re-run keeps the run's number and can make its archives anew, so don't re-run a pinned run, and
  compare the pinned sha256 with the artifact's file before you start.
- If it fails, its message says whether the version was published. A draft that it left has to be deleted
  before you start it again.

| In the archive | |
|---|---|
| `host/` | what `--host` had: `karui`, `karui-rescue` and `lib/`, or `karui.exe`, `karui-rescue.exe` and the C++ runtime's three DLLs; and `THIRD-PARTY-LICENSES.txt` |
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
