# Known gaps against Electron

- **`Notification.close()` on Windows** emits `close`, but the toast stays on screen and in
  Action Center until Windows dismisses it. `tauri-winrt-notification` 0.8.1 hands out no toast
  object and sets no tag, so there is nothing to hide. Closing it needs the toast built with the
  `windows` crate.
- **No scrollbar gutter.** HML styles `::-webkit-scrollbar` as 10 px wide, so Chromium narrows a
  scrolling box by 10 px while its content overflows; the style compiler ignores that rule and
  KarUI draws no scrollbar, so the content is 10 px wider (the Settings dialog's body, the log
  list). Closing it needs a gutter that is reserved only on overflow (and a decision on drawing
  the thumb). Asserted by the `#[ignore]`d `*_scrollbar_gutter` tests in `tests/parity.rs`.
- **No letter spacing.** GPUI has none, so `tracking-tight` headings are about 6 px wider than in
  Chromium (`tests/parity.rs` allows 7 px there).
