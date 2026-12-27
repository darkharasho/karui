//! `org.kde.KWallet` as `kwalletd6` serves it, as far as a client storing passwords needs it.

use zbus::{fdo, interface, Connection};

use crate::{Entry, Shared};

const WALLET: &str = "kdewallet";
const HANDLE: i32 = 7;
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
    fn open(&self, handle: i32) -> bool {
        handle == HANDLE && !self.0.locked()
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
        Ok(!self.0.locked())
    }

    #[zbus(name = "open")]
    fn open_wallet(&self, wallet: &str, _window: i64, app: &str) -> fdo::Result<i32> {
        self.0.call("open", &[wallet, app])?;
        Ok(if self.0.prompt() { HANDLE } else { -1 })
    }

    #[zbus(name = "hasFolder")]
    fn has_folder(&self, handle: i32, folder: &str, app: &str) -> fdo::Result<bool> {
        self.0.call("hasFolder", &[folder, app])?;
        Ok(self.open(handle) && self.0.lock().state.folders.iter().any(|f| f == folder))
    }

    #[zbus(name = "createFolder")]
    fn create_folder(&self, handle: i32, folder: &str, app: &str) -> fdo::Result<bool> {
        self.0.call("createFolder", &[folder, app])?;
        if !self.open(handle) {
            return Ok(false);
        }
        let mut inner = self.0.lock();
        inner.state.folders.push(folder.to_owned());
        inner.save();
        Ok(true)
    }

    #[zbus(name = "hasEntry")]
    fn has_entry(&self, handle: i32, folder: &str, key: &str, app: &str) -> fdo::Result<bool> {
        self.0.call("hasEntry", &[folder, key, app])?;
        Ok(self.open(handle) && self.find(folder, key).is_some())
    }

    #[zbus(name = "entryType")]
    fn entry_type(&self, handle: i32, folder: &str, key: &str, app: &str) -> fdo::Result<i32> {
        self.0.call("entryType", &[folder, key, app])?;
        let found = self.open(handle) && self.find(folder, key).is_some();
        Ok(if found { PASSWORD } else { 0 })
    }

    /// As the real one, an empty string when it cannot be read.
    #[zbus(name = "readPassword")]
    fn read_password(&self, handle: i32, folder: &str, key: &str, app: &str) -> fdo::Result<String> {
        self.0.call("readPassword", &[folder, key, app])?;
        let entry = if self.open(handle) { self.find(folder, key) } else { None };
        Ok(entry.map(|e| e.password).unwrap_or_default())
    }

    /// 0 for success.
    #[zbus(name = "writePassword")]
    fn write_password(&self, handle: i32, folder: &str, key: &str, value: &str, app: &str) -> fdo::Result<i32> {
        self.0.call("writePassword", &[folder, key, app])?;
        if !self.open(handle) {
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

    #[zbus(name = "close")]
    fn close(&self, _handle: i32, _force: bool, app: &str) -> fdo::Result<i32> {
        self.0.call("close", &[app])?;
        Ok(0)
    }
}
