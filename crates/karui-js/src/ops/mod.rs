//! The typed boundary between JavaScript and Rust.
//!
//! A sync op is a plain Rust function over [`OpValue`]s. JS calls it as `ops.<name>(...args)`: the
//! engine converts the arguments, runs the op and converts the result back, or throws the
//! [`OpError`] as a plain `{ code, errno, syscall, path, dest, message }` object that
//! `internal/errors.js` turns into a Node-style error.
//!
//! An async op returns a future instead. JS gets a Promise, which the event loop settles with
//! the result, or rejects with the same plain error object, once the future completes. Futures
//! run on the event loop's current-thread Tokio runtime, so they can use Tokio's I/O and timers.

pub mod child;
mod chromium;
mod crypto;
mod errno;
mod fetch;
mod fs;
mod http;
pub(crate) mod io;
mod loader;
mod net;
mod os;
pub(crate) mod process;
mod stdio;
mod text;
pub(crate) mod timers;
mod url;
mod zlib;

pub use fs::without_verbatim_prefix;

use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::rc::Rc;

use crate::RuntimeOptions;

/// A JS value as an op sees it.
///
/// `Bytes` is a `Uint8Array` (so also a `Buffer`) going to JS. From JS, an `ArrayBuffer` and every
/// view of one (typed arrays, `DataView`) become `Bytes` of the bytes they view; a detached buffer
/// or a `SharedArrayBuffer` is an error. JS strings become Rust strings with lone surrogates
/// replaced by U+FFFD. Objects are their own enumerable string-keyed properties, in property order.
#[derive(Clone, Debug, PartialEq)]
pub enum OpValue {
    Undefined,
    Null,
    Bool(bool),
    Number(f64),
    BigInt(i64),
    String(String),
    Bytes(Vec<u8>),
    Array(Vec<OpValue>),
    Object(Vec<(String, OpValue)>),
}

/// An op failure. System errors carry `code`, `errno` and `syscall` (and `path`/`dest` when
/// relevant) and `message` is libuv's description, such as `no such file or directory`; other
/// errors carry only `message` and maybe a `code` such as `ERR_INVALID_ARG_VALUE`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OpError {
    pub code: Option<String>,
    pub errno: Option<i32>,
    pub syscall: Option<String>,
    pub path: Option<String>,
    pub dest: Option<String>,
    pub message: String,
}

impl OpError {
    /// A Node-style system error: `code`, `errno` (libuv's number: negative errno on POSIX,
    /// libuv's own table on Windows) and description from `err`.
    pub fn from_io(err: &std::io::Error, syscall: &str, path: Option<&Path>) -> OpError {
        let sys = errno::describe(err);
        OpError {
            code: Some(sys.code),
            errno: Some(sys.errno),
            syscall: Some(syscall.to_owned()),
            path: path.map(|p| p.to_string_lossy().into_owned()),
            dest: None,
            message: sys.message,
        }
    }

    /// The system error libuv calls `code` (such as `ESRCH`), from `syscall`.
    pub(crate) fn sys(code: &'static str, syscall: &str) -> OpError {
        let sys = errno::known(code);
        OpError {
            code: Some(sys.code),
            errno: Some(sys.errno),
            syscall: Some(syscall.to_owned()),
            message: sys.message,
            ..OpError::default()
        }
    }

    /// A non-system error with a Node error code, such as `ERR_INVALID_ARG_VALUE`.
    pub fn with_code(code: &str, message: impl Into<String>) -> OpError {
        OpError {
            code: Some(code.to_owned()),
            message: message.into(),
            ..OpError::default()
        }
    }

    /// The value JS receives as the thrown object.
    pub(crate) fn to_op_value(&self) -> OpValue {
        let text = |v: &Option<String>| v.clone().map(OpValue::String);
        let fields = [
            ("code", text(&self.code)),
            ("errno", self.errno.map(|n| OpValue::Number(n.into()))),
            ("syscall", text(&self.syscall)),
            ("path", text(&self.path)),
            ("dest", text(&self.dest)),
            ("message", Some(OpValue::String(self.message.clone()))),
        ];
        OpValue::Object(
            fields
                .into_iter()
                .filter_map(|(k, v)| Some((k.to_owned(), v?)))
                .collect(),
        )
    }
}

/// Owned Rust objects that JS refers to by a numeric id (files, sockets, child processes...).
#[derive(Default)]
pub struct ResourceTable {
    next_id: u32,
    entries: HashMap<u32, Box<dyn Any>>,
}

impl ResourceTable {
    /// Stores `value` and returns its id. Ids start at 1 and are never reused.
    pub fn add<T: 'static>(&mut self, value: T) -> u32 {
        self.next_id += 1;
        self.entries.insert(self.next_id, Box::new(value));
        self.next_id
    }

    /// The resource with `id`, if it exists and is a `T`.
    pub fn get<T: 'static>(&mut self, id: u32) -> Option<&mut T> {
        self.entries.get_mut(&id)?.downcast_mut()
    }

    /// Removes and returns the resource with `id` if it is a `T`; otherwise leaves it in place.
    pub fn take<T: 'static>(&mut self, id: u32) -> Option<T> {
        if !self.entries.get(&id)?.is::<T>() {
            return None;
        }
        self.entries.remove(&id)?.downcast().ok().map(|b| *b)
    }

    /// Drops the resource with `id`. Returns whether it existed.
    pub fn close(&mut self, id: u32) -> bool {
        self.entries.remove(&id).is_some()
    }
}

/// A liveness handle: something that keeps the process alive while it is ref'd, such as a timer,
/// a listening server or a running child.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HandleId(pub u32);

/// The live handles and whether each is ref'd. The process exits when no handle is ref'd and no
/// async op is pending.
#[derive(Default)]
pub(crate) struct Handles {
    next_id: u32,
    refed: HashMap<u32, bool>,
    refed_count: usize,
    /// Notified when the last ref'd handle is released or unref'd. A handle can go outside any op
    /// (a connection task ending in the background), and then nothing else would wake the event
    /// loop's wait to see that the process may exit; the loop waits on this too.
    unrefed_all: Rc<tokio::sync::Notify>,
}

impl Handles {
    pub(crate) fn any_refed(&self) -> bool {
        self.refed_count > 0
    }

    pub(crate) fn is_live(&self, id: HandleId) -> bool {
        self.refed.contains_key(&id.0)
    }

    /// What is notified when no handle is ref'd any more (see `unrefed_all`).
    pub(crate) fn unrefed_all(&self) -> Rc<tokio::sync::Notify> {
        self.unrefed_all.clone()
    }

    /// Takes one ref'd handle off the count, waking the loop when it was the last.
    fn drop_ref(&mut self) {
        self.refed_count -= 1;
        if self.refed_count == 0 {
            self.unrefed_all.notify_one();
        }
    }

    /// Sets whether `id` is ref'd, adding it under that id if it was released.
    pub(crate) fn set(&mut self, id: HandleId, refed: bool) {
        let old = self.refed.insert(id.0, refed);
        match (old == Some(true), refed) {
            (true, false) => self.drop_ref(),
            (false, true) => self.refed_count += 1,
            _ => {}
        }
    }
}

/// What every op can reach.
pub struct OpState {
    pub resources: ResourceTable,
    pub options: RuntimeOptions,
    pub(crate) handles: Handles,
    pub(crate) timers: timers::Timers,
    pub(crate) fetch_clients: fetch::Clients,
    /// State an extension's ops share, one value per type.
    extras: HashMap<std::any::TypeId, Box<dyn Any>>,
}

impl OpState {
    pub fn new(options: RuntimeOptions) -> OpState {
        process::start();
        OpState {
            resources: ResourceTable::default(),
            options,
            handles: Handles::default(),
            timers: timers::Timers::default(),
            fetch_clients: fetch::Clients::default(),
            extras: HashMap::new(),
        }
    }

    /// Stores `value` for extension ops, replacing any earlier value of the same type.
    pub fn put_extra<T: 'static>(&mut self, value: T) {
        self.extras
            .insert(std::any::TypeId::of::<T>(), Box::new(value));
    }

    /// The stored value of type `T`, if any.
    pub fn extra<T: 'static>(&mut self) -> Option<&mut T> {
        self.extras
            .get_mut(&std::any::TypeId::of::<T>())?
            .downcast_mut()
    }

    /// Removes and returns the stored value of type `T`.
    pub fn take_extra<T: 'static>(&mut self) -> Option<T> {
        self.extras
            .remove(&std::any::TypeId::of::<T>())?
            .downcast()
            .ok()
            .map(|b| *b)
    }

    /// A new ref'd handle. Ids start at 1 and are never reused.
    pub fn ref_handle(&mut self) -> HandleId {
        self.handles.next_id += 1;
        let id = HandleId(self.handles.next_id);
        self.handles.set(id, true);
        id
    }

    /// Lets the process exit while `id` is alive. No effect on a released handle.
    pub fn unref_handle(&mut self, id: HandleId) {
        if self.handles.is_live(id) {
            self.handles.set(id, false);
        }
    }

    /// Undoes [`unref_handle`](Self::unref_handle). No effect on a released handle.
    pub fn reref_handle(&mut self, id: HandleId) {
        if self.handles.is_live(id) {
            self.handles.set(id, true);
        }
    }

    /// Whether `id` is alive and ref'd.
    pub fn has_ref(&self, id: HandleId) -> bool {
        self.handles.refed.get(&id.0) == Some(&true)
    }

    /// Ends `id` (its resource was closed).
    pub fn release(&mut self, id: HandleId) {
        if self.handles.refed.remove(&id.0) == Some(true) {
            self.handles.drop_ref();
        }
    }
}

/// The resource id an op gets as its first argument.
pub(crate) fn rid_arg(args: &[OpValue]) -> Option<u32> {
    match args.first() {
        Some(OpValue::Number(n)) if *n >= 0.0 && *n <= u32::MAX as f64 && n.fract() == 0.0 => {
            Some(*n as u32)
        }
        _ => None,
    }
}

/// A clone of the `T` resource whose id is the op's first argument, or `EBADF` from `syscall`.
pub(crate) fn resource_of<T: Clone + 'static>(
    state: &mut OpState,
    args: &[OpValue],
    syscall: &str,
) -> Result<T, OpError> {
    rid_arg(args)
        .and_then(|rid| state.resources.get::<T>(rid))
        .cloned()
        .ok_or_else(|| OpError::sys("EBADF", syscall))
}

/// Refs `handle`, or unrefs it when the op's second argument is `false` (the `xRef(rid, refed)`
/// ops).
pub(crate) fn set_handle_ref(state: &mut OpState, handle: HandleId, args: &[OpValue]) {
    if matches!(args.get(1), Some(OpValue::Bool(false))) {
        state.unref_handle(handle);
    } else {
        state.reref_handle(handle);
    }
}

/// Bytes as a JS string with one code unit per byte, as Node gives header values.
pub(crate) fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| b as char).collect()
}

pub type SyncOp = fn(&mut OpState, Vec<OpValue>) -> Result<OpValue, OpError>;

/// `futures::future::LocalBoxFuture`: a boxed future that need not be `Send`.
pub type LocalBoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + 'a>>;

/// An async op. It gets the shared state, so it must not hold a borrow of it across an `.await`.
pub type AsyncOp =
    fn(Rc<RefCell<OpState>>, Vec<OpValue>) -> LocalBoxFuture<'static, Result<OpValue, OpError>>;

/// The ops JS sees as `ops.<name>`.
#[derive(Default)]
pub struct OpRegistry {
    sync: Vec<(&'static str, SyncOp)>,
    /// (name, op, weak)
    async_: Vec<(&'static str, AsyncOp, bool)>,
}

impl OpRegistry {
    /// Registers a sync op. Panics if `name` is already taken.
    pub fn sync(&mut self, name: &'static str, f: SyncOp) {
        self.check_free(name);
        self.sync.push((name, f));
    }

    /// Registers an async op: `ops.<name>(...)` returns a Promise. Panics if `name` is already
    /// taken.
    pub fn async_op(&mut self, name: &'static str, f: AsyncOp) {
        self.check_free(name);
        self.async_.push((name, f, false));
    }

    /// Registers a weak async op: its pending promise does not keep the loop alive by itself. It
    /// is for an op that waits on something that holds its own liveness handle (a pipe being read,
    /// a running child), so that `unref()` on that thing lets the process exit while the op is
    /// pending. Panics if `name` is already taken.
    pub fn async_op_weak(&mut self, name: &'static str, f: AsyncOp) {
        self.check_free(name);
        self.async_.push((name, f, true));
    }

    fn check_free(&self, name: &str) {
        let taken = self.sync.iter().any(|(n, _)| *n == name)
            || self.async_.iter().any(|(n, _, _)| *n == name);
        assert!(!taken, "op {name} registered twice");
    }

    /// An empty registry.
    pub fn new() -> OpRegistry {
        OpRegistry::default()
    }

    /// Adds every op of `other`. A name that is already taken is an error.
    pub fn merge(&mut self, other: OpRegistry) -> anyhow::Result<()> {
        for (name, _) in &other.sync {
            self.ensure_free(name)?;
        }
        for (name, _, _) in &other.async_ {
            self.ensure_free(name)?;
        }
        self.sync.extend(other.sync);
        self.async_.extend(other.async_);
        Ok(())
    }

    fn ensure_free(&self, name: &str) -> anyhow::Result<()> {
        let taken = self.sync.iter().any(|(n, _)| *n == name)
            || self.async_.iter().any(|(n, _, _)| *n == name);
        anyhow::ensure!(!taken, "op {name} registered twice");
        Ok(())
    }

    pub(crate) fn sync_ops(&self) -> &[(&'static str, SyncOp)] {
        &self.sync
    }

    pub(crate) fn async_ops(&self) -> &[(&'static str, AsyncOp, bool)] {
        &self.async_
    }

    /// Every built-in op.
    pub(crate) fn builtin() -> OpRegistry {
        let mut registry = OpRegistry::default();
        child::register(&mut registry);
        crypto::register(&mut registry);
        fetch::register(&mut registry);
        fs::register(&mut registry);
        http::register(&mut registry);
        io::register(&mut registry);
        loader::register(&mut registry);
        net::register(&mut registry);
        os::register(&mut registry);
        process::register(&mut registry);
        stdio::register(&mut registry);
        text::register(&mut registry);
        timers::register(&mut registry);
        url::register(&mut registry);
        zlib::register(&mut registry);
        registry
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;

    #[test]
    fn resource_table_add_get_take_close() {
        let mut table = ResourceTable::default();
        let a = table.add(String::from("a"));
        let b = table.add(7u32);
        assert_ne!(a, b);
        assert_eq!(table.get::<String>(a).map(|s| s.as_str()), Some("a"));
        table.get::<String>(a).unwrap().push('!');
        assert!(table.get::<u32>(a).is_none(), "wrong type is None");
        assert!(table.take::<u32>(a).is_none(), "wrong type is not taken");
        assert_eq!(table.take::<String>(a).as_deref(), Some("a!"));
        assert!(table.get::<String>(a).is_none());
        assert!(table.close(b));
        assert!(!table.close(b));
        assert!(table.add(()) > b, "ids are not reused");
    }

    #[test]
    fn from_io_not_found() {
        let err = io::Error::from(io::ErrorKind::NotFound);
        let op = OpError::from_io(&err, "open", Some(Path::new("/nope")));
        assert_eq!(op.code.as_deref(), Some("ENOENT"));
        assert_eq!(op.errno, Some(if cfg!(windows) { -4058 } else { -2 }));
        assert_eq!(op.syscall.as_deref(), Some("open"));
        assert_eq!(op.path.as_deref(), Some("/nope"));
        assert_eq!(op.message, "no such file or directory");
    }

    #[test]
    fn from_io_raw_os_error() {
        let real = std::fs::File::open("/definitely/not/here").unwrap_err();
        let op = OpError::from_io(&real, "open", None);
        assert_eq!(op.code.as_deref(), Some("ENOENT"));
        assert_eq!(op.errno, Some(if cfg!(windows) { -4058 } else { -2 }));
        assert_eq!(op.path, None);
    }

    #[cfg(unix)]
    #[test]
    fn from_io_posix_errno_is_negated() {
        let op = OpError::from_io(&io::Error::from_raw_os_error(libc::EACCES), "open", None);
        assert_eq!(op.code.as_deref(), Some("EACCES"));
        assert_eq!(op.errno, Some(-libc::EACCES));
        assert_eq!(op.message, "permission denied");
    }

    #[test]
    fn handles_count_refs() {
        let options = RuntimeOptions {
            argv: vec![],
            exec_path: "x".into(),
            cwd: ".".into(),
            errors: Default::default(),
        };
        let mut state = OpState::new(options);
        assert!(!state.handles.any_refed());
        let a = state.ref_handle();
        let b = state.ref_handle();
        assert_ne!(a, b);
        state.unref_handle(a);
        state.unref_handle(a);
        assert!(!state.has_ref(a));
        assert!(state.handles.any_refed(), "b is still ref'd");
        state.release(b);
        assert!(!state.handles.any_refed());
        state.reref_handle(a);
        assert!(state.has_ref(a));
        state.release(a);
        state.reref_handle(a);
        assert!(!state.has_ref(a), "a released handle stays released");
        assert!(!state.handles.any_refed());
    }

    #[test]
    #[should_panic(expected = "registered twice")]
    fn sync_and_async_names_share_one_namespace() {
        fn sync(_: &mut OpState, _: Vec<OpValue>) -> Result<OpValue, OpError> {
            Ok(OpValue::Undefined)
        }
        fn async_(
            _: Rc<RefCell<OpState>>,
            _: Vec<OpValue>,
        ) -> LocalBoxFuture<'static, Result<OpValue, OpError>> {
            Box::pin(async { Ok(OpValue::Undefined) })
        }
        let mut registry = OpRegistry::default();
        registry.sync("x", sync);
        registry.async_op("x", async_);
    }

    #[test]
    #[should_panic(expected = "registered twice")]
    fn duplicate_op_panics() {
        fn op(_: &mut OpState, _: Vec<OpValue>) -> Result<OpValue, OpError> {
            Ok(OpValue::Undefined)
        }
        let mut registry = OpRegistry::default();
        registry.sync("x", op);
        registry.sync("x", op);
    }
}
