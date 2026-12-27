//! `org.freedesktop.secrets`: the collection `login`, which is also the default one, and
//! `other` if the options ask for it. Both session algorithms: libsecret (what Electron loads) crashes on a service with only `plain`.

use std::collections::{BTreeMap, HashMap};

use zbus::object_server::ObjectServer;
use zbus::{fdo, interface, Connection, DBusError, ObjectPath, OwnedObjectPath, OwnedVariant, Variant};

use crate::session::SessionKey;
use crate::{Entry, Lock, Shared, OTHER};

const SERVICE: &str = "/org/freedesktop/secrets";
const COLLECTION: &str = "/org/freedesktop/secrets/collection/login";
const OTHER_COLLECTION: &str = "/org/freedesktop/secrets/collection/other";
const DEFAULT_ALIAS: &str = "/org/freedesktop/secrets/aliases/default";
const SESSIONS: &str = "/org/freedesktop/secrets/session";
const PROMPT: &str = "/org/freedesktop/secrets/prompt/p1";
const NO_PROMPT: &str = "/";

type Attributes = BTreeMap<String, String>;
/// Session, parameters, value, content type.
type Secret = (OwnedObjectPath, Vec<u8>, Vec<u8>, String);

#[derive(Debug, DBusError)]
#[zbus(prefix = "org.freedesktop.Secret.Error")]
enum Error {
    #[zbus(error)]
    ZBus(zbus::Error),
    IsLocked(String),
    NoSession(String),
}

impl From<fdo::Error> for Error {
    fn from(err: fdo::Error) -> Error {
        Error::ZBus(err.into())
    }
}

fn path(path: &str) -> OwnedObjectPath {
    ObjectPath::try_from(path).expect("a valid path").into()
}

fn item_path(index: usize) -> OwnedObjectPath {
    path(&format!("{COLLECTION}/{index}"))
}

pub(crate) async fn serve(address: &str, shared: Shared) -> zbus::Result<Connection> {
    let entries = shared.lock().state.entries.len();
    let mut builder = zbus::connection::Builder::address(address)
        .serve_at(SERVICE, Service(shared.clone()))
        .serve_at(COLLECTION, Collection { shared: shared.clone(), other: false })
        .serve_at(DEFAULT_ALIAS, Collection { shared: shared.clone(), other: false })
        .serve_at(PROMPT, Prompt(shared.clone()));
    if shared.lock().options.other.is_some() {
        builder = builder.serve_at(OTHER_COLLECTION, Collection { shared: shared.clone(), other: true });
    }
    for index in 0..entries {
        builder = builder.serve_at(item_path(index), Item { shared: shared.clone(), index });
    }
    builder.name("org.freedesktop.secrets").build().await
}

/// The items with these attributes in one collection. All paths are `login`'s; no client minds.
fn matching(shared: &Shared, other: bool, wanted: &Attributes) -> Vec<OwnedObjectPath> {
    let inner = shared.lock();
    let matches = |e: &Entry| wanted.iter().all(|(k, v)| e.attributes.get(k) == Some(v));
    let entries = inner.state.entries.iter().enumerate();
    let found = entries.filter(|(_, e)| (e.folder == OTHER) == other && matches(e));
    found.map(|(index, _)| item_path(index)).collect()
}

fn is_locked(shared: &Shared, other: bool) -> bool {
    let options = &shared.lock().options;
    let lock = if other { options.other.unwrap_or_default() } else { options.lock };
    lock != Lock::Unlocked
}

fn describe(attributes: &Attributes) -> String {
    let pairs: Vec<String> = attributes.iter().map(|(k, v)| format!("{k}={v}")).collect();
    pairs.join(" ")
}

struct Service(Shared);

#[interface(name = "org.freedesktop.Secret.Service")]
impl Service {
    fn open_session(&self, algorithm: &str, input: Variant<'_>) -> fdo::Result<(OwnedVariant, OwnedObjectPath)> {
        self.0.call("OpenSession", &[algorithm])?;
        let (key, output) = match algorithm {
            "plain" => (SessionKey::Plain, Variant::from("")),
            "dh-ietf1024-sha256-aes128-cbc-pkcs7" => {
                let theirs = Vec::<u8>::try_from(input)
                    .map_err(|_| fdo::Error::InvalidArgs("a public key".into()))?;
                let (key, ours) = SessionKey::agree(&theirs);
                (key, Variant::from(ours))
            }
            _ => return Err(fdo::Error::NotSupported("unknown algorithm".into())),
        };
        let sessions = &mut self.0.lock().sessions;
        sessions.push(key);
        let output = OwnedVariant::try_from(output).expect("no file descriptors");
        Ok((output, path(&format!("{SESSIONS}/{}", sessions.len() - 1))))
    }

    /// The items found, unlocked and locked.
    fn search_items(&self, attributes: Attributes) -> fdo::Result<(Vec<OwnedObjectPath>, Vec<OwnedObjectPath>)> {
        self.0.call("SearchItems", &[&describe(&attributes)])?;
        let (mut unlocked, mut locked) = (Vec::new(), Vec::new());
        for other in [false, true] {
            let found = matching(&self.0, other, &attributes);
            if !is_locked(&self.0, other) {
                unlocked.extend(found);
            } else if !self.0.lock().options.hide_locked {
                locked.extend(found);
            }
        }
        Ok((unlocked, locked))
    }

    /// What is unlocked now, and the prompt for the rest.
    fn unlock(&self, objects: Vec<OwnedObjectPath>) -> fdo::Result<(Vec<OwnedObjectPath>, OwnedObjectPath)> {
        self.0.call("Unlock", &[])?;
        let lock = self.0.lock().options.lock;
        Ok(match lock {
            Lock::Unlocked => (objects, path(NO_PROMPT)),
            Lock::Locked => (Vec::new(), path(NO_PROMPT)),
            Lock::Refuse | Lock::Accept => (Vec::new(), path(PROMPT)),
        })
    }

    fn get_secrets(&self, items: Vec<OwnedObjectPath>, session: OwnedObjectPath) -> Result<HashMap<OwnedObjectPath, Secret>, Error> {
        self.0.call("GetSecrets", &[])?;
        if self.0.locked() {
            return Ok(HashMap::new());
        }
        let key = session_key(&self.0, &session)?;
        let inner = self.0.lock();
        let entries = inner.state.entries.iter().enumerate();
        Ok(entries
            .map(|(index, e)| (item_path(index), secret(&session, &key, e)))
            .filter(|(path, _)| items.contains(path))
            .collect())
    }

    fn read_alias(&self, name: &str) -> fdo::Result<OwnedObjectPath> {
        self.0.call("ReadAlias", &[name])?;
        Ok(path(if name == "default" { COLLECTION } else { NO_PROMPT }))
    }

    #[zbus(property)]
    fn collections(&self) -> Vec<OwnedObjectPath> {
        let other = self.0.lock().options.other.map(|_| path(OTHER_COLLECTION));
        std::iter::once(path(COLLECTION)).chain(other).collect()
    }
}

fn session_key(shared: &Shared, session: &OwnedObjectPath) -> Result<SessionKey, Error> {
    let index = session.as_str().strip_prefix(SESSIONS).and_then(|rest| rest[1..].parse::<usize>().ok());
    let key = index.and_then(|index| shared.lock().sessions.get(index).cloned());
    key.ok_or_else(|| Error::NoSession("no such session".into()))
}

fn secret(session: &OwnedObjectPath, key: &SessionKey, entry: &Entry) -> Secret {
    let (parameters, value) = key.seal(entry.password.as_bytes());
    (session.clone(), parameters, value, "text/plain".into())
}

struct Collection {
    shared: Shared,
    other: bool,
}

#[interface(name = "org.freedesktop.Secret.Collection")]
impl Collection {
    fn search_items(&self, attributes: Attributes) -> fdo::Result<Vec<OwnedObjectPath>> {
        self.shared.call("Collection.SearchItems", &[&describe(&attributes)])?;
        Ok(matching(&self.shared, self.other, &attributes))
    }

    /// The item, and the prompt to finish creating it (never needed here).
    async fn create_item(
        &self,
        properties: HashMap<String, OwnedVariant>,
        secret: Secret,
        replace: bool,
        #[zbus(object_server)] server: &ObjectServer,
    ) -> Result<(OwnedObjectPath, OwnedObjectPath), Error> {
        let label: String = property(&properties, "Label").unwrap_or_default();
        let attributes: HashMap<String, String> = property(&properties, "Attributes").unwrap_or_default();
        let attributes: Attributes = attributes.into_iter().collect();
        self.shared.call("CreateItem", &[&label, &describe(&attributes), &format!("replace={replace}")])?;
        if is_locked(&self.shared, self.other) {
            return Err(Error::IsLocked("the collection is locked".into()));
        }
        let password = session_key(&self.shared, &secret.0)?.open(&secret.1, &secret.2);
        let entry = Entry {
            folder: if self.other { OTHER } else { "login" }.into(),
            name: label,
            attributes,
            password: String::from_utf8(password).expect("Chromium's passwords are text"),
        };
        let index = {
            let mut inner = self.shared.lock();
            let entries = &mut inner.state.entries;
            let same = entries.iter().position(|e| e.attributes == entry.attributes);
            let index = match same.filter(|_| replace) {
                Some(index) => {
                    entries[index] = entry;
                    index
                }
                None => {
                    entries.push(entry);
                    entries.len() - 1
                }
            };
            inner.save();
            index
        };
        // Already there when it replaced one.
        server.at(item_path(index), Item { shared: self.shared.clone(), index }).await?;
        Ok((item_path(index), path(NO_PROMPT)))
    }

    #[zbus(property)]
    fn items(&self) -> Vec<OwnedObjectPath> {
        matching(&self.shared, self.other, &Attributes::new())
    }

    #[zbus(property)]
    fn label(&self) -> String {
        if self.other { "Other" } else { "Login" }.into()
    }

    #[zbus(property)]
    fn locked(&self) -> bool {
        is_locked(&self.shared, self.other)
    }

    #[zbus(property)]
    fn created(&self) -> u64 {
        0
    }

    #[zbus(property)]
    fn modified(&self) -> u64 {
        0
    }
}

/// `org.freedesktop.Secret.Item.Label` and `.Attributes`.
fn property<T: TryFrom<OwnedVariant>>(properties: &HashMap<String, OwnedVariant>, name: &str) -> Option<T> {
    let value = properties.get(&format!("org.freedesktop.Secret.Item.{name}"))?;
    T::try_from(value.try_clone().ok()?).ok()
}

struct Item {
    shared: Shared,
    index: usize,
}

impl Item {
    fn entry(&self) -> Entry {
        self.shared.lock().state.entries[self.index].clone()
    }
}

#[interface(name = "org.freedesktop.Secret.Item")]
impl Item {
    fn get_secret(&self, session: OwnedObjectPath) -> Result<(Secret,), Error> {
        self.shared.call("GetSecret", &[])?;
        if self.shared.locked() {
            return Err(Error::IsLocked("the item is locked".into()));
        }
        let key = session_key(&self.shared, &session)?;
        Ok((secret(&session, &key, &self.entry()),))
    }

    #[zbus(property)]
    fn locked(&self) -> bool {
        self.shared.locked()
    }

    #[zbus(property)]
    fn attributes(&self) -> HashMap<String, String> {
        self.entry().attributes.into_iter().collect()
    }

    #[zbus(property)]
    fn label(&self) -> String {
        self.entry().name
    }

    #[zbus(property)]
    fn created(&self) -> u64 {
        0
    }

    #[zbus(property)]
    fn modified(&self) -> u64 {
        0
    }
}

struct Prompt(Shared);

#[interface(name = "org.freedesktop.Secret.Prompt")]
impl Prompt {
    /// Answers for the user at once.
    async fn prompt(&self, _window: &str, #[zbus(connection)] connection: &Connection) -> fdo::Result<()> {
        if !self.0.call("Prompt", &[])? {
            return Ok(());
        }
        let unlocked = self.0.prompt();
        let paths = if unlocked { vec![path(COLLECTION)] } else { Vec::new() };
        connection
            .emit_signal(
                None::<&str>,
                PROMPT,
                "org.freedesktop.Secret.Prompt",
                "Completed",
                &(!unlocked, Variant::from(paths)),
            )
            .await?;
        Ok(())
    }

    fn dismiss(&self) -> fdo::Result<()> {
        self.0.call("Dismiss", &[])?;
        Ok(())
    }
}
