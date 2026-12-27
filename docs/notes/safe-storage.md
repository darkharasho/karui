# `safeStorage` on Linux: what Electron 44.8.0 does

Recorded 2026-12-27 by running HML's Electron 44.8.0 against `crates/karui-secret-fakes`, on a
private bus with no service activation, in headless cage, with temporary home folders and an app
whose `package.json` name is `hml`. `crates/karui-electron/tests/safe_storage_linux.rs` holds
KarUI to it. The fixtures in `tests/fixtures/safe_storage/` are the stores after two first runs,
and the `probe` each encrypted.

## The format
- The synchronous API uses Chromium's older encryptor (`components/os_crypt/sync`), not the newer
  one behind `encryptStringAsync`. Values are `v11`, then AES-128-CBC with no salt or nonce: the
  same text always gives the same bytes.
- The key is PBKDF2-HMAC-SHA1 of the store's password as it is written there (base64 text, not
  decoded), `saltysalt`, one round.
- `encryptString('')` is an empty buffer, and an empty buffer decrypts to `''`.
- With a wallet key in use, `v10` values (the fixed password `peanuts`) still decrypt, and so do
  `v10` and `v11` values encrypted with an empty password.
- Anything without a `v10` or `v11` prefix fails with "Ciphertext does not appear to be encrypted."

## Choosing the store
`--password-store=` wins, before or after the app's path: `kwallet`, `kwallet5`, `kwallet6`,
`gnome-libsecret` (or `gnome`), `basic`. Any other value is ignored. Otherwise the desktop decides:

| Desktop | `getSelectedStorageBackend()` |
|---|---|
| `XDG_CURRENT_DESKTOP` has `KDE`, `KDE_SESSION_VERSION` 6 / 5 / anything else | `kwallet6` / `kwallet5` / `kwallet` |
| has `GNOME`, `Unity`, `X-Cinnamon`, `Deepin`, `Pantheon`, `XFCE`, `UKUI` or `COSMIC` | `gnome_libsecret` |
| `LXQt`, Hyprland, sway, MATE and others, or unset | `basic_text` |

If `XDG_CURRENT_DESKTOP` names none of these, `DESKTOP_SESSION`, `GNOME_DESKTOP_SESSION_ID` and
`KDE_FULL_SESSION` are tried (the unit tests in `os_crypt/linux.rs` list the results).

The choice does not depend on the store running: KDE without KWallet is `kwallet6` and
unavailable. With `basic_text`, encryption is unavailable too, unless the app calls
`setUsePlainTextEncryption(true)`, which KarUI does not have.

## The entry
| | KWallet (Plasma 6) | Secret Service |
|---|---|---|
| Bus name | `org.kde.kwalletd6` (`kwalletd5`, `kwalletd`) | `org.freedesktop.secrets` |
| Object, interface | `/modules/kwalletd6`, `org.kde.KWallet` | `/org/freedesktop/secrets`, `org.freedesktop.Secret.*` |
| Where | `networkWallet()`, folder `Chromium Keys` | the default collection |
| Name | `Chromium Safe Storage` | label `Chromium Safe Storage` |
| Found by | folder and name: **every Chromium app shares it** | the attribute `application=<app name>` alone, the first item found |
| Attributes | none | `application=<app name>`, `xdg:schema=chrome_libsecret_os_crypt_password_v2` |

The app name is `productName`, else `name`, or what `app.setName()` made it before `ready`. It is
also the app id KWallet is given.

A first run creates the entry with 16 random bytes in base64. On the Secret Service it also writes
an item `Chrome Safe Storage Control` on every run, to find out whether the keyring is unlocked.

## When the store is not usable
Electron looks once, when the app first asks. If the store is locked, refuses, is missing or fails,
`isEncryptionAvailable()` is `false` for the whole run, the backend's name stays the same, and both
calls throw "… is not available.". Some of what it does then is dangerous, and KarUI differs on
purpose:

| | Electron 44.8.0 | KarUI |
|---|---|---|
| `GetSecrets` fails | **replaces the key** and says it is available | unavailable; nothing written |
| KWallet's entry reads as empty (also its answer to a failed read) | **replaces it** | unavailable; nothing written |
| Keyring locked, or the prompt refused | tries to write anyway, up to four prompts | one prompt a run; nothing written |
| Unlocked later in the same run | still unavailable | available |
| No key yet | created by the first call, even `isEncryptionAvailable()` | available; created by the first `encryptString` |
| `getSelectedStorageBackend()` alone | does not touch the store | looks the key up, so it may prompt |
| `Chrome Safe Storage Control` | written on every run | never written |
| No default keyring | (not recorded) | unavailable |

An item with an empty password in the Secret Service is used as it is by both.

## Running it again
`karui-secret-fakes --kwallet|--secret-service [--locked|--refuse|--accept] [--fail <method>]
[--state <json>]` serves on `DBUS_SESSION_BUS_ADDRESS`. Never give it, Electron or KarUI the
desktop's own bus for this, nor a private one started with the stock session config: that one
starts the real KWallet. `KARUI_ELECTRON=<electron> cargo test -p karui-electron --test
safe_storage_linux` checks that Electron reads what KarUI wrote.
