# Known gaps against Electron

- **`Notification.close()` on Windows** emits `close`, but the toast stays on screen and in
  Action Center until Windows dismisses it. `tauri-winrt-notification` 0.8.1 hands out no toast
  object and sets no tag, so there is nothing to hide. Closing it needs the toast built with the
  `windows` crate.
- **Scrollbars** have no buttons at the ends, and `scrollbar-width`, `scrollbar-color` and `scrollbar-gutter` do nothing.
  In Chromium a press on one also focuses a box that takes focus (a textarea), the middle button drags the thumb,
  and a held track pauses while the pointer is beside it.
  At a scale of 1.5, content that is 1 px too large, given in px, gets no scrollbar: the sizes are rounded to
  the screen's pixels first, which leaves 0.67 px, and a scrollbar needs 1.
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
- **Without a `publisherName` in the app's `app-update.yml`, karui-rescue installs what anybody has
  validly signed** on Windows, as electron-updater does. With one it compares the signer by
  electron-updater's rules: a plain name is only the certificate's `CN`, which someone else's may have too.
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
- **A tooltip stays after a click.** Click a button that has a `title` and opens a menu: KarUI draws the
  tooltip over the menu until the pointer moves away. Chromium hides it on the click.
- **A box's border is drawn over its children.** GPUI paints it last, Chromium first. HML's active tab
  overlaps the line under the tabs by 1 px, so its 2 px underline looks 1 px high.
- **`process.defaultApp` is `false` in an unpackaged app;** Electron says `true`.
- **A window's title follows `<title>`** with only the commonest named entities (`&amp;`, `&nbsp;`, `&mdash;` and a few more)
  decoded.
- **An app with capitals in its `desktopName`** has them in both parts of its X11 `WM_CLASS`; Electron
  lower-cases the first.
- **KWallet 5 with "Prompt on Open"** asks again each time the app uses `safeStorage` after the user refused.
- **Two copies of an app that start together for the first time,** without a single-instance lock, could each make
  a `safeStorage` key on Windows. The one saved last stays, and what the other encrypted can't be read.
- **After a reload,** an `<img>` with the same node and `src` may get no `load` event, and a file drag in
  progress keeps its old target.
- **KarUI doesn't start** when another KarUI still has the data folder and can't be ended safely. A launch with a
  window says so in a dialog, a command only on stderr.
- **`safeStorage` is unavailable on Linux while any keyring is locked, until the app has a key.** If the Secret
  Service shows no item for the app and a keyring other than the default one is locked, the item may be in there, so
  KarUI neither asks for that keyring nor makes a key. Once the app's item is found, other keyrings don't matter.
- **A damaged `Local State` keeps `safeStorage` unavailable on Windows.** If the file has text that isn't JSON in the
  expected form, or is filled with zero bytes, KarUI leaves it alone and stores no secrets until it is repaired or
  removed; Electron moves it to `Local State.bad` and starts with a new key. An empty file, or one with only white
  space, counts as missing and gets a key.
- **`KARUI_RESCUE_ANSWER` works in release builds.** It is for tests: `install`, `try-again` or anything else (quit)
  answers the rescue's question without showing it. Whoever can set it can already run programs as the user.
- **`--cli` is a switch of the runtime's.** The host and karui-rescue take a launch with `--cli` or `--headless`
  anywhere in its arguments for one without a window: it isn't counted as a failed start, and no dialog is shown.
  `--cli` is HML's switch for its commands, so another app with commands has to use the same one, and one that uses
  `--cli` for something else gets no offer of the Electron version.
- **A second launch beside a KarUI app that hangs just quits.** After 5 s without an answer
  `requestSingleInstanceLock()` is `false`; the app gets the message if it goes on. Chromium waits 20 s, then ends
  the app that hangs and starts (read for Linux, `process_singleton_posix.cc`). KarUI does that only with a KarUI that
  is quitting.
- **Two launches on Electron at the same moment can lose one's link** (Linux). Electron has its single-instance lock
  a fraction of a millisecond before the socket others hand their arguments to; one that comes in between quits, and
  nobody has its arguments. A KarUI that quits lets those who wait go one at a time, so it doesn't bring this about
  unless one takes over 100 ms for that step, or all of them together over 300 ms.
