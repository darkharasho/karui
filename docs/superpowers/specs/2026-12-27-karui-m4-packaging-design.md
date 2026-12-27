# KarUI M4: packaging, updates, data carry-over and a way back

Date: 2026-12-27. Status: draft, waiting for the owner's approval.
Parent spec: [2026-12-20-karui-design.md](2026-12-20-karui-design.md) (§5.9 packaging, §7 milestones).
Inputs: [docs/results/m3.md](../../results/m3.md) ("Carried to M4"), HML `main` at 1.12.3 (`634a969`)
and its `karui` branch.

## 1. Intent

KarUI exists so HML and later apps use less memory than on Electron. M1 to M3 made HML run on it.
M4 makes that something users can receive: an installed Electron HML updates itself into a KarUI HML,
keeps the user's data, keeps updating afterwards, and can go back to Electron.

M4 builds and proves this without releasing it. Shipping to HML's users is M5, after the parity gate.

## 2. Goals

1. KarUI HML installers for Windows (NSIS, signed) and Linux (AppImage), with the names, app id and
   update files HML has today.
2. An installed Electron HML updates in place to KarUI HML through its normal updater, and KarUI HML
   updates to a later KarUI HML the same way.
3. Settings, profiles, mods and saved secrets survive the update, and survive going back.
4. A user whose KarUI can't start is offered the Electron build. The owner can also move everybody
   back with one release.
5. HML's "Register nxm://" button works from an installed KarUI HML.
6. The small carried items in §5.8.

**Non-goals:** releasing to users (M5); macOS on KarUI; deb, rpm or Flatpak; arm64; asar support;
preload isolation; importing `localStorage` (§4); the M3 "deferred minors", except where they stop
KarUI from starting.

**Failure even if it works:** a user loses a secret or a setting; a user who went back to Electron is
silently moved to KarUI again; a broken KarUI leaves a user with no working HML and no offer of one.

## 3. Approaches

- **A. Reuse electron-builder (chosen by the owner, 2026-12-27).** KarUI builds the app folder and
  `electron-builder --prepackaged` wraps it. The installer, app id, uninstall entry, AppImage and
  `latest*.yml` come from the tool that made today's releases, so updating in place carries the least
  risk. Cost: a build-time dependency.
- **B. Our own packager.** No dependency, but it must match electron-builder's install, update and
  uninstall behaviour exactly, and a mistake breaks existing installs.

## 4. Decisions

The owner chose approach A. These were proposed to the owner and are **Claude's calls**, open to change:

- **macOS stays on Electron.** Every HML release carries KarUI for Windows and Linux and Electron for
  macOS, so one HML source tree must build on both engines.
- **Failure offers Electron** (§5.6), on top of the fleet-wide way back.
- **`localStorage` isn't imported.** This changes §5.9 of the parent spec. HML stores only a remembered
  accent colour per game there and works it out again when the game is opened. The old files are left
  in place.

Also Claude's calls, made while writing this:

- `safeStorage` moves from M5 to M4, because the update would otherwise lose secrets (§5.4).
- Going back uses a separate `electron` update channel (§5.6).
- App files ship as a plain folder, not an asar.
- HML's work stays on HML's `karui` branch. Nothing merges to HML `main` in M4.

## 5. Design

### 5.1 The packaged app
Layout, on both platforms:

    hml(.exe)                       the KarUI host, renamed
    <libraries the host needs>
    resources/
      app/                          package.json, out/ (KarUI renderer), production node_modules
      ecosystem-snapshot.json       from HML's extraResources
      app-update.yml                update feed config

- With no `--app-dir`, the host looks for `resources/app/package.json` beside its real executable and
  runs it. That is a **packaged** launch: `app.isPackaged` is true, `process.resourcesPath` is
  `resources/`, `process.execPath` is the executable, and `process.argv` is `[exe, ...args]` with no app
  folder in it, as in packaged Electron. An explicit `--app-dir` keeps today's behaviour.
- Launch arguments Chromium would consume, such as `--no-sandbox` (electron-builder's AppImage entry
  passes it, and so do existing desktop entries), must not stop the launch.
- `package.json` keeps `"name": "hml"` and must not gain a `productName`. KarUI names the data folder
  `productName`, else `name`, and installed HML's folder is `hml`. On Linux, `HML` would be a different,
  empty folder.
- The bundled 7-Zip binary must be present and executable (HML loads it through `7zip-bin`).

### 5.2 The packager
A command in this repo takes an app checkout, a KarUI host build and an output folder. It builds the
app (today's `stage-hml.mjs` logic, made reusable), assembles §5.1, then runs electron-builder with
`--prepackaged` and the app's own `electron-builder.yml`.

`--prepackaged` skips electron-builder's packing step, and with it the step that sets the executable's
icon and version details and signs it. The packager must do both for `hml.exe` before wrapping.
electron-builder still signs the installer.

HML's release workflow needs a KarUI host binary. HML pins an exact KarUI version and checks its
SHA-256. In M4 the binary comes from this repo's CI artifacts. For M5 it comes from a KarUI GitHub
release, which needs the owner's OK to publish.

### 5.3 Updates
HML keeps using `electron-updater` 6.8.x unmodified. KarUI provides what it touches:

- `net.request` and `session.fromPartition` as its HTTP executor uses them: redirects, headers,
  streaming, cancellation and range requests (differential downloads);
- `app.whenReady`, `getVersion`, `getName`, `isPackaged`, `getPath`, `quit`, `relaunch` and `quit` events;
- an `autoUpdater` object that can emit `before-quit-for-update`;
- the Node modules it loads, including child processes that outlive the app.

A failed or interrupted download leaves the installed app working. Differential download may fall back
to a full one. Windows updates keep the publisher check that is on today.

### 5.4 Saved secrets
HML encrypts its GitHub token, Nexus sign-in and shared-sync owner keys with `safeStorage`, which KarUI
stubs as unavailable. On the stub these read as missing, and HML has no way to recover an owner key.
KarUI implements `safeStorage` in the format of the Electron version HML ships (44), both ways: KarUI
reads what Electron wrote and Electron reads what KarUI wrote.

- **Windows:** the AES-256-GCM key in `Local State` (`os_crypt.encrypted_key`), protected with DPAPI.
  Other fields in that file are preserved.
- **Linux:** the key in KWallet or the Secret Service, chosen the way Chromium chooses. Values carry the
  `v11` prefix; `v10` is Chromium's fixed-password form and is reported as `basic_text`. The entry's
  exact name and folder must be taken from Electron 44's real behaviour, not assumed: the owner's KDE
  wallet has no entry named after HML, only a shared `Chromium Safe Storage`.
- **Never create a key unless the store clearly says there is none.** A locked wallet, a refused prompt
  or an error means "unavailable" for that run. An existing entry is never overwritten, since other apps
  may share it.
- No plaintext, key or token reaches logs, errors or test output.

### 5.5 Installing over Electron
- **Windows:** same app id, so the same install folder and uninstall entry. The desktop and Start menu
  shortcuts and a taskbar pin keep working. No Electron files are left behind.
- **Linux:** electron-updater replaces the AppImage at `$APPIMAGE` and keeps a custom file name.
- The single-instance locks of the two engines differ. The updater runs after the old app has quit, so
  this matters only if a user starts a second copy by hand; that is accepted.
- **nxm links:** HML's Register button works from the installed app. A registration made by Electron HML
  still opens the KarUI one, because the executable path is the same. On Linux the desktop entry points
  at `$APPIMAGE`. On a packaged launch, KarUI's default registration writes no `--app-dir`.

### 5.6 The way back
- **The Electron channel.** Every release also carries Electron builds for Windows and Linux, published
  on an `electron` update channel (`electron.yml`, `electron-linux.yml`) under distinct file names.
  Their `app-update.yml` names that channel, so someone who goes back keeps getting HML updates on
  Electron and isn't moved to KarUI again. Installing the normal download returns them to KarUI.
- **One user, automatically offered.** When the host can't start a GPU, it shows a native dialog: what
  happened, "Install the Electron version" and "Quit". The same offer appears when the previous two
  launches never drew a first frame, which covers crashes; that dialog also has "Try again". Accepting
  downloads the Electron build of the installed version, checks its SHA-512 from the channel file and,
  on Windows, that its signature is `Valid`, then installs it over KarUI and starts it. This code can't
  depend on HML's JavaScript or on the GPU. If there is no way to show a dialog, or the download fails,
  the message gives the release page's address.
- **Everybody.** The release workflow has one setting for which engine the default channel gets. The
  owner bumps the version, sets it to Electron and tags. No code revert is needed.

### 5.7 Signing
Windows uses Azure Artifact Signing as HML does today: account `darkharasho-signing`, profile
`public-trust`. `hml.exe` and the installer are both signed, and CI fails unless both report `Valid`.
Workflows print only that status, never the certificate's subject or publisher.

### 5.8 Carried items
- HML `main` has five `after:` rules in `GithubDialog.tsx` that the strict CSS compiler rejects. The
  `karui` branch already replaced that kind of markup. Bring `main` 1.12.3 into `karui` and make both
  engines build and pass HML's tests from that one tree.
- The reset in `crates/karui-host/src/view.rs` for a reloaded page runs at the next render, so it wipes
  focus, scroll and dialog requests made in the new page's first commit. Reset when the view first learns
  of the new page, with a test that fails today.

## 6. Proof

Feeds in tests are local or throwaway. No test touches HML's real releases.

1. **Linux update chain:** a real Electron 1.12.3 AppImage, a KarUI build, then a later KarUI build, each
   step through the app's own updater, on a private display, D-Bus session and home folder.
2. **Windows update chain:** the same with NSIS, on a CI runner or Titan. Checks the install folder,
   uninstall entry, shortcuts and leftover files.
3. **Data:** before and after each chain, settings, profiles and mods are identical and a test secret of
   each kind decrypts. Repeat for going back to Electron, including a secret written by KarUI. Linux
   covers KWallet and the Secret Service.
4. **Locked or refusing wallet:** nothing is overwritten, and the secret reads again once it's unlocked.
5. **Way back:** no GPU, and two launches that never draw, each show the offer; accepting ends in a
   running Electron HML that then updates on its own channel and stays there. A corrupted download is
   refused and KarUI stays installed.
6. **Default engine switch:** a feed whose newest version is Electron moves a KarUI install back.
7. **nxm:** Register, then open a link, with HML closed and running. Linux uses a private home folder;
   Windows registry checks run only on a disposable CI runner.
8. **Signing:** a manual CI run produces an installer with both signatures `Valid` and publishes nothing.
9. The M3 speed, memory and launch numbers, measured on the packaged Linux app, don't get worse than
   M3's by more than run-to-run noise.

M4 is done when all nine pass and the results are in `docs/results/m4.md`.

## 7. Constraints

- No push, merge to `main`, tag, release or publishing without the owner's OK. Goals that need GitHub
  CI (Windows, signing) therefore wait on an OK to push a branch.
- The owner's real name appears nowhere public. Use `darkharasho`.
- Tests never touch the owner's real HML data, wallet, `mimeapps.list`, applications folder or registry,
  and never use DevTools port 9333.
- GUI tests run on a private display and D-Bus, and kill only the processes they started.

## 8. Left to the builder

The packager's name and language; how the host is structured to find its app; how the failure dialog is
drawn on each platform, provided it needs no GPU; where the launch-attempt marker lives, provided it is
cleared by the first frame and isn't tripped by a second instance handing over; which tool sets the
Windows icon and signs `hml.exe`; and the order of work. `safeStorage` and the update chain are the
riskiest parts, so they should be proven first.
