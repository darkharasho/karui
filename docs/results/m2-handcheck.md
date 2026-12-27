# M2 hand-check sheet

**M3 automated these checks.** Each row maps to a test in [m3.md](m3.md#hand-checks-now-automated).

How to run KarUI-HML for the M2 hand checks. Record results in the table in [m2.md](m2.md#hand-checks).

Every run uses a **throwaway HML profile**, so your real HML data is never touched. It is seeded
from the interaction-test fixture and contains:

- the 369-game grid;
- a Lethal Company profile "Default" with one mod (TableMod), its BepInEx config file and a
  150-line log;
- a zip to drop, at `<profile dir>/drop/DropMod.zip`.

Steam points at an empty folder, so **Launch won't really start a game**, and that keeps your real
game folders untouched. If you want a real launch, set the Steam folder in Settings first. HML then
touches the real game install, as it always does.

Browse uses the real network. The cached Thunderstore list for Lethal Company holds only TableMod
until you press Refresh in Browse.

## (a) Linux desktop (your own session)

```bash
cd ~/Documents/GitHub/karui-m2
source ~/.cache/rustron-libs/env.sh
nice -n 19 taskset -c 0-3 cargo build --release -j 4 -p karui-host   # no-op if already built
cat target/stage/karui/stage.json   # expect "hmlCommit": "c6b247d..."
# Only if the stage is missing or stale:
#   node scripts/stage-hml.mjs --hml ~/Documents/GitHub/hml-karui --ref c6b247d

HC=$(mktemp -d /tmp/karui-handcheck.XXXX)
node crates/karui-host/tests/fixtures/hml-interact/prepare.mjs "$HC" target/stage/karui
XDG_CONFIG_HOME="$HC" XDG_CACHE_HOME="$HC/cache" target/release/karui --app-dir target/stage/karui
```

- The drag-drop test file is at `$HC/drop/DropMod.zip`. Drag it from your file manager onto the
  Lethal Company mod list.
- To start over, run the `HC=...` and `node ...` lines again (a fresh profile).
- Afterwards: `rm -rf /tmp/karui-handcheck.*`.

**Electron parity row.** Run the same HML commit on Electron, with its own throwaway profile:

```bash
HC2=$(mktemp -d /tmp/karui-handcheck.XXXX)
node crates/karui-host/tests/fixtures/hml-interact/prepare.mjs "$HC2" target/stage/electron
XDG_CONFIG_HOME="$HC2" XDG_CACHE_HOME="$HC2/cache" \
  ~/Documents/GitHub/hml-karui/node_modules/electron/dist/electron --ozone-platform=x11 target/stage/electron
```

(`--ozone-platform=x11` is needed because Electron 44 hangs on native Wayland on this machine.)
Check that a modal opens, that Ctrl+F focuses the search box, and that the GitHub dialog's radios
work.

## (b) Titan over RDP

Titan has no KarUI dev build. Use the bench workflow's build:

1. **From the desktop, refresh Titan's build.** Run
   `gh workflow run bench-gpu.yml --ref m2-renderer -R darkharasho/karui` and wait for it to go
   green (about 13 min).
   - Each run leaves a release `karui.exe` built from the branch head, plus the staged HML, in
     Titan's runner workspace, `C:\actions-runner\_work\karui\karui`.
   - Don't skip this: any build already in the workspace is older and lacks blur and relative
     README images.
   - The next workflow job on Titan wipes the workspace, so do the checks before dispatching
     anything else to Titan.
2. **On Titan, in PowerShell (RDP):**

   ```powershell
   cd C:\actions-runner\_work\karui\karui
   $hc = Join-Path $env:TEMP "karui-handcheck"; Remove-Item -Recurse -Force $hc -ErrorAction SilentlyContinue
   node crates\karui-host\tests\fixtures\hml-interact\prepare.mjs $hc target\stage\karui
   $env:APPDATA = $hc; $env:LOCALAPPDATA = "$hc\cache"
   .\target\release\karui.exe --app-dir target\stage\karui
   ```

   - The drop zip is at `$hc\drop\DropMod.zip`.
   - The `$env:` lines only affect this PowerShell window.
3. **Electron parity row on Titan (optional; Linux covers it):**

   ```powershell
   $hc2 = Join-Path $env:TEMP "karui-handcheck-e"; Remove-Item -Recurse -Force $hc2 -ErrorAction SilentlyContinue
   node crates\karui-host\tests\fixtures\hml-interact\prepare.mjs $hc2 target\stage\electron
   .\hml\node_modules\electron\dist\electron.exe --user-data-dir="$hc2\hml" target\stage\electron
   ```

Over RDP, Windows may render through the remote display adapter rather than the Radeon. Judge
correctness there, not smoothness. The bench numbers come from the real GPU.

## What to tick

| Area | Check | Linux | Windows |
|---|---|---|---|
| Shell and navigation | Game grid and search | | |
| Shell and navigation | Title bar: window buttons, drag, double-click to maximise | | |
| Shell and navigation | Profiles: create, rename, delete | | |
| Launching and mods | Launch bar (renders and responds; see the Steam note above) | | |
| Launching and mods | Mod list: toggles and menus | | |
| Launching and mods | Drag-drop install (`DropMod.zip` onto the mod list) | | |
| Browsing | Thunderstore browse and detail, including READMEs | | |
| Browsing | Nexus browse and detail | | |
| Browsing | GitHub browse and detail, including READMEs | | |
| Browsing | README images: a GitHub catalog README with relative image paths shows them, and its relative links open on GitHub | | |
| Blur | Modal backdrop blurs what is behind it | | |
| Blur | Game grid badges blur the cover behind them | | |
| Blur | Open a game: the sidebar header's cover is blurred | | |
| Tools | Config editor: structured and raw, Ctrl+S (TableMod's config) | | |
| Tools | Log viewer: follow, select and copy. HML's log text isn't selectable on Electron either, so "same as Electron" counts as a pass. Selection itself can be checked in READMEs, toasts and the share codes | | |
| Dialogs | Share and import | | |
| Dialogs | Settings, including the accent colour | | |
| Dialogs | Context menus: cut, copy, paste, copy selection | | |
| Dialogs | Keyboard-only use of dialogs (Tab between fields). **Expected FAIL** (no Tab navigation yet; M3) | | |
| Feedback | Toasts | | |
| Electron parity | Modal, Ctrl+F, GitHub dialog radios on Electron | | |

Things already known, so you don't need to report them:

- No Tab focus navigation.
- Log text isn't selectable on Electron either.
- Relative images in Thunderstore READMEs show as alt text.
- Letter spacing and text shadow aren't drawn.
- The blurred sidebar cover isn't scaled up, so it fades at the header's edges.
- Scrolling on Windows is slower than Electron.
- A pulsing badge or spinner keeps a CPU core busy.
