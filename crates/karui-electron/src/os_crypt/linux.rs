//! The password behind `v11` values: KWallet's or the Secret Service's, by the names Electron
//! 44.8.0 uses (`docs/notes/safe-storage.md`).
//!
//! Other apps share these stores, and what a replaced password encrypted is lost for good. So an
//! entry is never replaced, and one is created only when the store has shown that it has none:
//! both stores also answer "none" when they could not look.

use std::collections::HashMap;
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, Once};
use std::time::{Duration, Instant};

use base64::Engine;
use futures_lite::{future, StreamExt};
use serde::de::DeserializeOwned;
use serde::Serialize;
use zbus::{Connection, DBusError, DynamicType, OwnedObjectPath, OwnedVariant, Proxy, Type, Variant};

use super::{linux_key, Found, Key, KeyState, Lookup};

const FOLDER: &str = "Chromium Keys";
const ENTRY: &str = "Chromium Safe Storage";
/// What the names of KarUI's own temporary entries start with, before 32 hex digits.
const TEMPORARY: &str = "KarUI ";
const SCHEMA: &str = "chrome_libsecret_os_crypt_password_v2";

/// How long a call may go unanswered, unless it waits for the user (D-Bus's usual timeout).
const REPLY_TIMEOUT: Duration = Duration::from_secs(25);

/// How long a store that let a call time out is left alone. The app's thread waits for the
/// lookup, so asking again each time would freeze it over and over.
const BACK_OFF: Duration = Duration::from_secs(60);
static HUNG: Mutex<Option<Instant>> = Mutex::new(None);

/// The user was asked to unlock the store and did not. They are not asked again in this run, but
/// unlocking it some other way still counts.
static REFUSED: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Backend {
    KWallet,
    KWallet5,
    KWallet6,
    SecretService,
    BasicText,
}

impl Backend {
    fn name(self) -> &'static str {
        match self {
            Backend::KWallet => "kwallet",
            Backend::KWallet5 => "kwallet5",
            Backend::KWallet6 => "kwallet6",
            Backend::SecretService => "gnome_libsecret",
            Backend::BasicText => "basic_text",
        }
    }

    /// Chromium's choice: `--password-store`, else by the desktop.
    fn choose(args: impl Iterator<Item = String>, var: impl Fn(&str) -> Option<String>) -> Backend {
        let switch = args.filter_map(|arg| arg.strip_prefix("--password-store=").map(str::to_owned));
        match switch.last().as_deref() {
            Some("kwallet") => Backend::KWallet,
            Some("kwallet5") => Backend::KWallet5,
            Some("kwallet6") => Backend::KWallet6,
            Some("gnome" | "gnome-libsecret") => Backend::SecretService,
            Some("basic") => Backend::BasicText,
            _ => Backend::of_desktop(var),
        }
    }

    fn of_desktop(var: impl Fn(&str) -> Option<String>) -> Backend {
        let version = var("KDE_SESSION_VERSION");
        for desktop in var("XDG_CURRENT_DESKTOP").unwrap_or_default().split(':') {
            match desktop {
                "KDE" => {
                    return match version.as_deref() {
                        Some("5") => Backend::KWallet5,
                        Some("6") => Backend::KWallet6,
                        _ => Backend::KWallet,
                    }
                }
                "COSMIC" | "Deepin" | "GNOME" | "Pantheon" | "UKUI" | "Unity" | "X-Cinnamon" | "XFCE" => {
                    return Backend::SecretService
                }
                "LXQt" => return Backend::BasicText,
                _ => {}
            }
        }
        // Older sessions. KDE 3, which has no version, has no wallet Chromium knows.
        let kde = if version.is_some() { Backend::KWallet } else { Backend::BasicText };
        match var("DESKTOP_SESSION").as_deref() {
            Some("deepin" | "gnome" | "mate" | "ukui") => return Backend::SecretService,
            Some("kde4" | "kde-plasma") => return Backend::KWallet,
            Some("kde") => return kde,
            Some(session) if session.contains("xfce") || session.contains("xubuntu") => {
                return Backend::SecretService
            }
            _ => {}
        }
        if var("GNOME_DESKTOP_SESSION_ID").is_some() {
            Backend::SecretService
        } else if var("KDE_FULL_SESSION").is_some() {
            kde
        } else {
            Backend::BasicText
        }
    }
}

fn selected() -> Backend {
    let args = std::env::args_os().map(|arg| arg.to_string_lossy().into_owned());
    Backend::choose(args, |name| std::env::var(name).ok())
}

pub(super) fn backend() -> &'static str {
    selected().name()
}

pub(super) fn find_key(app: &str, lookup: Lookup) -> Found {
    let backend = selected();
    let state = match backend {
        // Chromium would use its fixed password only if the app opted into plain text.
        Backend::BasicText => KeyState::Unavailable,
        _ => match password(backend, app, lookup) {
            Ok(Some(password)) => KeyState::Ready(Key::LinuxKeyring(linux_key(password.as_bytes()))),
            Ok(None) => KeyState::Missing,
            Err(Unusable(why)) => {
                static LOGGED: Once = Once::new();
                LOGGED.call_once(|| eprintln!("safeStorage: {} is not available: {why}", backend.name()));
                KeyState::Unavailable
            }
        },
    };
    Found { backend: backend.name(), state }
}

/// Why the store cannot be used. It goes to the log, so it never quotes what a store sent.
#[derive(Debug)]
struct Unusable(String);

fn unusable<T>(why: &str) -> Result<T, Unusable> {
    Err(Unusable(why.to_owned()))
}

/// The entry's password, or `None` when the store is open and shows no entry.
fn password(backend: Backend, app: &str, lookup: Lookup) -> Result<Option<String>, Unusable> {
    if HUNG.lock().unwrap().is_some_and(|since| since.elapsed() < BACK_OFF) {
        return unusable("it did not answer a moment ago");
    }
    // On a thread of its own: the caller's already runs the app's event loop.
    std::thread::scope(|scope| {
        let lookup = scope.spawn(|| {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| Unusable("no runtime".into()))?;
            runtime.block_on(async {
                let bus = answer("connecting to the session bus", Connection::session()).await?;
                match backend {
                    Backend::KWallet => kwallet(&bus, "kwalletd", app, lookup).await,
                    Backend::KWallet5 => kwallet(&bus, "kwalletd5", app, lookup).await,
                    Backend::KWallet6 => kwallet(&bus, "kwalletd6", app, lookup).await,
                    Backend::SecretService => secret_service(&bus, app, lookup).await,
                    Backend::BasicText => Ok(None),
                }
            })
        });
        lookup.join().unwrap_or_else(|_| unusable("the lookup failed"))
    })
}

/// The answer to a call that does not wait for the user.
async fn answer<T>(what: &str, call: impl Future<Output = zbus::Result<T>>) -> Result<T, Unusable> {
    match tokio::time::timeout(REPLY_TIMEOUT, call).await {
        Ok(answer) => answer.map_err(|err| failed(what, &err)),
        Err(_) => {
            *HUNG.lock().unwrap() = Some(Instant::now());
            unusable(&format!("{what}: no answer"))
        }
    }
}

fn failed(what: &str, err: &zbus::Error) -> Unusable {
    Unusable(match err {
        zbus::Error::MethodError(name, ..) => format!("{what}: {name}"),
        zbus::Error::FDO(err) => format!("{what}: {}", err.name()),
        _ => format!("{what} failed"),
    })
}

async fn call<B, R>(proxy: &Proxy<'_>, method: &'static str, args: &B) -> Result<R, Unusable>
where
    B: Serialize + DynamicType,
    R: DeserializeOwned + Type,
{
    answer(method, proxy.call(method, args)).await
}

/// A call that cleans up. It is sent even to a store that stopped answering, but not waited for
/// much longer.
async fn tidy<B, R>(proxy: &Proxy<'_>, method: &'static str, args: &B) -> Option<R>
where
    B: Serialize + DynamicType,
    R: DeserializeOwned + Type,
{
    tokio::time::timeout(Duration::from_secs(1), proxy.call(method, args)).await.ok()?.ok()
}

fn random() -> Result<[u8; 16], Unusable> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|_| Unusable("no random numbers".into()))?;
    Ok(bytes)
}

/// A new password as Chromium makes them.
fn new_password() -> Result<String, Unusable> {
    Ok(base64::engine::general_purpose::STANDARD.encode(random()?))
}

async fn kwallet(bus: &Connection, daemon: &str, app: &str, lookup: Lookup) -> Result<Option<String>, Unusable> {
    let (name, path) = (format!("org.kde.{daemon}"), format!("/modules/{daemon}"));
    let kwallet = answer("KWallet", Proxy::new(bus, name, path, "org.kde.KWallet")).await?;
    if !call::<_, bool>(&kwallet, "isEnabled", &()).await? {
        return unusable("KWallet is turned off");
    }
    let wallet: String = call(&kwallet, "networkWallet", &()).await?;
    if REFUSED.load(Ordering::Relaxed) && !call::<_, bool>(&kwallet, "isOpen", &wallet).await? {
        return unusable("the wallet is locked");
    }
    // Waits for the user, for as long as they take. No window to put the prompt over.
    let handle: i32 = kwallet
        .call("open", &(&wallet, 0i64, app))
        .await
        .map_err(|err| failed("open", &err))?;
    if handle < 0 {
        REFUSED.store(true, Ordering::Relaxed);
        return unusable("the wallet was not unlocked");
    }
    let found = kwallet_entry(&kwallet, &wallet, handle, app, lookup).await;
    release(&kwallet, &wallet, handle, app).await;
    found
}

/// Gives `handle` back without closing the wallet for other apps.
///
/// Only a forced `close` does that in KWallet 6.33.0, where every `open` gets a handle of its own.
/// Older ones give a wallet one handle, shared by all apps, and a forced `close` closes it for
/// them all. Opening the wallet again tells which it is; no prompt comes, as it is still open.
async fn release(kwallet: &Proxy<'_>, wallet: &str, handle: i32, app: &str) {
    if tidy::<_, bool>(kwallet, "isOpen", &wallet).await != Some(true) {
        return;
    }
    let again: Option<i32> = tidy(kwallet, "open", &(wallet, 0i64, app)).await;
    let own = again.is_some_and(|again| again >= 0 && again != handle);
    for handle in [Some(handle), again].into_iter().flatten() {
        let _: Option<i32> = tidy(kwallet, "close", &(handle, own, app)).await;
    }
}

async fn kwallet_entry(
    kwallet: &Proxy<'_>,
    wallet: &str,
    handle: i32,
    app: &str,
    lookup: Lookup,
) -> Result<Option<String>, Unusable> {
    let entry = (handle, FOLDER, ENTRY, app);
    let has_folder: bool = call(kwallet, "hasFolder", &(handle, FOLDER, app)).await?;
    // Asked even without the folder, whose list kwalletd keeps and may not have brought up to date.
    if !call::<_, bool>(kwallet, "hasEntry", &entry).await? {
        // KWallet also says no when the wallet was closed meanwhile.
        if !call::<_, bool>(kwallet, "isOpen", &wallet).await? {
            return unusable("the wallet was closed");
        }
        if lookup == Lookup::Look {
            return Ok(None);
        }
        if !has_folder && !call::<_, bool>(kwallet, "createFolder", &(handle, FOLDER, app)).await? {
            return unusable("the wallet's folder could not be created");
        }
        let create = lookup == Lookup::Create;
        let absent = prove_absent(kwallet, handle, app, create).await?;
        if absent && !create {
            return Ok(None);
        }
    }
    // Also after writing: only a password that was really kept may encrypt anything.
    let password: String = call(kwallet, "readPassword", &entry).await?;
    if password.is_empty() {
        // What it answers when it cannot read the entry.
        return unusable("the wallet's entry could not be read");
    }
    Ok(Some(password))
}

/// Whether the wallet has proved that it had no entry. With `create`, it then has a new one. When
/// this is `false` the entry is there.
async fn prove_absent(kwallet: &Proxy<'_>, handle: i32, app: &str, create: bool) -> Result<bool, Unusable> {
    let temporary = format!("{TEMPORARY}{:032x}", u128::from_ne_bytes(random()?));
    let absent = try_temporary(kwallet, handle, app, &temporary, create).await;
    if !(create && matches!(absent, Ok(true))) {
        remove_entry(kwallet, handle, app, &temporary).await;
    }
    absent
}

/// `prove_absent`, by writing a new password as `temporary`, which is the entry's on success with
/// `create` and otherwise left for the caller to remove.
///
/// `writePassword` replaces an entry that is there, and `hasEntry` also says no when its search
/// failed. `renameEntry` does not replace one, but KWallet 6.33.0 does not notice when its search
/// for one fails. So the entry has to be missing from a list that shows the temporary one, which
/// a failed search cannot give. Only another app creating the entry since that list, together with
/// a failed search in `renameEntry`, could still have it replaced; KWallet offers nothing better.
async fn try_temporary(
    kwallet: &Proxy<'_>,
    handle: i32,
    app: &str,
    temporary: &str,
    create: bool,
) -> Result<bool, Unusable> {
    let password = (handle, FOLDER, temporary, new_password()?, app);
    if call::<_, i32>(kwallet, "writePassword", &password).await? != 0 {
        return unusable("the wallet cannot be written to");
    }
    let entries: Vec<String> = call(kwallet, "entryList", &(handle, FOLDER, app)).await?;
    if !entries.iter().any(|entry| entry == temporary) {
        return unusable("the wallet's entries could not be listed");
    }
    if entries.iter().any(|entry| entry == ENTRY) {
        return Ok(false);
    }
    // Refused when another app has just created the entry.
    let absent = !create
        || call::<_, i32>(kwallet, "renameEntry", &(handle, FOLDER, temporary, ENTRY, app)).await? == 0;
    // Earlier runs' that could not be removed then.
    for leftover in entries.iter().filter(|entry| *entry != temporary && is_temporary(entry)) {
        if !remove_entry(kwallet, handle, app, leftover).await {
            break;
        }
    }
    Ok(absent)
}

/// Whether KarUI gave an entry this name.
fn is_temporary(entry: &str) -> bool {
    entry.strip_prefix(TEMPORARY).is_some_and(|digits| {
        digits.len() == 32 && digits.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })
}

/// Whether the wallet says it removed one of KarUI's temporary entries.
async fn remove_entry(kwallet: &Proxy<'_>, handle: i32, app: &str, temporary: &str) -> bool {
    tidy::<_, i32>(kwallet, "removeEntry", &(handle, FOLDER, temporary, app)).await == Some(0)
}

const SECRETS: &str = "org.freedesktop.secrets";
/// "No object" and "no prompt needed".
const NOTHING: &str = "/";

/// Session, parameters, value, content type.
type Secret = (OwnedObjectPath, Vec<u8>, Vec<u8>, String);

async fn secrets<'a>(bus: &Connection, path: OwnedObjectPath, interface: &'a str) -> Result<Proxy<'a>, Unusable> {
    answer(interface, Proxy::new(bus, SECRETS, path, interface)).await
}

struct SecretService<'a> {
    bus: &'a Connection,
    service: Proxy<'a>,
    app: &'a str,
}

/// The app's item: Chromium looks it up by the `application` attribute alone.
enum Item {
    Unlocked(OwnedObjectPath),
    Locked(OwnedObjectPath),
    None,
}

async fn secret_service(bus: &Connection, app: &str, lookup: Lookup) -> Result<Option<String>, Unusable> {
    let path = OwnedObjectPath::try_from("/org/freedesktop/secrets").expect("a valid path");
    let service = secrets(bus, path, "org.freedesktop.Secret.Service").await?;
    // Secrets cross the bus unencrypted, readable by this user's programs only, which can ask for
    // them anyway.
    let (_, session): (OwnedVariant, OwnedObjectPath) =
        call(&service, "OpenSession", &("plain", Variant::from(""))).await?;
    let store = SecretService { bus, service, app };

    let mut item = store.find().await?;
    if let Item::Locked(path) = &item {
        store.unlock(path).await?;
        item = store.find().await?;
    }
    if let Item::None = item {
        // A locked collection may not show its items, so "none" counts only once all are open.
        let collection: OwnedObjectPath = call(&store.service, "ReadAlias", &"default").await?;
        if collection.as_str() == NOTHING {
            return unusable("there is no default keyring");
        }
        if store.locked(&collection).await? {
            store.unlock(&collection).await?;
            if store.locked(&collection).await? {
                return unusable("the keyring is locked");
            }
        }
        for collection in store.collections().await? {
            if store.locked(&collection).await? {
                return unusable("another keyring is locked, and may have the item");
            }
        }
        // Whoever unlocked them, it may have been after the first search.
        item = store.find().await?;
        if let Item::None = item {
            // Proof enough: every collection was seen unlocked before this search.
            if lookup != Lookup::Create {
                return Ok(None);
            }
            store.create(collection, &session).await?;
            // Not the password just made: another app may have created an item too. This takes the
            // one that later lookups take, so both agree if both items were there for both
            // searches. Nothing can make sure of that: an app that searched before this item was
            // there, in a store that lists this one first, goes on with its own until it restarts.
            item = store.find().await?;
        }
    }
    match item {
        Item::Unlocked(path) => store.secret(path, session).await.map(Some),
        Item::Locked(_) => unusable("the keyring is locked"),
        Item::None => unusable("the keyring did not keep the new item"),
    }
}

impl SecretService<'_> {
    async fn find(&self) -> Result<Item, Unusable> {
        let wanted = HashMap::from([("application", self.app)]);
        let (unlocked, locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) =
            call(&self.service, "SearchItems", &wanted).await?;
        let first = |items: Vec<OwnedObjectPath>| items.into_iter().next();
        Ok(match (first(unlocked), first(locked)) {
            (Some(item), _) => Item::Unlocked(item),
            (None, Some(item)) => Item::Locked(item),
            (None, None) => Item::None,
        })
    }

    async fn collections(&self) -> Result<Vec<OwnedObjectPath>, Unusable> {
        let service = self.service.path().to_owned().into();
        let collections = self.property(service, "org.freedesktop.Secret.Service", "Collections").await?;
        collections.try_into().map_err(|_| Unusable("Collections is not a list of paths".into()))
    }

    async fn locked(&self, collection: &OwnedObjectPath) -> Result<bool, Unusable> {
        let locked = self.property(collection.clone(), "org.freedesktop.Secret.Collection", "Locked").await?;
        locked.try_into().map_err(|_| Unusable("Locked is not a boolean".into()))
    }

    async fn property(&self, object: OwnedObjectPath, interface: &str, name: &str) -> Result<OwnedVariant, Unusable> {
        let properties = secrets(self.bus, object, "org.freedesktop.DBus.Properties").await?;
        call(&properties, "Get", &(interface, name)).await
    }

    /// Asks for `object` to be unlocked. The caller checks whether it was.
    async fn unlock(&self, object: &OwnedObjectPath) -> Result<(), Unusable> {
        if REFUSED.load(Ordering::Relaxed) {
            return unusable("the keyring is locked");
        }
        let (_, prompt): (Vec<OwnedObjectPath>, OwnedObjectPath) =
            call(&self.service, "Unlock", &vec![object]).await?;
        self.prompt(prompt).await
    }

    /// Shows a prompt, if there is one, and waits for the user for as long as they take.
    async fn prompt(&self, prompt: OwnedObjectPath) -> Result<(), Unusable> {
        if prompt.as_str() == NOTHING {
            return Ok(());
        }
        let prompt = secrets(self.bus, prompt, "org.freedesktop.Secret.Prompt").await?;
        let mut completed = answer("Completed", prompt.receive_signal("Completed")).await?;
        let mut owners = answer("NameOwnerChanged", prompt.receive_owner_changed()).await?;
        call::<_, ()>(&prompt, "Prompt", &"").await?;
        let ended = async {
            // The service is gone, and its prompt with it.
            owners.next().await;
            None
        };
        let Some(completed) = future::or(completed.next(), ended).await else {
            return unusable("the prompt went away");
        };
        match completed.body().deserialize::<(bool, OwnedVariant)>() {
            Ok((false, _)) => Ok(()),
            _ => {
                REFUSED.store(true, Ordering::Relaxed);
                unusable("the prompt was dismissed")
            }
        }
    }

    async fn create(&self, collection: OwnedObjectPath, session: &OwnedObjectPath) -> Result<(), Unusable> {
        let attributes = HashMap::from([("application", self.app), ("xdg:schema", SCHEMA)]);
        let properties = HashMap::from([
            ("org.freedesktop.Secret.Item.Label", Variant::from(ENTRY)),
            ("org.freedesktop.Secret.Item.Attributes", Variant::from(attributes)),
        ]);
        // libsecret reads a password only if it is `text/plain`.
        let secret: Secret = (session.clone(), Vec::new(), new_password()?.into_bytes(), "text/plain".into());
        let collection = secrets(self.bus, collection, "org.freedesktop.Secret.Collection").await?;
        let replace = false;
        let (_, prompt): (OwnedObjectPath, OwnedObjectPath) =
            call(&collection, "CreateItem", &(properties, secret, replace)).await?;
        self.prompt(prompt).await
    }

    async fn secret(&self, item: OwnedObjectPath, session: OwnedObjectPath) -> Result<String, Unusable> {
        let mut secrets: HashMap<OwnedObjectPath, Secret> =
            call(&self.service, "GetSecrets", &(vec![&item], session)).await?;
        let Some((_, _, password, _)) = secrets.remove(&item) else {
            return unusable("the keyring's item could not be read");
        };
        // An empty one is used as it is, as Electron does.
        String::from_utf8(password).map_err(|_| Unusable("the keyring's item is not text".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chosen(args: &[&str], vars: &[(&str, &str)]) -> &'static str {
        let var = |name: &str| vars.iter().find(|(n, _)| *n == name).map(|(_, v)| (*v).to_owned());
        Backend::choose(args.iter().map(|arg| (*arg).to_owned()), var).name()
    }

    /// `getSelectedStorageBackend()` of Electron 44.8.0 under each of these.
    #[test]
    fn the_desktop_chooses_the_backend() {
        for (desktop, backend) in [
            ("GNOME", "gnome_libsecret"),
            ("ubuntu:GNOME", "gnome_libsecret"),
            ("X-Cinnamon", "gnome_libsecret"),
            ("Unity:Unity7:ubuntu", "gnome_libsecret"),
            ("Deepin", "gnome_libsecret"),
            ("Pantheon", "gnome_libsecret"),
            ("XFCE", "gnome_libsecret"),
            ("UKUI", "gnome_libsecret"),
            ("COSMIC", "gnome_libsecret"),
            ("KDE", "kwallet"),
            ("LXQt", "basic_text"),
            ("Hyprland", "basic_text"),
            ("MATE", "basic_text"),
            ("gnome", "basic_text"),
        ] {
            assert_eq!(chosen(&[], &[("XDG_CURRENT_DESKTOP", desktop)]), backend, "{desktop}");
        }
        for (version, backend) in [("4", "kwallet"), ("5", "kwallet5"), ("6", "kwallet6"), ("7", "kwallet")] {
            let vars = [("XDG_CURRENT_DESKTOP", "KDE"), ("KDE_SESSION_VERSION", version)];
            assert_eq!(chosen(&[], &vars), backend, "KDE {version}");
        }
        let vars = [("XDG_CURRENT_DESKTOP", "Hyprland:KDE:GNOME"), ("KDE_SESSION_VERSION", "6")];
        assert_eq!(chosen(&[], &vars), "kwallet6");
    }

    #[test]
    fn only_karuis_own_temporary_entries_are_recognised() {
        assert!(is_temporary("KarUI 0123456789abcdef0123456789abcdef"));
        for name in [
            ENTRY,
            "KarUI ",
            "KarUI notes",
            "KarUI 0123456789abcdef0123456789abcde",
            "KarUI 0123456789abcdef0123456789abcdef0",
            "KarUI 0123456789ABCDEF0123456789ABCDEF",
            "My KarUI 0123456789abcdef0123456789abcdef",
        ] {
            assert!(!is_temporary(name), "{name}");
        }
    }

    #[test]
    fn older_sessions_choose_the_backend_too() {
        for (session, backend) in [
            ("gnome", "gnome_libsecret"),
            ("mate", "gnome_libsecret"),
            ("deepin", "gnome_libsecret"),
            ("ukui", "gnome_libsecret"),
            ("xubuntu", "gnome_libsecret"),
            ("/usr/share/xsessions/xfce", "gnome_libsecret"),
            ("kde4", "kwallet"),
            ("kde-plasma", "kwallet"),
            ("kde", "basic_text"),
            ("plasma", "basic_text"),
            ("ubuntu", "basic_text"),
        ] {
            assert_eq!(chosen(&[], &[("DESKTOP_SESSION", session)]), backend, "{session}");
        }
        let kde = [("DESKTOP_SESSION", "kde"), ("KDE_SESSION_VERSION", "6")];
        assert_eq!(chosen(&[], &kde), "kwallet");
        assert_eq!(chosen(&[], &[("GNOME_DESKTOP_SESSION_ID", "x")]), "gnome_libsecret");
        assert_eq!(chosen(&[], &[("KDE_FULL_SESSION", "true")]), "basic_text");
        let kde = [("KDE_FULL_SESSION", "true"), ("KDE_SESSION_VERSION", "5")];
        assert_eq!(chosen(&[], &kde), "kwallet");
        assert_eq!(chosen(&[], &[]), "basic_text");
    }

    #[test]
    fn a_known_password_store_switch_wins() {
        let gnome = [("XDG_CURRENT_DESKTOP", "GNOME")];
        for (store, backend) in [
            ("kwallet", "kwallet"),
            ("kwallet5", "kwallet5"),
            ("kwallet6", "kwallet6"),
            ("basic", "basic_text"),
            ("nonsense", "gnome_libsecret"),
        ] {
            assert_eq!(chosen(&[&format!("--password-store={store}")], &gnome), backend, "{store}");
        }
        for store in ["gnome", "gnome-libsecret"] {
            assert_eq!(chosen(&[&format!("--password-store={store}")], &[]), "gnome_libsecret");
        }
    }
}
