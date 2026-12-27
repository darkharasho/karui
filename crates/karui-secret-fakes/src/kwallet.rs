//! `org.kde.KWallet` as `kwalletd6` 6.33.0 serves it, as far as a client storing passwords needs
//! it. `Options::old_kwallet` is the daemon before it, where a wallet has one handle for all apps.

use zbus::{fdo, interface, Connection};

use crate::{Entry, Lock, Shared, Upset};

const WALLET: &str = "kdewallet";
/// `KWallet::Wallet::EntryType`.
const PASSWORD: i32 = 1;

struct KWallet(Shared);

pub(crate) async fn serve(address: &str, shared: Shared) -> zbus::Result<Connection> {
    zbus::connection::Builder::address(address)
        .serve_at("/modules/kwalletd6", KWallet(shared))
        .name("org.kde.kwalletd6")
        .build()
        .await
}

impl KWallet {
    /// kwalletd answers a bad handle with an ordinary "no", not with an error.
    fn open(&self, handle: i32, app: &str) -> bool {
        let inner = self.0.lock();
        inner.options.lock == Lock::Unlocked && inner.handles.iter().any(|(h, a)| *h == handle && a == app)
    }

    fn find(&self, folder: &str, key: &str) -> Option<Entry> {
        let inner = self.0.lock();
        inner.state.entries.iter().find(|e| e.folder == folder && e.name == key).cloned()
    }
}

#[interface(name = "org.kde.KWallet")]
impl KWallet {
    #[zbus(name = "isEnabled")]
    fn is_enabled(&self) -> fdo::Result<bool> {
        self.0.call("isEnabled", &[])?;
        Ok(true)
    }

    #[zbus(name = "networkWallet")]
    fn network_wallet(&self) -> fdo::Result<String> {
        self.0.call("networkWallet", &[])?;
        Ok(WALLET.into())
    }

    /// The real one also takes a handle here.
    #[zbus(name = "isOpen")]
    fn is_open(&self, wallet: &str) -> fdo::Result<bool> {
        self.0.call("isOpen", &[wallet])?;
        let inner = self.0.lock();
        // Its own handles only: it does not ask whether the store behind it is unlocked.
        Ok(inner.options.lock == Lock::Unlocked && !inner.handles.is_empty())
    }

    #[zbus(name = "open")]
    fn open_wallet(&self, wallet: &str, _window: i64, app: &str) -> fdo::Result<i32> {
        let yes = self.0.call("open", &[wallet, app])?;
        Ok(if yes && self.0.prompt() { self.0.lock().open_handle(app) } else { -1 })
    }

    #[zbus(name = "hasFolder")]
    fn has_folder(&self, handle: i32, folder: &str, app: &str) -> fdo::Result<bool> {
        let yes = self.0.call("hasFolder", &[folder, app])?;
        Ok(yes && self.open(handle, app) && self.0.lock().state.folders.iter().any(|f| f == folder))
    }

    #[zbus(name = "createFolder")]
    fn create_folder(&self, handle: i32, folder: &str, app: &str) -> fdo::Result<bool> {
        let yes = self.0.call("createFolder", &[folder, app])?;
        if !yes || !self.open(handle, app) {
            return Ok(false);
        }
        let mut inner = self.0.lock();
        if inner.state.folders.iter().any(|f| f == folder) {
            return Ok(!inner.options.old_kwallet);
        }
        inner.state.folders.push(folder.to_owned());
        inner.save();
        Ok(true)
    }

    #[zbus(name = "hasEntry")]
    fn has_entry(&self, handle: i32, folder: &str, key: &str, app: &str) -> fdo::Result<bool> {
        let yes = self.0.call("hasEntry", &[folder, key, app])?;
        Ok(yes && self.open(handle, app) && self.find(folder, key).is_some())
    }

    #[zbus(name = "entryType")]
    fn entry_type(&self, handle: i32, folder: &str, key: &str, app: &str) -> fdo::Result<i32> {
        self.0.call("entryType", &[folder, key, app])?;
        let found = self.open(handle, app) && self.find(folder, key).is_some();
        Ok(if found { PASSWORD } else { 0 })
    }

    /// As the real one, an empty string when it cannot be read.
    #[zbus(name = "readPassword")]
    fn read_password(&self, handle: i32, folder: &str, key: &str, app: &str) -> fdo::Result<String> {
        let yes = self.0.call("readPassword", &[folder, key, app])?;
        let entry = if yes && self.open(handle, app) { self.find(folder, key) } else { None };
        Ok(entry.map(|e| e.password).unwrap_or_default())
    }

    /// 0 for success.
    #[zbus(name = "writePassword")]
    fn write_password(&self, handle: i32, folder: &str, key: &str, value: &str, app: &str) -> fdo::Result<i32> {
        let yes = self.0.call("writePassword", &[folder, key, app])?;
        if !yes || !self.open(handle, app) {
            return Ok(-1);
        }
        let mut inner = self.0.lock();
        inner.state.entries.retain(|e| !(e.folder == folder && e.name == key));
        inner.state.entries.push(Entry {
            folder: folder.into(),
            name: key.into(),
            password: value.into(),
            ..Entry::default()
        });
        inner.save();
        Ok(0)
    }

    #[zbus(name = "entryList")]
    fn entry_list(&self, handle: i32, folder: &str, app: &str) -> fdo::Result<Vec<String>> {
        let yes = self.0.call("entryList", &[folder, app])?;
        if !yes || !self.open(handle, app) {
            return Ok(Vec::new());
        }
        let inner = self.0.lock();
        let names = inner.state.entries.iter().filter(|e| e.folder == folder).map(|e| e.name.clone());
        Ok(names.collect())
    }

    /// 0 for success, and it is refused if there is a `new` entry already.
    #[zbus(name = "renameEntry")]
    fn rename_entry(&self, handle: i32, folder: &str, old: &str, new: &str, app: &str) -> fdo::Result<i32> {
        let yes = self.0.call("renameEntry", &[folder, old, new, app])?;
        if !yes || !self.open(handle, app) {
            return Ok(-1);
        }
        let mut inner = self.0.lock();
        let is_new = |e: &Entry| e.folder == folder && e.name == new;
        // It looks for `new` as `hasEntry` does, but does not notice when that fails. What was
        // there is then replaced.
        if inner.options.upsets.iter().any(|(m, upset)| m == "hasEntry" && *upset == Upset::SayNo) {
            inner.state.entries.retain(|e| !is_new(e));
        } else if inner.state.entries.iter().any(is_new) {
            return Ok(-1);
        }
        let Some(entry) = inner.state.entries.iter_mut().find(|e| e.folder == folder && e.name == old) else {
            return Ok(-1);
        };
        entry.name = new.to_owned();
        inner.save();
        Ok(0)
    }

    /// 0 for success.
    #[zbus(name = "removeEntry")]
    fn remove_entry(&self, handle: i32, folder: &str, key: &str, app: &str) -> fdo::Result<i32> {
        let yes = self.0.call("removeEntry", &[folder, key, app])?;
        if !yes || !self.open(handle, app) || self.find(folder, key).is_none() {
            return Ok(-1);
        }
        let mut inner = self.0.lock();
        inner.state.entries.retain(|e| !(e.folder == folder && e.name == key));
        inner.save();
        Ok(0)
    }

    /// 0 when it closed something. Without `force`, 6.33.0 keeps the handle and answers 1.
    #[zbus(name = "close")]
    fn close(&self, handle: i32, force: bool, app: &str) -> fdo::Result<i32> {
        self.0.call("close", &[app])?;
        let mut inner = self.0.lock();
        let Some(mine) = inner.handles.iter().position(|(h, a)| *h == handle && a == app) else {
            return Ok(1);
        };
        if inner.options.old_kwallet {
            inner.handles.remove(mine);
            if force {
                inner.handles.clear();
            }
            return Ok(if inner.handles.is_empty() { 0 } else { 1 });
        }
        if !force {
            return Ok(1);
        }
        inner.handles.remove(mine);
        Ok(0)
    }
}
