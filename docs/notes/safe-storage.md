# `safeStorage`: what Electron 44.8.0 does

Linux first, then [Windows](#windows).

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
| `Chrome Safe Storage Control` | written on every run | never written |
| No default keyring | (not recorded) | unavailable |
| A keyring other than the default is locked, and no item is found | (not recorded) | unavailable: the item may be in there |
| The store does not answer for 25 s | (not recorded) | unavailable, and not asked again for a minute |

An item with an empty password in the Secret Service is used as it is by both.

`getSelectedStorageBackend()` does not touch the store in either: it is only the desktop's choice.

## Creating the entry without replacing one
Both stores can say "no entry" when there is one. Read in the source of KWallet 6.33.0
(`kwalletd.cpp`, `secretserviceclient.cpp`), whose kwalletd is a client of a Secret Service:

- `hasEntry` is `false`, `entryList` empty and `readPassword` empty when its search failed.
- `hasFolder` reads a list kwalletd keeps, which `open` fills without reporting errors.
- `isOpen(wallet)` only knows the handles kwalletd gave out, not whether the store is unlocked.
- `writePassword` replaces an entry that is there.
- `renameEntry` refuses when the new name exists. But if its search for that name fails, it carries
  on and replaces the entry.
- `close` without `force` keeps the handle. Older versions (read in 5.116.0) share one handle per
  wallet between apps, count its users, and with `force` close it for all of them.

So KarUI writes a new password under a name of its own (`KarUI <32 hex digits>`), and renames it
only if one `entryList` answer has that name and not the real one. Then it reads the entry back and
uses what it reads. On any failure it asks KWallet to remove the temporary entry. That can fail too, and
KarUI may be killed in between: then the entry stays, and nothing uses it. The next time such a list
proves that there is no entry, KarUI also removes every other `KarUI <32 hex digits>` in it, up to the first
that KWallet does not remove. While there is an entry KarUI makes no such list, so then a leftover stays. What is
left: another app creates the entry after the list was
read, and `renameEntry`'s own search fails too. KarUI also cannot stop another Chromium app
from replacing KarUI's new entry, as they write without these checks.

In the Secret Service, KarUI searches again once the default collection is unlocked and every other
one is too, and creates with `replace=false`. Two apps with the same name could each create an item.
KarUI then takes the first one found, as Electron does, but an app that searched before the other
item was there keeps its own until it restarts.

After a refused prompt, KWallet counts as unlocked again once some app has opened it.

## A value that needs the missing entry
An app may take a value it cannot read for lost, and delete it, while encryption is available (HML
does). So when `decryptString` gets a `v11` value and the store shows no entry, KarUI asks for the
proof that creating one needs, once in a run:

- KWallet: a temporary entry is written, `entryList` has to have it and not the real one, and it
  is removed. This may create the folder `Chromium Keys`, which stays.
- Secret Service: the search is done again, with every collection seen unlocked.

| | `decryptString` | `isEncryptionAvailable()` | `encryptString` |
|---|---|---|---|
| The entry turns up | the text | `true` | uses it |
| Proven missing (a wallet reset) | the ordinary error | `true` | creates one |
| Not proven | "Decryption is not available." | `false` | creates nothing |

This does not cover HML by itself. HML asks `isEncryptionAvailable()` first, then decrypts, and does not
ask again, so it still takes the first value that fails for lost. Asking again after a failure is a
separate change in HML.

"Not proven" lasts for the rest of the run, unless a later lookup finds the entry. Electron always does
as in the second row. An empty buffer or a `v10` value needs no entry, so it does not start this.

## Running it again
`karui-secret-fakes --address <bus> --kwallet|--secret-service [--locked|--refuse|--accept]
[--fail <method>] [--state <json>]` serves on the bus at that address, and does not run without one.
Never give it, Electron or KarUI the
desktop's own bus for this, nor a private one started with the stock session config: that one
starts the real KWallet. `KARUI_ELECTRON=<electron> cargo test -p karui-electron --test
safe_storage_linux` checks that Electron reads what KarUI wrote.

# Windows
Recorded 2026-12-27 on Windows 11 with HML's Electron 44.8.0, `--user-data-dir` and an app not named
`hml`: Electron need not take its folders from `APPDATA`, so a temporary one is not enough to keep it
away from real data. `crates/karui-electron/tests/safe_storage_windows.rs` holds KarUI to it.

## The format
- `v10`, a random 12-byte nonce, then AES-256-GCM's ciphertext and 16-byte tag. `probe` is 36 bytes.
- `encryptString('')` is a whole value, 31 bytes. An empty buffer still decrypts to `''`, but only
  while encryption is available.
- With no key in `Local State`, an old value gives the ordinary error, and a new one can be stored.
  The file is proof enough, so there is nothing more to ask, unlike on Linux.
- `v10` with fewer than 12 bytes after it crashes Electron. KarUI gives the ordinary error.
- `getSelectedStorageBackend` does not exist. KarUI's answers `unknown`.

## The key
`os_crypt.encrypted_key` in `<userData>\Local State`: base64 of `DPAPI` and the 32-byte key protected
with `CryptProtectData` for the Windows user. Electron writes `audit_enabled: true` beside it. KarUI
does not; Electron then protects the same key again and adds it, so the text changes but not the key.

Electron makes a key at the first call, even `isEncryptionAvailable()`, but saves it later: it was not in
the file right after the first value, was there 12 s later, and `app.quit()` also saves it. After an
`app.exit()` right away the value is lost. KarUI makes a key only in `encryptString`, and the
value is returned once the key is on the disk and read back.

| `Local State` | Electron 44.8.0 | KarUI |
|---|---|---|
| missing, or an object without `encrypted_key` | adds a key, keeps the other fields | the same |
| `CryptUnprotectData` fails | **replaces the key** | unavailable; file untouched |
| empty, or only white space (a power cut can leave it so) | **moves it to `Local State.bad`**, new key | adds a key, as if it were missing |
| anything else that is not JSON | **moves it to `Local State.bad`**, new key | unavailable; file untouched |
| cannot be opened (another program holds it) | uses a new key | unavailable; file untouched |
| cannot be reached (its drive or share is away) | (not recorded) | unavailable |
| an array, or `os_crypt` is not an object | "available", with a key it does not save | unavailable; file untouched |
| `encrypted_key` has no `DPAPI`, or is not base64, empty or a number | unavailable; key untouched | the same |

## Adding a key without losing one
While Electron replaces the file (`ReplaceFile`), it is gone for a moment: up to 17 ms when replaced over
and over on Windows 11. So KarUI looks for 50 ms before it takes the file for missing. Windows also calls a file
missing when its drive is, or what a link in its path leads to. So the nearest folder above it that is
there has to be readable too.

KarUI writes the new text to a file of its own beside `Local State`, flushes it, looks at `Local State`
again, and moves its file there only if nothing changed. If there was no `Local State`, the move
does not replace one that has turned up. Then it reads the file again and uses the key it finds. What
is left:

- Another program changes an existing `Local State` between that last look and the move. Windows has
  no move that checks this.
- An Electron that is still running, with a key it has not saved yet, writes the whole file from memory
  and puts its own key over another program's (seen). The app must have quit before KarUI stores its first secret.
- If KarUI is killed while writing, a `Local State.karui-<16 hex digits>.tmp` stays. Nothing uses it.

`KARUI_ELECTRON=<electron.exe> cargo test -p karui-electron --test safe_storage_windows` checks both ways
against Electron. It works over ssh too.
