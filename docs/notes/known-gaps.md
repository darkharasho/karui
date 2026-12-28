# Known gaps against Electron

- **`Notification.close()` on Windows** emits `close`, but the toast stays on screen and in
  Action Center until Windows dismisses it. `tauri-winrt-notification` 0.8.1 hands out no toast
  object and sets no tag, so there is nothing to hide. Closing it needs the toast built with the
  `windows` crate.
- **No scrollbar, drawn or reserved (visible; out of M3's scope, for a later milestone).** A
  scrolling box in KarUI shows no scrollbar at all. HML styles `::-webkit-scrollbar` as 10 px wide,
  so Chromium draws one and narrows the box by 10 px while its content overflows; the style
  compiler ignores that rule, so KarUI's content is 10 px wider (the Settings dialog's body, the
  log list). Closing it needs a gutter reserved only on overflow, and the thumb drawn. The edges
  it moves are asserted by the `#[ignore]`d `*_scrollbar_gutter` tests in `tests/parity.rs`.
- **No letter spacing.** GPUI has none, so `tracking-tight` headings are about 6 px wider than in
  Chromium (`tests/parity.rs` allows 7 px there).
- **`net.request` drops `Authorization` on a redirect to another origin** (scheme, host or port),
  as the Fetch standard does. Deliberate: Electron 44.8.0 sends it on, to another port and to
  another host, with `redirect: 'follow'` and with `followRedirect()`. Everything else is as in
  Electron: `Cookie` is dropped on every redirect, and other headers the app set, such as
  `Private-Token`, are sent on. A server that needs `Authorization` after such a redirect has to be
  asked by the app itself.
- **`net.request` options that are ignored:** `useSessionCookies`, `credentials`, `origin`,
  `referrerPolicy`, `cache`, `priority`, `priorityIncremental` and `bypassCustomProtocolHandlers`.
  `session` and `partition` are checked but only choose the User-Agent: there are no cookies and no
  HTTP cache, and no remembered logins.
- **`net` has only `request`:** no `fetch`, `WebSocket`, `resolveHost` or `isOnline`. A request has
  no `chunkedEncoding` or upload progress (the body is kept in memory and sent whole when it ends).
  A response's `rawHeaders` have lower-case names.
- **`net.request` uses no proxy**, the system's included, so `login` is only emitted for a
  server's 401, and only for Basic.
- **`net.request` on the wire:** HTTP/1.1 only; `zstd` is not accepted; no `Sec-Fetch-*` headers;
  `Accept: */*` when the app sets none; and the default User-Agent is
  `<name>/<version> KarUI/<version> Electron/<version>`, not Chromium's.
- **`autoUpdater` is only an emitter,** for electron-updater: no `setFeedURL`, `checkForUpdates` or
  `quitAndInstall`.
- **`app.relaunch({ args })` of an unpackaged app** has to pass `--app-dir <dir>` among `args`.
  Electron takes the folder alone, as `process.argv.slice(1)` has it. A packaged app needs neither.
- **The Linux host needs the system's Vulkan loader,** `libvulkan.so.1`, to open a window; Electron
  ships its own. It isn't bundled: a desktop with a Vulkan driver has the loader, and a loader
  without a driver draws nothing. On Ubuntu 22.04, `mate-desktop-environment` and `sway` install
  neither.
- **The Linux host reads keyboard layouts with its own libxkbcommon** (`scripts/build-host-linux.sh`
  pins the version), not the system's. A keymap in a syntax newer than that version may not load
  until the pin is raised.
- **A second launch while the same app runs on Electron only quits.** `requestSingleInstanceLock()`
  returns `false`, but the running app gets no `second-instance`, so a link opened that way is lost.
- **Windows: Electron does not look for a running KarUI.** Started while the same app runs on KarUI,
  it opens the same data folder. On Linux KarUI has Chromium's lock too, so there Electron finds it
  and hands its arguments over. Its `additionalData` is in a form of V8's that KarUI can't read:
  `second-instance` gets `{}`.
- **Windows: an `hml` command or link can still start the old HML while an update replaces it.** The
  installer waits for whatever runs from the install folder, or ends it, once at its start and again
  just before the old files are moved away. A program started in the moments between that second
  look and the move can still run then, beside the updated HML. An update from the published 1.12.3 has only
  electron-builder's check the second time, as that is in 1.12.3's own uninstaller: it doesn't see
  a single process on Windows PowerShell 5.1.
- **Windows: an app of another user in the install folder stops an installer** that may not end it, as
  it should; but one that has ended and that some program still holds open looks the same, and stops it
  too, until that program lets go. "Retry" looks again.
- **Windows 10 before version 1703 can't start KarUI:** the host uses `icuuc.dll`, Windows' own ICU,
  which came with 1703. Windows itself says that the file is missing, and nothing offers the Electron
  version, as the host is what starts karui-rescue.
- **Offering the Electron version (karui-rescue) uses no proxy** and trusts only Mozilla's root
  certificates, which are built in. Behind a proxy that is required, or one that replaces
  certificates, the download fails and the user gets the release page's address instead.
- **It counts how launches end, not why.** A launch that a signal, a logout or a power cut ends
  before its first frame counts as failed. After two in a row the next one asks; "Try again" starts
  the app and the count over.
- **Its dialogs on Linux are kdialog's, zenity's or xmessage's.** With none of them the text is only
  on stderr, and the release page opens in the browser. Only zenity shows a progress bar; the others
  show a message with a Cancel button.
- **Only an AppImage, or an app from a Windows installer, can be replaced.** An unpacked Linux build
  gets the release page's address.
- **No `browser-window-created` event** on `app`. HML's `optimizer.watchWindowShortcuts`
  (`@electron-toolkit/utils`) is called from it, so it does nothing on KarUI.
- **The published Electron HML 1.12.3 can lose its AppImage when it updates to the first KarUI
  release:** if HML is on another disk than `~/.cache` and that disk has no room for the update,
  electron-updater deletes HML before the copy fails, and HML has to be downloaded again. Later versions
  look for room first. The check compares the file systems' device numbers, so two bind mounts of one
  file system look like one disk, though `mv` has to copy between them.
- **The published Electron HML 1.12.3 loses links and commands while it updates:** the update renames
  its AppImage, and its nxm entry and `hml` command name a file that is gone until the new HML has
  started, after an update on quit until HML is opened by hand. Later versions change them at once.
- **An HML opened after an `hml` command has the command's environment.** While a command runs without
  HML, a launched HML hands itself over to it, and the command starts HML when it is done. A command from
  SSH or cron has no display, so HML's window can't open. If the command runs on Electron and the launched
  HML on KarUI, it isn't told of the launch at all (see "A second launch" above).
