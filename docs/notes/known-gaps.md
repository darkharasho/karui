# Known gaps against Electron

- **`Notification.close()` on Windows** emits `close`, but the toast stays on screen and in
  Action Center until Windows dismisses it. `tauri-winrt-notification` 0.8.1 hands out no toast
  object and sets no tag, so there is nothing to hide. Closing it needs the toast built with the
  `windows` crate.
