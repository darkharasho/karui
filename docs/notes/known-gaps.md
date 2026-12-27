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
