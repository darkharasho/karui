//! Stand-ins for KWallet and the Secret Service, for tests of `safeStorage`. They keep passwords
//! in memory (and in a JSON file, if given one), so they must only ever run on a private bus: [`PrivateBus`].
#![cfg(target_os = "linux")]

mod bus;
mod kwallet;
mod secret_service;
mod session;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;

use serde::{Deserialize, Serialize};
use zbus::fdo;

pub use bus::PrivateBus;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Service {
    /// KDE Plasma 6's `org.kde.kwalletd6`.
    KWallet,
    /// `org.freedesktop.secrets`.
    SecretService,
}

/// What a store does when it is asked to unlock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lock {
    #[default]
    Unlocked,
    /// Locked, and there is nobody to ask.
    Locked,
    /// Locked; the user is asked, and refuses.
    Refuse,
    /// Locked; the user is asked, and unlocks it.
    Accept,
}

#[derive(Clone, Debug, Default)]
pub struct Options {
    pub lock: Lock,
    /// The D-Bus method that answers with an error.
    pub fail: Option<String>,
    /// Where the [`State`] is read from at the start (if it is there) and kept.
    pub state: Option<PathBuf>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// KWallet's folder, or the Secret Service's collection.
    pub folder: String,
    /// KWallet's entry name, or the item's label.
    pub name: String,
    /// The item's attributes; KWallet has none.
    #[serde(default)]
    pub attributes: BTreeMap<String, String>,
    pub password: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    /// KWallet's folders.
    #[serde(default)]
    pub folders: Vec<String>,
    #[serde(default)]
    pub entries: Vec<Entry>,
    /// Every method called, in order, with its arguments but never a password.
    #[serde(default)]
    pub calls: Vec<String>,
}

struct Inner {
    options: Options,
    state: State,
    /// The Secret Service's, by the number in their path.
    sessions: Vec<session::SessionKey>,
}

#[derive(Clone)]
struct Shared(Arc<Mutex<Inner>>);

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap()
    }

    /// Records a call, and fails it if the options say so.
    fn call(&self, method: &str, args: &[&str]) -> fdo::Result<()> {
        let mut inner = self.lock();
        inner.state.calls.push(format!("{method}({})", args.join(", ")));
        inner.save();
        if inner.options.fail.as_deref() == Some(method) {
            return Err(fdo::Error::Failed("the fake was told to fail".into()));
        }
        Ok(())
    }

    fn locked(&self) -> bool {
        self.lock().options.lock != Lock::Unlocked
    }

    /// The user answers a prompt: whether the store is unlocked now.
    fn prompt(&self) -> bool {
        let mut inner = self.lock();
        if inner.options.lock == Lock::Accept {
            inner.options.lock = Lock::Unlocked;
        }
        inner.options.lock == Lock::Unlocked
    }
}

impl Inner {
    fn save(&self) {
        if let Some(path) = &self.options.state {
            let json = serde_json::to_string_pretty(&self.state).expect("a plain structure");
            std::fs::write(path, json).expect("writing the state file");
        }
    }
}

/// A running fake; it leaves the bus when dropped.
pub struct Fake {
    shared: Shared,
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Fake {
    /// Claims the service's name on the bus at `address`. Returns once it can be called.
    pub fn start(address: &str, service: Service, options: Options) -> zbus::Result<Fake> {
        let state = options.state.as_ref().and_then(|path| std::fs::read_to_string(path).ok());
        let state = state.map_or_else(State::default, |json| {
            serde_json::from_str(&json).expect("a state file this fake wrote")
        });
        Fake::with_state(address, service, options, state)
    }

    pub fn with_state(address: &str, service: Service, options: Options, state: State) -> zbus::Result<Fake> {
        let shared = Shared(Arc::new(Mutex::new(Inner { options, state, sessions: Vec::new() })));
        shared.lock().save();
        let (stop, stopped) = channel::<()>();
        let (ready, started) = channel();
        let (address, served) = (address.to_owned(), shared.clone());
        let thread = std::thread::spawn(move || {
            let connection = zbus::block_on(async {
                match service {
                    Service::KWallet => kwallet::serve(&address, served).await,
                    Service::SecretService => secret_service::serve(&address, served).await,
                }
            });
            match connection {
                Ok(connection) => {
                    let _ = ready.send(Ok(()));
                    let _ = stopped.recv();
                    let _ = zbus::block_on(connection.close());
                }
                Err(err) => {
                    let _ = ready.send(Err(err));
                }
            }
        });
        started.recv().expect("the fake's thread answers")?;
        Ok(Fake { shared, stop: Some(stop), thread: Some(thread) })
    }

    pub fn state(&self) -> State {
        self.shared.lock().state.clone()
    }

    pub fn set_lock(&self, lock: Lock) {
        self.shared.lock().options.lock = lock;
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
