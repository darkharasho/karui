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
use std::time::Duration;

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

/// The [`Entry::folder`] of the second collection's items.
pub const OTHER: &str = "other";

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

/// What goes wrong, or changes, when a method is called. All but `Appear` do so on every call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Upset {
    /// It answers with an error.
    Fail,
    /// KWallet only: it answers what kwalletd does when its own store fails it, which is an
    /// ordinary "no": `false`, -1 or nothing.
    SayNo,
    /// It never answers, and neither does anything after it.
    Hang,
    /// The service leaves the bus without answering. `Prompt` answers, then leaves.
    Vanish,
    /// Another app writes this entry first, once.
    Appear(Entry),
    /// The user unlocks the store first, some other way.
    Unlock,
}

#[derive(Clone, Debug, Default)]
pub struct Options {
    pub lock: Lock,
    /// By the D-Bus method that sets them off.
    pub upsets: Vec<(String, Upset)>,
    /// KWallet as it was before Plasma 6's rewrite: every app shares the wallet's one handle, a
    /// forced `close` closes it for all of them, and `createFolder` fails for an existing one.
    pub old_kwallet: bool,
    /// The Secret Service does not list the items of locked collections, not even as locked.
    pub hide_locked: bool,
    /// The Secret Service has a second collection, [`OTHER`], locked or not.
    pub other: Option<Lock>,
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
    /// KWallet's open handles, and the app each was given to.
    handles: Vec<(i32, String)>,
    /// Tells the fake's thread to leave the bus.
    leave: Sender<()>,
    left: bool,
}

#[derive(Clone)]
struct Shared(Arc<Mutex<Inner>>);

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap()
    }

    /// Records a call and does what the options say: `false` when the answer is to be "no".
    fn call(&self, method: &str, args: &[&str]) -> fdo::Result<bool> {
        let mut inner = self.lock();
        inner.state.calls.push(format!("{method}({})", args.join(", ")));
        let mut yes = true;
        for (_, upset) in inner.options.upsets.clone().into_iter().filter(|(name, _)| name == method) {
            match upset {
                Upset::Fail => {
                    inner.save();
                    return Err(fdo::Error::Failed("the fake was told to fail".into()));
                }
                Upset::SayNo => yes = false,
                Upset::Hang => {
                    drop(inner);
                    return self.never_answer();
                }
                Upset::Vanish => {
                    let _ = inner.leave.send(());
                    if method != "Prompt" {
                        drop(inner);
                        return self.never_answer();
                    }
                    yes = false;
                }
                Upset::Appear(entry) => {
                    inner.options.upsets.retain(|(_, other)| *other != Upset::Appear(entry.clone()));
                    inner.state.entries.push(entry);
                }
                Upset::Unlock => inner.options.lock = Lock::Unlocked,
            }
        }
        inner.save();
        Ok(yes)
    }

    /// Blocks the connection, as a hung service would, until the fake has left the bus.
    fn never_answer(&self) -> fdo::Result<bool> {
        while !self.lock().left {
            std::thread::sleep(Duration::from_millis(10));
        }
        Err(fdo::Error::Failed("the fake has left".into()))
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
    fn open_handle(&mut self, app: &str) -> i32 {
        let shared = self.handles.first().filter(|_| self.options.old_kwallet).map(|(handle, _)| *handle);
        let next = self.handles.iter().map(|(handle, _)| handle + 1).max().unwrap_or(7);
        let handle = shared.unwrap_or(next);
        self.handles.push((handle, app.to_owned()));
        handle
    }

    fn save(&self) {
        if let Some(path) = &self.options.state {
            let json = serde_json::to_string_pretty(&self.state).expect("a plain structure");
            // In one step: a test may be reading it.
            let part = path.with_added_extension("part");
            std::fs::write(&part, json).expect("writing the state file");
            std::fs::rename(part, path).expect("replacing the state file");
        }
    }
}

/// A running fake; it leaves the bus when dropped.
pub struct Fake {
    shared: Shared,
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
        let (leave, leaving) = channel();
        let (sessions, handles) = (Vec::new(), Vec::new());
        let inner = Inner { options, state, sessions, handles, leave, left: false };
        let shared = Shared(Arc::new(Mutex::new(inner)));
        shared.lock().save();
        let (ready, started) = channel();
        let (address, served) = (address.to_owned(), shared.clone());
        let left = shared.clone();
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
                    let _ = leaving.recv();
                    // The answer to the call that made it leave, if there is one, goes out first.
                    std::thread::sleep(Duration::from_millis(50));
                    let _ = zbus::block_on(connection.close());
                    left.lock().left = true;
                }
                Err(err) => {
                    let _ = ready.send(Err(err));
                }
            }
        });
        started.recv().expect("the fake's thread answers")?;
        Ok(Fake { shared, thread: Some(thread) })
    }

    pub fn state(&self) -> State {
        self.shared.lock().state.clone()
    }

    pub fn set_lock(&self, lock: Lock) {
        self.shared.lock().options.lock = lock;
    }

    /// Opens KWallet for `app`, as another program would.
    pub fn open_for(&self, app: &str) -> i32 {
        self.shared.lock().open_handle(app)
    }

    /// KWallet's open handles, by the app each was given to.
    pub fn handles(&self) -> Vec<(i32, String)> {
        self.shared.lock().handles.clone()
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        let _ = self.shared.lock().leave.send(());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
