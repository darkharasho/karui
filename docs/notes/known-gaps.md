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
- **The Linux host doesn't start without `libxkbcommon-x11.so.0`,** which Electron doesn't need. On
  Ubuntu 22.04, `xfce4`, `mate-desktop-environment` and `sway` don't install it. It can't be bundled
  by itself: libxkbcommon-x11 1.4 beside libxkbcommon 1.13 crashes on X11, and so does the reverse.
  Bundling the two together with libxcb-xkb ran on Wayland and X11, but then every user's keymaps go
  through the bundled libxkbcommon.
